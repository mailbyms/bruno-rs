//! gRPC 调用驱动：unary / server-streaming / client-streaming / bidi-streaming。
//!
//! 事件契约（`utils/network/grpc-event-listeners.js`）：
//! `grpc:request` / `grpc:response` / `grpc:metadata` / `grpc:status` /
//! `grpc:error` / `grpc:server-end-stream` / `grpc:server-cancel-stream`，
//! payload 一律 `[requestId, collectionUid, eventData]`，`requestId` 就是 item.uid。

use crate::grpc_codec::DynCodec;
use crate::grpc_proto::{self, find_method, normalize_endpoint};
use crate::ws::{now_ms, Emit};
use base64::Engine as _;
use prost_reflect::{DescriptorPool, DynamicMessage, MessageDescriptor};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tonic::transport::Endpoint;
use tonic::Request;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrpcStatus {
    Running,
    Ended,
}

impl GrpcStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            GrpcStatus::Running => "running",
            GrpcStatus::Ended => "ended",
        }
    }
}

pub enum Source {
    Proto { files: Vec<PathBuf>, includes: Vec<PathBuf> },
    Reflection,
}

pub struct GrpcSpec {
    pub request_id: String,
    pub collection_uid: String,
    /// 已插值的 `host:port` 或 `http(s)://host:port`
    pub url: String,
    pub method_path: String,
    pub method_type: String,
    pub metadata: Vec<(String, String)>,
    /// body.grpc[i].content（JSON 字符串）
    pub messages: Vec<String>,
    pub source: Source,
    pub timeout: Option<Duration>,
    /// `grpc:request` 的 eventData
    pub request_snapshot: Value,
    /// 代理与 TLS（与 HTTP 请求同一套偏好）
    pub transport: crate::tls::Transport,
    /// 四个生命周期钩子（前端 GrpcScript 面板写的脚本）
    pub scripts: GrpcScripts,
    /// 脚本里 `{{name}}` 能看到的变量（已合并的分层结果）
    pub vars: std::collections::HashMap<String, String>,
    /// 变量分层的原始内容，给 `pm.collectionVariables` 等 scope 用
    pub collection_vars: Value,
    pub environment_vars: Value,
    pub global_vars: Value,
}

/// gRPC 脚本钩子。字段名与前端 `request.script.<hook>` 一致。
#[derive(Debug, Clone, Default)]
pub struct GrpcScripts {
    pub before_call_start: String,
    pub before_message_send: String,
    pub after_message_receive: String,
    pub after_call_end: String,
}

const SCRIPT_BEFORE_CALL_START: &str = "before-call-start";
const SCRIPT_BEFORE_MESSAGE_SEND: &str = "before-message-send";
const SCRIPT_AFTER_MESSAGE_RECEIVE: &str = "after-message-receive";
const SCRIPT_AFTER_CALL_END: &str = "after-call-end";

/// 脚本宿主：负责跑钩子、转发 `grpc:script-error` / `grpc:test-results`、共享变量。
///
/// 变量用 `Arc<Mutex<..>>` 而不是 `&mut`：三个调用函数都会用到，但只有
/// `bru.setVar` 需要写，锁的粒度很小。
struct ScriptHost {
    scripts: GrpcScripts,
    vars: Arc<Mutex<std::collections::HashMap<String, String>>>,
    /// 每个钩子都带的公共上下文（url / method / 变量分层 / requestInfo）
    base: Value,
    emit: Emit,
    rid: String,
    cuid: String,
}

impl ScriptHost {
    fn emit_event(&self, name: &'static str, data: Value) {
        (self.emit)(name, json!([self.rid, self.cuid, data]));
    }

    fn script_error(&self, script_type: &str, message: String) {
        self.emit_event(
            "grpc:script-error",
            json!({ "scriptType": script_type, "errorMessage": message, "errorContext": Value::Null }),
        );
    }

    /// 跑一个钩子；返回被 `req.setBody` 改写过的新消息（没有改动时 None）
    fn run(
        &self,
        script_type: &str,
        code: &str,
        extra: Value,
        message_index: Option<usize>,
    ) -> Option<String> {
        if code.trim().is_empty() {
            return None;
        }
        let mut input = self.base.clone();
        if let (Some(target), Some(extra)) = (input.as_object_mut(), extra.as_object()) {
            // 变量要取「此刻」的值：前一个钩子 `bru.setVar` 写进来的必须能被后面看到
            target.insert("vars".to_string(), json!(self.vars.lock().unwrap().clone()));
            for (k, v) in extra {
                target.insert(k.clone(), v.clone());
            }
        }
        let outcome = match crate::scripts::run_script(code, &input) {
            Ok(outcome) => outcome,
            Err(e) => {
                self.script_error(script_type, e);
                return None;
            }
        };
        if !outcome.errors.is_empty() {
            self.script_error(script_type, outcome.errors.join("
"));
        }
        if !outcome.vars.is_empty() {
            let mut vars = self.vars.lock().unwrap();
            for (k, v) in &outcome.vars {
                vars.insert(k.clone(), v.clone());
            }
        }
        if !outcome.tests.is_empty() {
            let results: Vec<Value> = outcome
                .tests
                .iter()
                .map(|t| {
                    json!({
                        "uid": t.uid,
                        "description": t.description,
                        "status": t.status,
                        "error": t.error,
                    })
                })
                .collect();
            let mut payload = json!({ "scriptType": script_type, "results": results });
            if let Some(index) = message_index {
                payload["messageIndex"] = json!(index);
            }
            self.emit_event("grpc:test-results", payload);
        }
        outcome.body_override
    }

    fn before_call_start(&self) {
        self.run(SCRIPT_BEFORE_CALL_START, &self.scripts.before_call_start, json!({}), None);
    }

    /// 发送前跑钩子；返回最终要发的消息文本
    fn before_message_send(&self, text: &str, index: usize) -> String {
        let request = json!({
            "url": self.base["request"]["url"],
            "method": "GRPC",
            "headers": self.base["request"]["headers"],
            "body": { "mode": "json", "json": text },
        });
        self.run(
            SCRIPT_BEFORE_MESSAGE_SEND,
            &self.scripts.before_message_send,
            json!({ "request": request, "message": text, "messageIndex": index }),
            Some(index),
        )
        .unwrap_or_else(|| text.to_string())
    }

    fn after_message_receive(&self, value: &Value, text: &str, index: usize) {
        let response = json!({
            "data": value,
            "bodyText": text,
            "status": 0,
            "statusText": "",
            "headers": {},
            "duration": 0,
            "size": text.len(),
        });
        self.run(
            SCRIPT_AFTER_MESSAGE_RECEIVE,
            &self.scripts.after_message_receive,
            json!({ "response": response, "message": text, "messageIndex": index }),
            Some(index),
        );
    }

    fn after_call_end(&self) {
        self.run(SCRIPT_AFTER_CALL_END, &self.scripts.after_call_end, json!({}), None);
    }
}

enum Cmd {
    Message(String),
    End,
}

pub struct GrpcCall {
    pub status: Arc<Mutex<GrpcStatus>>,
    cmd: mpsc::UnboundedSender<Cmd>,
    handle: tokio::task::JoinHandle<()>,
}

impl GrpcCall {
    pub fn send_message(&self, text: String) -> bool {
        self.cmd.send(Cmd::Message(text)).is_ok()
    }

    pub fn end(&self) -> bool {
        self.cmd.send(Cmd::End).is_ok()
    }

    /// 取消：直接 abort 任务，tonic 的流被 drop 时会发 RST_STREAM
    pub fn cancel(&self) {
        self.handle.abort();
    }

    pub fn is_active(&self) -> bool {
        !self.handle.is_finished()
    }
}

fn valid_metadata_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    !lower.is_empty()
        && !lower.starts_with("grpc-")
        && !matches!(lower.as_str(), "te" | "content-type" | "host" | "connection" | "user-agent")
}

fn apply_metadata<T>(request: &mut Request<T>, metadata: &[(String, String)]) {
    for (k, v) in metadata {
        if !valid_metadata_key(k) {
            continue;
        }
        if let (Ok(key), Ok(value)) = (
            tonic::metadata::MetadataKey::from_bytes(k.to_ascii_lowercase().as_bytes()),
            tonic::metadata::MetadataValue::try_from(v.as_str()),
        ) {
            request.metadata_mut().insert(key, value);
        }
    }
}

fn metadata_to_json(map: &tonic::metadata::MetadataMap) -> Value {
    let mut out = serde_json::Map::new();
    for entry in map.iter() {
        match entry {
            tonic::metadata::KeyAndValueRef::Ascii(key, value) => {
                if let Ok(text) = value.to_str() {
                    out.insert(key.as_str().to_string(), json!(text));
                }
            }
            tonic::metadata::KeyAndValueRef::Binary(key, value) => {
                out.insert(key.as_str().to_string(), json!(base64::engine::general_purpose::STANDARD.encode(value.as_encoded_bytes())));
            }
        }
    }
    Value::Object(out)
}

fn status_to_json(status: &tonic::Status) -> Value {
    json!({
        "code": status.code() as i32,
        "details": status.message(),
        "metadata": metadata_to_json(status.metadata()),
    })
}

pub fn spawn(spec: GrpcSpec, emit: Emit, on_exit: Arc<dyn Fn() + Send + Sync>) -> GrpcCall {
    let status = Arc::new(Mutex::new(GrpcStatus::Running));
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let status_clone = status.clone();
    let handle = tokio::spawn(async move {
        run(spec, emit, on_exit, cmd_rx).await;
        *status_clone.lock().unwrap() = GrpcStatus::Ended;
    });
    GrpcCall {
        status,
        cmd: cmd_tx,
        handle,
    }
}

async fn run(spec: GrpcSpec, emit: Emit, on_exit: Arc<dyn Fn() + Send + Sync>, cmd_rx: mpsc::UnboundedReceiver<Cmd>) {
    let rid = spec.request_id.clone();
    let cuid = spec.collection_uid.clone();
    let p3 = {
        let rid = rid.clone();
        let cuid = cuid.clone();
        move |data: Value| json!([rid.clone(), cuid.clone(), data])
    };
    let finish = |emit: &Emit, p3: P3<'_>| {
        emit("grpc:server-end-stream", p3(json!({ "timestamp": now_ms() })));
    };

    // 解析描述符（失败也走 grpc:error，让前端有反馈）
    let pool = match resolve_pool(&spec).await {
        Ok(p) => p,
        Err(e) => {
            emit("grpc:error", p3(json!({ "error": { "code": 2, "details": e.to_string() } })));
            finish(&emit, &p3);
            on_exit();
            return;
        }
    };

    let Some(method) = find_method(&pool, &spec.method_path) else {
        emit(
            "grpc:error",
            p3(json!({ "error": { "code": 12, "details": format!("方法 {} 不在描述符里", spec.method_path) } })),
        );
        finish(&emit, &p3);
        on_exit();
        return;
    };

    let (client_streaming, server_streaming) = (method.is_client_streaming(), method.is_server_streaming());
    let input_desc = method.input();
    let output_desc = method.output();

    emit("grpc:request", p3(spec.request_snapshot.clone()));

    let endpoint = normalize_endpoint(&spec.url);
    // 代理 / 自定义 CA / 跳过校验都走自己的 connector：
    // tonic 的 ClientTlsConfig 不支持「跳过校验」，也没法挂代理
    let use_connector = !spec.transport.is_default();
    let connector = match crate::tls::client_config(&spec.transport.tls, use_connector) {
        Ok(config) => crate::tls::TunnelConnector {
            proxy: match spec.transport.proxy.as_ref() {
                Some(proxy) => match crate::tls::ProxyTunnel::from_config(proxy) {
                    Ok(tunnel) => tunnel,
                    Err(e) => {
                        emit("grpc:error", p3(json!({ "error": { "code": 3, "details": e } })));
                        finish(&emit, &p3);
                        on_exit();
                        return;
                    }
                },
                None => None,
            },
            tls: config,
        },
        Err(e) => {
            emit("grpc:error", p3(json!({ "error": { "code": 3, "details": format!("TLS 配置错误：{e}") } })));
            finish(&emit, &p3);
            on_exit();
            return;
        }
    };
    let channel = match Endpoint::from_shared(endpoint.clone()) {
        Ok(ep) => {
            let ep = ep.connect_timeout(Duration::from_secs(10));
            // 全默认时仍走 tonic 自带 TLS，避免我们自己的连接器抢走默认信任库
            let connected = if use_connector {
                ep.connect_with_connector(connector).await
            } else {
                ep.connect().await
            };
            match connected {
                Ok(c) => c,
                Err(e) => {
                    emit("grpc:error", p3(json!({ "error": { "code": 14, "details": format!("连接 {endpoint} 失败：{e}") } })));
                    finish(&emit, &p3);
                    on_exit();
                    return;
                }
            }
        }
        Err(e) => {
            emit(
                "grpc:error",
                p3(json!({ "error": { "code": 3, "details": format!("无效的 gRPC 地址 {endpoint}：{e}") } })),
            );
            finish(&emit, &p3);
            on_exit();
            return;
        }
    };

    let mut grpc = tonic::client::Grpc::new(channel);
    if let Err(e) = grpc.ready().await {
        emit("grpc:error", p3(json!({ "error": { "code": 14, "details": format!("通道未就绪：{e}") } })));
        finish(&emit, &p3);
        on_exit();
        return;
    }

    let path = match format!("/{}", spec.method_path.trim_start_matches('/')).parse::<http::uri::PathAndQuery>() {
        Ok(p) => p,
        Err(e) => {
            emit("grpc:error", p3(json!({ "error": { "code": 3, "details": format!("方法路径非法：{e}") } })));
            finish(&emit, &p3);
            on_exit();
            return;
        }
    };

    let codec = || DynCodec {
        output: output_desc.clone(),
    };

    // 脚本宿主：变量从 HTTP 那套（collection/env/runtime）继承下来
    let host = ScriptHost {
        scripts: spec.scripts.clone(),
        vars: Arc::new(Mutex::new(spec.vars.clone())),
        base: json!({
            "request": {
                "url": endpoint,
                "method": "GRPC",
                "headers": spec.metadata.iter().map(|(k, v)| json!({ "name": k, "value": v, "enabled": true })).collect::<Vec<_>>(),
            },
            "vars": spec.vars,
            "collectionPath": "",
            "collectionVars": spec.collection_vars,
            "environmentVars": spec.environment_vars,
            "globalVars": spec.global_vars,
            "requestInfo": { "name": spec.request_id, "uid": spec.request_id },
        }),
        emit: emit.clone(),
        rid: rid.clone(),
        cuid: cuid.clone(),
    };
    host.before_call_start();

    match (client_streaming, server_streaming) {
        (false, false) => unary(&mut grpc, path, codec(), &spec, &input_desc, &emit, &p3, &host).await,
        (false, true) => server_streaming_call(&mut grpc, path, codec(), &spec, &input_desc, &emit, &p3, &host).await,
        _ => streaming_call(&mut grpc, path, codec(), &spec, &input_desc, &emit, &p3, cmd_rx, server_streaming, &host).await,
    }

    host.after_call_end();
    finish(&emit, &p3);
    on_exit();
}

async fn resolve_pool(spec: &GrpcSpec) -> anyhow::Result<Arc<DescriptorPool>> {
    match &spec.source {
        Source::Proto { files, includes } => Ok(Arc::new(grpc_proto::compile(files, includes)?)),
        Source::Reflection => {
            let endpoint = normalize_endpoint(&spec.url);
            let pool = crate::grpc_reflection::load_pool(endpoint, spec.metadata.clone(), Duration::from_secs(20)).await?;
            Ok(Arc::new(pool))
        }
    }
}

fn build_message(desc: &MessageDescriptor, json_text: &str) -> anyhow::Result<DynamicMessage> {
    let text = if json_text.trim().is_empty() { "{}" } else { json_text };
    let mut de = serde_json::Deserializer::from_str(text);
    DynamicMessage::deserialize(desc.clone(), &mut de).map_err(|e| anyhow::anyhow!("请求消息不是合法 JSON：{e}"))
}

fn message_to_json(msg: &DynamicMessage) -> Value {
    serde_json::to_value(msg).unwrap_or_else(|e| json!({ "error": format!("序列化响应失败：{e}") }))
}

type P3<'a> = &'a (dyn Fn(Value) -> Value + Sync);

#[allow(clippy::too_many_arguments)]
async fn unary(
    grpc: &mut tonic::client::Grpc<tonic::transport::Channel>,
    path: http::uri::PathAndQuery,
    codec: DynCodec,
    spec: &GrpcSpec,
    input: &MessageDescriptor,
    emit: &Emit,
    p3: P3<'_>,
    host: &ScriptHost,
) {
    let text = spec.messages.first().cloned().unwrap_or_default();
    let text = host.before_message_send(&text, 0);
    let msg = match build_message(input, &text) {
        Ok(m) => m,
        Err(e) => {
            emit("grpc:error", p3(json!({ "error": { "code": 3, "details": e.to_string() } })));
            return;
        }
    };
    let mut request = Request::new(msg);
    apply_metadata(&mut request, &spec.metadata);

    let fut = grpc.unary(request, path, codec);
    let result = match spec.timeout {
        Some(t) => match tokio::time::timeout(t, fut).await {
            Ok(r) => r,
            Err(_) => {
                emit(
                    "grpc:error",
                    p3(json!({ "error": { "code": 4, "details": format!("请求超时（{}s）", t.as_secs()) } })),
                );
                return;
            }
        },
        None => fut.await,
    };

    match result {
        Ok(response) => {
            let metadata = metadata_to_json(response.metadata());
            emit("grpc:metadata", p3(json!({ "metadata": metadata })));
            let body: DynamicMessage = response.into_inner();
            let value = message_to_json(&body);
            let text = serde_json::to_string(&value).unwrap_or_default();
            host.after_message_receive(&value, &text, 0);
            emit("grpc:response", p3(json!({ "res": value, "error": null })));
            emit("grpc:status", p3(json!({ "status": { "code": 0, "details": "", "metadata": {} } })));
        }
        Err(status) => {
            emit("grpc:error", p3(json!({ "error": status_to_json(&status) })));
            emit("grpc:status", p3(json!({ "status": status_to_json(&status) })));
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn server_streaming_call(
    grpc: &mut tonic::client::Grpc<tonic::transport::Channel>,
    path: http::uri::PathAndQuery,
    codec: DynCodec,
    spec: &GrpcSpec,
    input: &MessageDescriptor,
    emit: &Emit,
    p3: P3<'_>,
    host: &ScriptHost,
) {
    let text = spec.messages.first().cloned().unwrap_or_default();
    let text = host.before_message_send(&text, 0);
    let msg = match build_message(input, &text) {
        Ok(m) => m,
        Err(e) => {
            emit("grpc:error", p3(json!({ "error": { "code": 3, "details": e.to_string() } })));
            return;
        }
    };
    let mut request = Request::new(msg);
    apply_metadata(&mut request, &spec.metadata);

    let response = match grpc.server_streaming(request, path, codec).await {
        Ok(r) => r,
        Err(status) => {
            emit("grpc:error", p3(json!({ "error": status_to_json(&status) })));
            emit("grpc:status", p3(json!({ "status": status_to_json(&status) })));
            return;
        }
    };
    let metadata = metadata_to_json(response.metadata());
    emit("grpc:metadata", p3(json!({ "metadata": metadata })));
    let mut stream = response.into_inner();
    let mut received = 0usize;
    loop {
        match stream.message().await {
            Ok(Some(msg)) => {
                let value = message_to_json(&msg);
                let text = serde_json::to_string(&value).unwrap_or_default();
                host.after_message_receive(&value, &text, received);
                received += 1;
                emit("grpc:response", p3(json!({ "res": value, "error": null })));
            }
            Ok(None) => {
                emit("grpc:status", p3(json!({ "status": { "code": 0, "details": "", "metadata": {} } })));
                break;
            }
            Err(status) => {
                emit("grpc:error", p3(json!({ "error": status_to_json(&status) })));
                emit("grpc:status", p3(json!({ "status": status_to_json(&status) })));
                break;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn streaming_call(
    grpc: &mut tonic::client::Grpc<tonic::transport::Channel>,
    path: http::uri::PathAndQuery,
    codec: DynCodec,
    spec: &GrpcSpec,
    input: &MessageDescriptor,
    emit: &Emit,
    p3: P3<'_>,
    cmd_rx: mpsc::UnboundedReceiver<Cmd>,
    server_streaming: bool,
    host: &ScriptHost,
) {
    let mut initial: Vec<DynamicMessage> = Vec::new();
    for (index, text) in spec.messages.iter().enumerate() {
        // 每条出站消息都可以被 before-message-send 改写
        let text = &host.before_message_send(text, index);
        match build_message(input, text) {
            Ok(m) => initial.push(m),
            Err(e) => {
                emit("grpc:error", p3(json!({ "error": { "code": 3, "details": e.to_string() } })));
                return;
            }
        }
    }

    let (tx, rx) = mpsc::channel::<DynamicMessage>(16);
    let mut tx = Some(tx);
    let sent_initial = initial.len();
    for msg in initial {
        if let Some(sender) = tx.as_ref() {
            if sender.send(msg).await.is_err() {
                break;
            }
        }
    }
    let stream = ReceiverStream::new(rx);
    let mut request = Request::new(stream);
    apply_metadata(&mut request, &spec.metadata);

    let response = match grpc.streaming(request, path, codec).await {
        Ok(r) => r,
        Err(status) => {
            emit("grpc:error", p3(json!({ "error": status_to_json(&status) })));
            emit("grpc:status", p3(json!({ "status": status_to_json(&status) })));
            return;
        }
    };
    let metadata = metadata_to_json(response.metadata());
    emit("grpc:metadata", p3(json!({ "metadata": metadata })));
    let mut inbound = response.into_inner();
    let mut cmd_rx = cmd_rx;
    let mut closed = false;
    let mut sent_count = sent_initial;
    let mut received_count = 0usize;

    loop {
        tokio::select! {
            cmd = cmd_rx.recv(), if !closed => {
                match cmd {
                    Some(Cmd::Message(text)) => {
                        // 手工「发送消息」同样要过 before-message-send
                        let text = host.before_message_send(&text, sent_count);
                        sent_count += 1;
                        match build_message(input, &text) {
                            Ok(msg) => {
                                let sent = match tx.as_ref() {
                                    Some(sender) => sender.send(msg).await.is_ok(),
                                    None => false,
                                };
                                if sent {
                                    emit("grpc:message", p3(json!({ "message": text, "timestamp": now_ms() })));
                                } else {
                                    closed = true;
                                    tx = None;
                                }
                            }
                            Err(e) => {
                                emit("grpc:error", p3(json!({ "error": { "code": 3, "details": e.to_string() } })));
                            }
                        }
                    }
                    Some(Cmd::End) | None => {
                        closed = true;
                        tx = None;
                    }
                }
            }
            incoming = inbound.message() => {
                match incoming {
                    Ok(Some(msg)) => {
                        let value = message_to_json(&msg);
                        let text = serde_json::to_string(&value).unwrap_or_default();
                        host.after_message_receive(&value, &text, received_count);
                        received_count += 1;
                        emit("grpc:response", p3(json!({ "res": value, "error": null })));
                        if !server_streaming {
                            emit("grpc:status", p3(json!({ "status": { "code": 0, "details": "", "metadata": {} } })));
                            return;
                        }
                    }
                    Ok(None) => {
                        emit("grpc:status", p3(json!({ "status": { "code": 0, "details": "", "metadata": {} } })));
                        return;
                    }
                    Err(status) => {
                        emit("grpc:error", p3(json!({ "error": status_to_json(&status) })));
                        emit("grpc:status", p3(json!({ "status": status_to_json(&status) })));
                        return;
                    }
                }
            }
            else => {
                emit("grpc:status", p3(json!({ "status": { "code": 0, "details": "", "metadata": {} } })));
                return;
            }
        }
    }
}

#[cfg(test)]
mod script_hooks {
    use super::*;

    type Events = Arc<Mutex<Vec<(&'static str, Value)>>>;

    fn host(scripts: GrpcScripts, vars: &[(&str, &str)]) -> (ScriptHost, Events) {
        let events: Events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let emit: Emit = Arc::new(move |name, data| {
            sink.lock().unwrap().push((name, data));
        });
        let map: std::collections::HashMap<String, String> =
            vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let host = ScriptHost {
            scripts,
            vars: Arc::new(Mutex::new(map.clone())),
            base: json!({
                "request": { "url": "127.0.0.1:50051", "method": "GRPC", "headers": [] },
                "vars": map,
                "collectionPath": "",
                "collectionVars": {},
                "environmentVars": {},
                "globalVars": {},
                "requestInfo": { "name": "req-1", "uid": "req-1" },
            }),
            emit,
            rid: "req-1".to_string(),
            cuid: "col-1".to_string(),
        };
        (host, events)
    }

    fn find(events: &Events, name: &str) -> Vec<Value> {
        events
            .lock()
            .unwrap()
            .iter()
            .filter(|(n, _)| *n == name)
            .map(|(_, d)| d.clone())
            .collect()
    }

    #[test]
    fn before_message_send_returns_rewritten_body() {
        let scripts = GrpcScripts {
            before_message_send: "req.setBody({ name: 'bob' });".to_string(),
            ..Default::default()
        };
        let (host, _events) = host(scripts, &[]);
        assert_eq!(host.before_message_send("{}", 0), r#"{"name":"bob"}"#);
    }

    #[test]
    fn hooks_emit_test_results_with_script_type_and_index() {
        let scripts = GrpcScripts {
            before_message_send: "pm.test('payload ok', () => pm.expect(1).to.equal(1));".to_string(),
            ..Default::default()
        };
        let (host, events) = host(scripts, &[]);
        host.before_message_send("{}", 2);

        let payloads = find(&events, "grpc:test-results");
        assert_eq!(payloads.len(), 1, "应当只推一次 grpc:test-results");
        let payload = &payloads[0];
        // 事件三元组：requestId / collectionUid / eventData
        assert_eq!(payload[0], json!("req-1"));
        assert_eq!(payload[1], json!("col-1"));
        let data = &payload[2];
        assert_eq!(data["scriptType"], json!("before-message-send"));
        assert_eq!(data["messageIndex"], json!(2));
        assert_eq!(data["results"][0]["description"], json!("payload ok"));
        assert_eq!(data["results"][0]["status"], json!("pass"));
    }

    #[test]
    fn after_message_receive_can_assert_on_response_body() {
        let scripts = GrpcScripts {
            after_message_receive:
                "pm.test('name 是 bob', () => pm.expect(pm.response.json().name).to.equal('bob'));"
                    .to_string(),
            ..Default::default()
        };
        let (host, events) = host(scripts, &[]);
        host.after_message_receive(&json!({ "name": "bob" }), r#"{"name":"bob"}"#, 1);

        let payloads = find(&events, "grpc:test-results");
        assert_eq!(payloads.len(), 1);
        assert_eq!(payloads[0][2]["scriptType"], json!("after-message-receive"));
        assert_eq!(payloads[0][2]["messageIndex"], json!(1));
        assert_eq!(payloads[0][2]["results"][0]["status"], json!("pass"));
    }

    #[test]
    fn failing_assertion_reports_fail_not_error() {
        let scripts = GrpcScripts {
            after_message_receive: "pm.test('缺字段', () => pm.expect(pm.response.json().missing).to.equal(1));"
                .to_string(),
            ..Default::default()
        };
        let (host, events) = host(scripts, &[]);
        host.after_message_receive(&json!({}), "{}", 0);

        let payloads = find(&events, "grpc:test-results");
        assert_eq!(payloads.len(), 1);
        assert_eq!(payloads[0][2]["results"][0]["status"], json!("fail"));
        assert!(payloads[0][2]["results"][0]["error"]
            .as_str()
            .unwrap()
            .contains("undefined"));
        // 断言失败不该污染成脚本错误
        assert!(find(&events, "grpc:script-error").is_empty());
    }

    #[test]
    fn broken_script_emits_script_error_with_type() {
        let scripts = GrpcScripts {
            before_call_start: "this is not javascript ((".to_string(),
            ..Default::default()
        };
        let (host, events) = host(scripts, &[]);
        host.before_call_start();

        let payloads = find(&events, "grpc:script-error");
        assert_eq!(payloads.len(), 1);
        assert_eq!(payloads[0][2]["scriptType"], json!("before-call-start"));
        assert!(!payloads[0][2]["errorMessage"].as_str().unwrap().is_empty());
    }

    #[test]
    fn vars_written_in_one_hook_are_visible_in_the_next() {
        let scripts = GrpcScripts {
            before_call_start: "bru.setVar('token', 'abc123');".to_string(),
            before_message_send: "req.setBody({ token: bru.getVar('token') });".to_string(),
            ..Default::default()
        };
        let (host, _events) = host(scripts, &[]);
        host.before_call_start();
        assert_eq!(host.before_message_send("{}", 0), r#"{"token":"abc123"}"#);
    }

    #[test]
    fn empty_scripts_are_noops() {
        let (host, events) = host(GrpcScripts::default(), &[("server", "127.0.0.1")]);
        host.before_call_start();
        host.after_call_end();
        assert_eq!(host.before_message_send("{}", 0), "{}");
        assert!(events.lock().unwrap().is_empty());
    }
}
