//! HTTP 请求执行引擎：脚本 → 插值 → 认证 → reqwest 发送 → 响应规范化。
//!
//! 覆盖：
//! - 认证：basic / bearer / apikey / digest（401 挑战重试）/ awsv4 / wsse /
//!   oauth2（client_credentials、password、refresh_token）；ntlm / oauth1 / edgegrid 仍为占位
//! - 请求体：json / text / xml / sparql / form-urlencoded / multipart-form / file
//! - 脚本：before-request（可改请求）、after-response、tests（QuickJS，见 `scripts`）

use crate::interpolate::{interpolate, run_assertions, AssertionResult, Vars};
use crate::model::{Auth, AuthTyped, HttpRequest};
use crate::scripts::{error_result, run_script, ScriptConsoleLog, ScriptTestResult};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendRequestInput {
    pub item: serde_json::Value,
    pub collection: serde_json::Value,
    pub environment: Option<serde_json::Value>,
    pub variables: Option<serde_json::Value>,
    /// 由命令层按偏好设置 + cookie jar 填好；缺省时只读 item.settings
    #[serde(default)]
    pub options: Option<RequestOptions>,
}

/// 请求级运行参数（偏好设置、cookie、代理、客户端证书）
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestOptions {
    /// 毫秒；0 表示不限时
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    #[serde(default)]
    pub follow_redirects: Option<bool>,
    #[serde(default)]
    pub max_redirects: Option<u32>,
    #[serde(default)]
    pub verify_tls: Option<bool>,
    /// 代理：全局偏好或集合级覆盖，命令层解析好再传进来
    #[serde(default)]
    pub proxy: Option<ProxyConfig>,
    #[serde(default)]
    pub ca_pem: Option<String>,
    /// false = 只信 `ca_pem` 里的自签根，不叠加系统内置根
    #[serde(default)]
    pub keep_default_ca: Option<bool>,
    /// 客户端证书（mTLS）：按最终 URL 的 host 匹配后挂上
    #[serde(default)]
    pub client_certs: Vec<ClientCert>,
    /// 由 cookie jar 生成的 Cookie 头
    #[serde(default)]
    pub cookie_header: Option<String>,
    /// 按最终 URL 动态取 Cookie 头（插值后才知道真实 host，Runner 里每请求都要重算）。
    /// 不参与序列化，只在本进程内传递。
    #[serde(skip)]
    pub cookie_hook: CookieHook,
    /// 命令层已经拿到的 OAuth2 access token（授权码 / implicit 这类交互式流程），
    /// 内核在 auth 配置没有 accessToken 时用它，避免在核心层开授权窗口。
    #[serde(default)]
    pub oauth2_token: Option<String>,
}

/// 代理配置。`url` 形如 `http://127.0.0.1:7890`（也接受 socks5h://）。
///
/// `bypass` 是原版「Proxy bypass」输入框的原文：逗号 / 分号 / 空格分隔，
/// 支持 `*` 通配与 `.example.com` 后缀写法，交给 reqwest 的 `NoProxy` 解析。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProxyConfig {
    pub url: String,
    #[serde(default)]
    pub bypass: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
}

/// 客户端证书条目（mTLS）。`domain` 支持精确 host、`.suffix` 与 `*.suffix` 三种写法。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ClientCert {
    pub domain: String,
    pub cert_pem: String,
    pub key_pem: String,
}

/// 判断证书条目的 domain 是否命中 host
pub fn domain_matches(domain: &str, host: &str) -> bool {
    let domain = domain.trim().to_ascii_lowercase();
    let host = host.trim().to_ascii_lowercase();
    if domain.is_empty() || host.is_empty() {
        return false;
    }
    if domain == host {
        return true;
    }
    let suffix = domain.strip_prefix("*").unwrap_or(&domain);
    if let Some(rest) = suffix.strip_prefix('.') {
        // `.example.com` 与 `*.example.com` 都表示「example.com 的子域」
        return host.ends_with(&format!(".{rest}")) || host == rest;
    }
    false
}

/// `Arc<dyn Fn>` 的 Debug 包装，让 `RequestOptions` 仍可 derive Debug
#[derive(Clone, Default)]
pub struct CookieHook(pub Option<std::sync::Arc<dyn Fn(&str) -> Option<String> + Send + Sync>>);

impl std::fmt::Debug for CookieHook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() {
            "CookieHook(<fn>)"
        } else {
            "CookieHook(null)"
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutedResponse {
    pub state: String,
    pub status: u16,
    pub status_text: String,
    pub data: serde_json::Value,
    pub data_buffer: String,
    pub headers: serde_json::Value,
    pub size: usize,
    pub duration: u64,
    pub timeline: Vec<serde_json::Value>,
    pub stream: bool,
    pub request_sent: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub assertion_results: Vec<AssertionResult>,
    /// tests 脚本（`test()`）结果
    pub test_results: Vec<ScriptTestResult>,
    /// before-request 脚本里的 `test()`
    pub pre_request_test_results: Vec<ScriptTestResult>,
    /// after-response 脚本里的 `test()`
    pub post_response_test_results: Vec<ScriptTestResult>,
    /// 脚本 `bru.setVar` / `req.setVar` 的增量，前端合并进 runtimeVariables
    pub runtime_variables: HashMap<String, String>,
    pub script_logs: Vec<String>,
    /// 脚本 console.* 的结构化日志（同时会以 `main:console-log` 事件实时回推）
    #[serde(default)]
    pub console_logs: Vec<ScriptConsoleLog>,
    pub script_errors: Vec<String>,
    /// 响应的 Set-Cookie，由命令层写入 cookie jar
    #[serde(default)]
    pub set_cookies: Vec<String>,
}

/// 结构化请求：为 digest 重试与 awsv4 签名提供可重建的中间形态
#[derive(Debug, Clone)]
struct Prepared {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: BodyPayload,
}

#[derive(Debug, Clone)]
enum BodyPayload {
    None,
    Bytes(Vec<u8>),
    Form(Vec<(String, String)>),
    Multipart(Vec<PartSpec>),
}

#[derive(Debug, Clone)]
struct PartSpec {
    name: String,
    text: Option<String>,
    file: Option<(Vec<u8>, String, String)>, // bytes, filename, content-type
}

/// 浅合并：`overlay` 的同名键覆盖 `base`（对齐前端 `{ ...base, ...overlay }`）。
fn shallow_overlay(base: Option<&serde_json::Value>, overlay: &serde_json::Value) -> serde_json::Value {
    let mut merged = base.and_then(|b| b.as_object()).cloned().unwrap_or_default();
    if let Some(o) = overlay.as_object() {
        for (k, v) in o {
            merged.insert(k.clone(), v.clone());
        }
    }
    serde_json::Value::Object(merged)
}

/// 把前端「未保存的编辑」(`draft`) 叠到正式字段上。
///
/// Bruno 前端的所有编辑都先进 draft，用户按 Ctrl+S 才写回 `request`/`root`：
/// 请求项是 `item.draft.request`（draft 是整份 item 的克隆），
/// 文件夹是 `folder.draft`（root 形状），集合是 `collection.draft.root`。
/// 后端只读 `request`/`root` 就会拿到**上一次保存的旧值**——表现是
/// 「认证方式下拉已经选了 Bearer / token 已填，发出去的请求却没有 Authorization」，
/// 改 header、body、query、变量也一样不生效。入口统一合并一次，后续只看生效结构。
fn record_console(
    into: &mut Vec<ScriptConsoleLog>,
    incoming: Vec<ScriptConsoleLog>,
    sink: Option<&(dyn Fn(&ScriptConsoleLog) + Send + Sync)>,
) {
    for log in incoming {
        if let Some(callback) = sink {
            callback(&log);
        }
        into.push(log);
    }
}

pub fn merge_draft(node: &serde_json::Value) -> serde_json::Value {
    let Some(src) = node.as_object() else {
        return node.clone();
    };
    let mut out = node.clone();
    if let Some(draft) = src.get("draft").filter(|d| d.is_object()) {
        if src.contains_key("root") {
            // 文件夹：draft 本身就是 root；集合：draft.root 才是根的 draft
            let root_draft = draft.get("root").unwrap_or(draft);
            let merged = shallow_overlay(src.get("root"), root_draft);
            out["root"] = merged;
        } else if let Some(req_draft) = draft.get("request") {
            // 请求项：draft 是整份 item 的克隆，request 直接覆盖
            out["request"] = shallow_overlay(src.get("request"), req_draft);
            for key in ["settings", "app"] {
                if let Some(v) = draft.get(key) {
                    out[key] = v.clone();
                }
            }
        }
    }
    if let Some(items) = src.get("items").and_then(|v| v.as_array()) {
        out["items"] = serde_json::Value::Array(items.iter().map(merge_draft).collect());
    }
    out
}

fn parse_item_request(item: &serde_json::Value) -> anyhow::Result<HttpRequest> {
    let raw = item.get("request").ok_or_else(|| anyhow::anyhow!("item 缺少 request"))?;
    let method = raw.get("method").and_then(|v| v.as_str()).unwrap_or("GET").to_string();
    let url = raw.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let headers = raw
        .get("headers")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|h| {
                    let name = h.get("name")?.as_str()?.to_string();
                    if name.is_empty() {
                        return None;
                    }
                    let value = h.get("value").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let disabled = h.get("enabled").and_then(|v| v.as_bool()) == Some(false)
                        || h.get("disabled").and_then(|v| v.as_bool()) == Some(true);
                    Some(crate::model::HttpHeader {
                        name,
                        value,
                        description: None,
                        disabled: Some(disabled),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let auth = raw.get("auth").and_then(parse_ui_auth);

    let assertions = raw
        .get("assertions")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|a| {
                    let name = a.get("name")?.as_str()?;
                    let value = a.get("value").and_then(|v| v.as_str()).unwrap_or("");
                    let mut parts = value.splitn(2, ' ');
                    let operator = parts.next().unwrap_or("eq").to_string();
                    let expected = parts.next().map(|s| s.to_string());
                    Some(crate::model::Assertion {
                        expression: name.to_string(),
                        operator,
                        value: expected,
                        disabled: a.get("disabled").and_then(|v| v.as_bool()),
                        description: None,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let mut request = HttpRequest {
        info: crate::model::Info {
            name: item.get("name").and_then(|v| v.as_str()).map(|s| s.to_string()),
            r#type: item.get("type").and_then(|v| v.as_str()).map(|s| s.to_string()),
            seq: item.get("seq").and_then(|v| v.as_i64()),
            ..Default::default()
        },
        http: Some(crate::model::HttpDetails {
            method: Some(method),
            url: Some(url),
            headers,
            params: vec![],
            body: None,
            auth,
        }),
        runtime: crate::model::Runtime {
            assertions,
            ..Default::default()
        },
        settings: crate::model::HttpSettings::default(),
        docs: None,
        websocket: None,
        grpc: None,
    };
    request.runtime.scripts = vec![];
    Ok(request)
}

/// 前端 auth 是嵌套形状 `{mode, [mode]: {...}}`；同时兼容旧的扁平形状
fn auth_config<'a>(value: &'a serde_json::Value, mode: &str) -> serde_json::Value {
    if let Some(cfg) = value.get(mode) {
        if cfg.is_object() {
            return cfg.clone();
        }
    }
    let mut flat = value.clone();
    if let Some(obj) = flat.as_object_mut() {
        obj.remove("mode");
    }
    flat
}

pub(crate) fn parse_ui_auth(value: &serde_json::Value) -> Option<Auth> {
    let mode = value.get("mode").and_then(|v| v.as_str()).unwrap_or("none");
    if mode == "none" {
        return None;
    }
    if mode == "inherit" {
        return Some(Auth::Inherit("inherit".into()));
    }
    let cfg = if mode == "akamai-edgegrid" {
        // UI 存的键是 camelCase 的 `akamaiEdgegrid`，而 mode 名带连字符
        value
            .get("akamaiEdgegrid")
            .filter(|v| v.is_object())
            .cloned()
            .unwrap_or_else(|| auth_config(value, mode))
    } else {
        auth_config(value, mode)
    };
    let s = |key: &str| cfg.get(key).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let typed = match mode {
        "basic" => AuthTyped::Basic {
            username: Some(s("username")),
            password: Some(s("password")),
        },
        "bearer" => AuthTyped::Bearer { token: Some(s("token")) },
        "apikey" => AuthTyped::ApiKey {
            key: Some(s("key")),
            value: Some(s("value")),
            placement: cfg.get("placement").and_then(|v| v.as_str()).map(|x| {
                if x == "queryparams" {
                    "query".to_string()
                } else {
                    x.to_string()
                }
            }),
        },
        "digest" => AuthTyped::Digest {
            username: Some(s("username")),
            password: Some(s("password")),
        },
        "ntlm" => AuthTyped::Ntlm {
            username: Some(s("username")),
            password: Some(s("password")),
            domain: Some(s("domain")),
        },
        "wsse" => AuthTyped::Wsse {
            username: Some(s("username")),
            password: Some(s("password")),
        },
        "awsv4" => AuthTyped::AwsV4 {
            access_key_id: cfg.get("accessKeyId").and_then(|v| v.as_str()).map(|s| s.to_string()),
            secret_access_key: cfg.get("secretAccessKey").and_then(|v| v.as_str()).map(|s| s.to_string()),
            session_token: cfg.get("sessionToken").and_then(|v| v.as_str()).map(|s| s.to_string()),
            service: cfg.get("service").and_then(|v| v.as_str()).map(|s| s.to_string()),
            region: cfg.get("region").and_then(|v| v.as_str()).map(|s| s.to_string()),
            profile_name: cfg.get("profileName").and_then(|v| v.as_str()).map(|s| s.to_string()),
        },
        "oauth2" => AuthTyped::OAuth2(cfg),
        "oauth1" => AuthTyped::OAuth1(cfg),
        "akamai-edgegrid" => AuthTyped::EdgeGrid(cfg),
        _ => AuthTyped::Unknown,
    };
    Some(Auth::Typed(typed))
}

/// 读取节点上 UI 形状的 auth：请求节点是 `request.auth`，
/// 文件夹/集合根是 `root.request.auth`（见 collection.rs 的 normalize_defaults）。
fn node_ui_auth<'a>(node: &'a serde_json::Value) -> Option<&'a serde_json::Value> {
    node.get("request")
        .and_then(|r| r.get("auth"))
        .or_else(|| {
            node.get("root")
                .and_then(|r| r.get("request"))
                .and_then(|r| r.get("auth"))
        })
        .or_else(|| node.get("auth"))
}

/// 按 uid 在集合树里找链路：成功后 `trail` 是从集合到 item 的祖先链（末项是 item 自身）。
fn collect_item_trail<'a>(
    items: &'a [serde_json::Value],
    uid: &str,
    trail: &mut Vec<&'a serde_json::Value>,
) -> bool {
    for node in items {
        trail.push(node);
        if node.get("uid").and_then(|v| v.as_str()) == Some(uid) {
            return true;
        }
        if let Some(children) = node.get("items").and_then(|v| v.as_array()) {
            if collect_item_trail(children, uid, trail) {
                return true;
            }
        }
        trail.pop();
    }
    false
}

/// `auth: inherit` 的后端解析，语义对齐前端 `utils/auth.js#getEffectiveAuthSource`：
/// 由深到浅取第一个声明了具体认证的祖先文件夹，都没有就回落到集合根认证。
fn ancestor_ui_auth<'a>(
    item: &serde_json::Value,
    collection: &'a serde_json::Value,
) -> Option<&'a serde_json::Value> {
    let uid = item.get("uid").and_then(|v| v.as_str()).unwrap_or("");
    let mut trail: Vec<&serde_json::Value> = Vec::new();
    let found = !uid.is_empty()
        && collection
            .get("items")
            .and_then(|v| v.as_array())
            .map(|items| collect_item_trail(items, uid, &mut trail))
            .unwrap_or(false);
    if found {
        // trail 末位是 item 自身，跳过它只看祖先文件夹
        for node in trail.iter().rev().skip(1) {
            if node.get("type").and_then(|v| v.as_str()) != Some("folder") {
                continue;
            }
            let Some(auth) = node_ui_auth(node) else { continue };
            match parse_ui_auth(auth) {
                // 文件夹自己也是 inherit / none：继续往上找
                None | Some(Auth::Inherit(_)) => continue,
                _ => return Some(auth),
            }
        }
    }
    collection.get("root").and_then(node_ui_auth)
}

fn inherited_auth(item: &serde_json::Value, collection: &serde_json::Value) -> Option<Auth> {
    let auth = ancestor_ui_auth(item, collection)?;
    match parse_ui_auth(auth) {
        // 集合根也是 inherit 就真的没有可继承的认证，按无认证处理（避免自引用死循环）
        None | Some(Auth::Inherit(_)) => None,
        other => other,
    }
}

/// 给命令层（取 OAuth2 token 之类）用的公开入口：返回 item 实际生效的 **UI 形状** auth。
/// 自己的 auth 不是 inherit / none 就用它，否则沿祖先链找，最后回落集合根。
pub fn effective_ui_auth(
    item: &serde_json::Value,
    collection: &serde_json::Value,
) -> Option<serde_json::Value> {
    let own = node_ui_auth(item);
    let mode = own
        .and_then(|a| a.get("mode"))
        .and_then(|v| v.as_str())
        .unwrap_or("none");
    match mode {
        "inherit" => ancestor_ui_auth(item, collection).cloned(),
        "none" | "" => None,
        _ => own.cloned(),
    }
}

/// 把 `auth: inherit` 换成上游实际生效的认证；非 inherit 原样保留。
fn resolve_inherited_auth(
    req: &mut HttpRequest,
    item: &serde_json::Value,
    collection: &serde_json::Value,
) {
    let Some(http) = req.http.as_mut() else { return };
    if !matches!(http.auth, Some(Auth::Inherit(_))) {
        return;
    }
    http.auth = inherited_auth(item, collection);
}

fn collect_vars(input: &SendRequestInput) -> Vars {
    let mut layers: Vec<Vars> = Vec::new();
    // 全局环境变量由前端塞在 collection.globalEnvironmentVariables（选中那个全局环境的变量），
    // 优先级最低：globalEnv < collection < environment < request < runtime。
    // 漏掉这一层会让 `{{globalVar}}` 原样留在 URL 里，reqwest 报 "builder error"（相对地址）。
    // WS / gRPC 走的 net::build_vars 已经有这层，HTTP 必须保持一致。
    if let Some(global) = input.collection.get("globalEnvironmentVariables") {
        layers.push(json_vars(Some(global)));
    }
    // `.env` 文件只喂给 `{{process.env.X}}`，用带前缀的键与普通变量隔离。
    layers.push(crate::dotenv::process_env_layer(&input.collection));
    if let Some(root) = input.collection.get("root") {
        // 前端集合对象有两种形状：`root.vars.req`（内存集合）与
        // `root.request.vars.req`（main:collection-tree-loaded 的 payload）
        let holder = root.get("request").unwrap_or(root);
        let vars = holder
            .get("vars")
            .and_then(|v| v.get("req").or(Some(v)))
            .or_else(|| holder.get("variables"));
        layers.push(json_vars(vars));
    }
    if let Some(env) = &input.environment {
        layers.push(json_vars(env.get("variables")));
    }
    if let Some(req) = input.item.get("request") {
        if let Some(vars) = req.get("vars").and_then(|v| v.get("req")) {
            layers.push(json_vars(Some(vars)));
        }
    }
    if let Some(vars) = &input.variables {
        layers.push(json_vars(Some(vars)));
    }
    crate::interpolate::merge_vars(&layers)
}

/// 给脚本的 pm.* 作用域提供各层原始变量（合并后的 vars 给 pm.variables）。
fn collection_vars(input: &SendRequestInput) -> Vars {
    let Some(root) = input.collection.get("root") else {
        return Vars::new();
    };
    let holder = root.get("request").unwrap_or(root);
    let vars = holder
        .get("vars")
        .and_then(|v| v.get("req").or(Some(v)))
        .or_else(|| holder.get("variables"));
    json_vars(vars)
}

fn environment_vars(input: &SendRequestInput) -> Vars {
    input
        .environment
        .as_ref()
        .map(|env| json_vars(env.get("variables")))
        .unwrap_or_default()
}

pub(crate) fn json_vars(value: Option<&serde_json::Value>) -> Vars {
    let mut out = Vars::new();
    let Some(value) = value else { return out };
    if let Some(map) = value.as_object() {
        for (k, v) in map {
            if let Some(s) = v.as_str() {
                out.insert(k.clone(), s.to_string());
            } else if v.is_number() || v.is_boolean() {
                out.insert(k.clone(), v.to_string());
            }
        }
    }
    if let Some(arr) = value.as_array() {
        for entry in arr {
            let name = entry.get("name").and_then(|v| v.as_str());
            let val: Option<String> = entry
                .get("value")
                .and_then(|v| v.as_str().map(|s| s.to_string()).or_else(|| v.as_i64().map(|n| n.to_string())));
            if let (Some(name), Some(val)) = (name, val) {
                if entry.get("enabled").and_then(|v| v.as_bool()) != Some(false) {
                    out.insert(name.to_string(), val);
                }
            }
        }
    }
    out
}

fn script_text(item: &serde_json::Value, path: &[&str]) -> String {
    let mut cur = item.get("request");
    for part in path {
        cur = cur.and_then(|v| v.get(*part));
    }
    cur.and_then(|v| v.as_str()).unwrap_or("").to_string()
}

fn collection_path(input: &SendRequestInput) -> String {
    input
        .collection
        .get("pathname")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .or_else(|| {
            input
                .collection
                .get("path")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_default()
}

pub async fn execute_request(input: SendRequestInput) -> anyhow::Result<ExecutedResponse> {
    execute_request_with(input, None).await
}

/// 带控制台日志回调的请求执行：脚本里每次 `console.*` 都会立刻回调，
/// 这样脚本先在请求失败前打出的日志也不会丢（原版 Electron 是实时发送事件）。
pub async fn execute_request_with(
    mut input: SendRequestInput,
    on_console: Option<&(dyn Fn(&ScriptConsoleLog) + Send + Sync)>,
) -> anyhow::Result<ExecutedResponse> {
    // 前端把未保存的编辑放在 draft 里；先合并，否则认证/头/body/参数全是旧值。
    input.item = merge_draft(&input.item);
    input.collection = merge_draft(&input.collection);
    let started = Instant::now();
    let mut vars = collect_vars(&input);
    let base = collection_path(&input);
    let script_collection_vars = collection_vars(&input);
    let script_environment_vars = environment_vars(&input);
    let script_global_vars = input
        .variables
        .as_ref()
        .map(|v| json_vars(Some(v)))
        .unwrap_or_default();
    let request_info = serde_json::json!({
        "name": input.item.get("name").and_then(|v| v.as_str()).unwrap_or(""),
        "uid": input.item.get("uid").and_then(|v| v.as_str()).unwrap_or(""),
    });
    let mut item = input.item.clone();
    let mut pre_tests: Vec<ScriptTestResult> = vec![];
    let mut logs: Vec<String> = vec![];
    let mut console_logs: Vec<ScriptConsoleLog> = vec![];
    let mut script_errors: Vec<String> = vec![];
    let mut body_override: Option<String> = None;
    let mut script_vars: HashMap<String, String> = HashMap::new();

    // ---------- before-request ----------
    let before_code = script_text(&item, &["script", "req"]);
    if !before_code.trim().is_empty() {
        let payload = serde_json::json!({
            "request": item.get("request").cloned().unwrap_or(serde_json::json!({})),
            "vars": vars,
            "collectionPath": base,
            "collectionVars": script_collection_vars.clone(),
            "environmentVars": script_environment_vars.clone(),
            "globalVars": script_global_vars.clone(),
            "requestInfo": request_info.clone(),
            "eventName": "prerequest",
        });
        match run_script(&before_code, &payload) {
            Ok(out) => {
                if let Some(req) = out.request {
                    if let Some(obj) = item.get_mut("request") {
                        *obj = req;
                    }
                }
                for (k, v) in out.vars {
                    vars.insert(k.clone(), v.clone());
                    script_vars.insert(k, v);
                }
                logs.extend(out.logs);
                record_console(&mut console_logs, out.console_logs, on_console);
                script_errors.extend(out.errors);
                pre_tests.extend(out.tests);
                body_override = out.body_override;
            }
            Err(e) => {
                pre_tests.push(error_result("before-request 脚本执行失败", &e));
                script_errors.push(e);
            }
        }
    }

    // ---------- 解析 + 插值 ----------
    let mut req = parse_item_request(&item)?;
    // `auth: inherit` 只在前端做了展示解析（utils/auth.js），后端必须自己再走一遍：
    // 否则界面显示“继承自集合的 Bearer Token”，实际发出的请求却不带 Authorization，服务端 401。
    resolve_inherited_auth(&mut req, &item, &input.collection);
    let http = req.http.as_ref().ok_or_else(|| anyhow::anyhow!("请求缺少 http 段"))?;
    let method = http.method.clone().unwrap_or_else(|| "GET".into()).to_uppercase();
    let mut url = interpolate(http.url.as_deref().unwrap_or(""), &vars);
    if url.is_empty() {
        anyhow::bail!("请求 URL 为空");
    }
    let mut headers: Vec<(String, String)> = http
        .headers
        .iter()
        .filter(|h| h.disabled != Some(true) && !h.name.is_empty())
        .map(|h| (h.name.clone(), interpolate(&h.value, &vars)))
        .collect();

    // cookie jar：用户手写的 Cookie 头优先，否则用 jar 里的
    let jar_cookie = input
        .options
        .as_ref()
        .and_then(|o| match &o.cookie_hook.0 {
            // 动态 hook：拿最终 URL 现算，Runner 里每个请求都不同 host
            Some(hook) => hook(&url),
            None => o.cookie_header.clone(),
        })
        .filter(|c| !c.is_empty());
    if let Some(cookie) = jar_cookie {
        if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("cookie")) {
            headers.push(("cookie".into(), cookie));
        }
    }

    // query 参数（params.type=query）并入 URL。
    // Bruno 的 URL 是 query 的 source of truth：导入/编辑参数时前端已把 query 写回 URL，
    // 此时直接发送，避免重复追加；旧数据（URL 不带 query、参数只在 params 里）仍在此补齐。
    let has_query_in_url = url
        .split('#')
        .next()
        .unwrap_or("")
        .contains('?');
    if !has_query_in_url {
        if let Some(params) = item
            .get("request")
            .and_then(|r| r.get("params"))
            .and_then(|v| v.as_array())
        {
            let pairs: Vec<(String, String)> = params
                .iter()
                .filter(|p| p.get("enabled").and_then(|v| v.as_bool()) != Some(false))
                .filter(|p| p.get("type").and_then(|v| v.as_str()).unwrap_or("query") == "query")
                .filter_map(|p| {
                    let name = p.get("name").and_then(|v| v.as_str())?;
                    if name.is_empty() {
                        return None;
                    }
                    Some((
                        name.to_string(),
                        interpolate(p.get("value").and_then(|v| v.as_str()).unwrap_or(""), &vars),
                    ))
                })
                .collect();
            // 没有参数时不要触碰 URL，否则 url crate 会留下一个空的 `?`
            if !pairs.is_empty() {
                let mut parsed = url::Url::parse(&url)?;
                {
                    let mut query = parsed.query_pairs_mut();
                    for (k, v) in &pairs {
                        query.append_pair(k, v);
                    }
                }
                url = parsed.to_string();
            }
        }
    }

    // ---------- 认证：先处理不需要请求体的 ----------
    let mut extra_headers: Vec<(String, String)> = Vec::new();
    let mut digest_auth: Option<(String, String)> = None;
    // NTLM 需要 401 挑战后二次发送，凭据先存下来
    let mut ntlm_auth: Option<(String, String, String)> = None;
    let client = build_client(&item, input.options.as_ref(), &url)?;

    if let Some(Auth::Typed(auth)) = &http.auth {
        match auth {
            AuthTyped::Basic { username, password } => {
                let u = interpolate(username.as_deref().unwrap_or(""), &vars);
                let p = interpolate(password.as_deref().unwrap_or(""), &vars);
                let token = base64::engine::general_purpose::STANDARD.encode(format!("{u}:{p}"));
                extra_headers.push(("authorization".into(), format!("Basic {token}")));
            }
            AuthTyped::Bearer { token } => {
                let t = interpolate(token.as_deref().unwrap_or(""), &vars);
                extra_headers.push(("authorization".into(), format!("Bearer {t}")));
            }
            AuthTyped::ApiKey { key, value, placement } => {
                let k = interpolate(key.as_deref().unwrap_or(""), &vars);
                let v = interpolate(value.as_deref().unwrap_or(""), &vars);
                if placement.as_deref() == Some("query") {
                    let mut parsed = url::Url::parse(&url)?;
                    parsed.query_pairs_mut().append_pair(&k, &v);
                    url = parsed.to_string();
                } else {
                    extra_headers.push((k, v));
                }
            }
            AuthTyped::Digest { username, password } => {
                digest_auth = Some((
                    interpolate(username.as_deref().unwrap_or(""), &vars),
                    interpolate(password.as_deref().unwrap_or(""), &vars),
                ));
            }
            AuthTyped::Wsse { username, password } => {
                let u = interpolate(username.as_deref().unwrap_or(""), &vars);
                let p = interpolate(password.as_deref().unwrap_or(""), &vars);
                if let Some(header) = wsse_header(&u, &p) {
                    extra_headers.push(("x-wsse".into(), header));
                }
            }
            AuthTyped::OAuth2(cfg) => {
                // 交互式流程的 token 由命令层先拿到，这里只在配置没有 token 时补进去
                let mut cfg = cfg.clone();
                let has_token = cfg
                    .get("accessToken")
                    .and_then(|v| v.as_str())
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false);
                if !has_token {
                    if let Some(token) = input.options.as_ref().and_then(|o| o.oauth2_token.clone()) {
                        if let Some(obj) = cfg.as_object_mut() {
                            obj.insert("accessToken".into(), serde_json::json!(token));
                        }
                    }
                }
                let cfg = &cfg;
                match fetch_oauth2_token(&client, cfg, &vars).await {
                    Ok(token) => {
                        let placement = cfg.get("tokenPlacement").and_then(|v| v.as_str()).unwrap_or("header");
                        if placement == "url" {
                            let key = cfg.get("tokenQueryKey").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).unwrap_or("access_token");
                            let mut parsed = url::Url::parse(&url)?;
                            parsed.query_pairs_mut().append_pair(key, &token);
                            url = parsed.to_string();
                        } else {
                            let prefix = cfg
                                .get("tokenHeaderPrefix")
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.is_empty())
                                .unwrap_or("Bearer");
                            extra_headers.push(("authorization".into(), format!("{prefix} {token}")));
                        }
                    }
                    Err(e) => script_errors.push(format!("OAuth2 获取 token 失败：{e}")),
                }
            }
            AuthTyped::Ntlm { username, password, domain } => {
                let u = interpolate(username.as_deref().unwrap_or(""), &vars);
                let p = interpolate(password.as_deref().unwrap_or(""), &vars);
                let d = interpolate(domain.as_deref().unwrap_or(""), &vars);
                if u.is_empty() {
                    script_errors.push("NTLM：username 为空，已跳过认证".into());
                } else {
                    ntlm_auth = Some((u, p, d));
                    // 先发 Type1；服务端随后在 401 里给出 Type2 挑战
                    extra_headers.push(("authorization".into(), format!("NTLM {}", crate::ntlm::negotiate())));
                }
            }
            AuthTyped::AwsV4 {
                access_key_id,
                secret_access_key,
                session_token,
                service,
                region,
                ..
            } => {
                // 签名依赖最终 body，延后到 body 构建之后
                let _ = (access_key_id, secret_access_key, session_token, service, region);
            }
            _ => {}
        }
    }

    // ---------- body ----------
    let mut body = build_body(&item, &vars, &base, body_override.as_deref(), &mut headers)?;

    // ---------- awsv4 签名（需要 payload hash） ----------
    if let Some(Auth::Typed(AuthTyped::AwsV4 {
        access_key_id,
        secret_access_key,
        session_token,
        service,
        region,
        ..
    })) = &http.auth
    {
        let ak = interpolate(access_key_id.as_deref().unwrap_or(""), &vars);
        let sk = interpolate(secret_access_key.as_deref().unwrap_or(""), &vars);
        let token = session_token.as_deref().map(|t| interpolate(t, &vars)).filter(|t| !t.is_empty());
        if ak.is_empty() || sk.is_empty() {
            script_errors.push("AWSv4：accessKeyId / secretAccessKey 为空，已跳过签名".into());
        } else {
            let payload_hash = match &body {
                BodyPayload::Bytes(bytes) => hex::encode(Sha256::digest(bytes)),
                BodyPayload::Form(_) | BodyPayload::Multipart(_) => "UNSIGNED-PAYLOAD".to_string(),
                BodyPayload::None => hex::encode(Sha256::digest(b"")),
            };
            // 参与签名的 x-amz-* 头必须先放进 extra，签名与实际发送才一致
            let (amz_date, _) = utc_now();
            extra_headers.push(("x-amz-date".into(), amz_date));
            extra_headers.push(("x-amz-content-sha256".into(), payload_hash.clone()));
            if let Some(token) = token.as_deref() {
                extra_headers.push(("x-amz-security-token".into(), token.to_string()));
            }
            match aws_v4_authorization(
                &method,
                &url,
                &headers,
                &extra_headers,
                &payload_hash,
                &ak,
                &sk,
                token.as_deref(),
                service.as_deref(),
                region.as_deref(),
            ) {
                Ok((auth_header, _, _)) => {
                    extra_headers.push(("authorization".into(), auth_header));
                }
                Err(e) => script_errors.push(format!("AWSv4 签名失败：{e}")),
            }
        }
    }

    // ---------- OAuth1 / EdgeGrid 签名（都要看最终 body） ----------
    if let Some(Auth::Typed(typed)) = &http.auth {
        let all_headers: Vec<(String, String)> = headers
            .iter()
            .chain(extra_headers.iter())
            .cloned()
            .collect();
        match typed {
            AuthTyped::OAuth1(cfg_json) => {
                let cfg = crate::oauth1::config_from_json(cfg_json, &vars);
                let form_pairs = match &body {
                    BodyPayload::Form(pairs) => Some(pairs.clone()),
                    _ => None,
                };
                let text = body_text(&body);
                match crate::oauth1::sign(
                    &cfg,
                    &method,
                    &url,
                    &all_headers,
                    form_pairs.as_deref(),
                    text.as_deref(),
                ) {
                    Ok(signed) => {
                        if let Some(auth) = signed.authorization {
                            extra_headers.retain(|(k, _)| !k.eq_ignore_ascii_case("authorization"));
                            extra_headers.push(("authorization".into(), auth));
                        }
                        if !signed.query_params.is_empty() {
                            match set_query_params(&url, &signed.query_params) {
                                Ok(next) => url = next,
                                Err(e) => script_errors.push(format!("OAuth1 参数写入 URL 失败：{e}")),
                            }
                        }
                        if !signed.body_params.is_empty() {
                            body = apply_body_params(body, &signed.body_params, &mut headers);
                        }
                    }
                    Err(e) => script_errors.push(format!("OAuth1 签名失败：{e}")),
                }
            }
            AuthTyped::EdgeGrid(cfg_json) => {
                let text = body_text(&body);
                match crate::edgegrid::sign(
                    cfg_json,
                    &vars,
                    &method,
                    &url,
                    &all_headers,
                    text.as_deref(),
                ) {
                    Ok(header) => {
                        extra_headers.retain(|(k, _)| !k.eq_ignore_ascii_case("authorization"));
                        extra_headers.push(("authorization".into(), header));
                    }
                    Err(e) => script_errors.push(format!("EdgeGrid 签名失败：{e}")),
                }
            }
            _ => {}
        }
    }

    let prepared = Prepared {
        method: method.clone(),
        url: url.clone(),
        headers: headers.clone(),
        body,
    };

    // ---------- 发送 ----------
    let mut response = match send_prepared(&client, &prepared, &extra_headers).await {
        Ok(r) => r,
        // 用 `{:#}` 带出 source 链：reqwest 的 Display 只有干巴巴的 "builder error"，
        // 真正的根因（相对 URL / 非法 header / TLS）在 Caused by 里。
        Err(e) => return Ok(error_response(&started, format!("{e:#}"))),
    };

    // NTLM：401 挑战 → Type3（Type1 已在 extra_headers 里发出）
    if response.status().as_u16() == 401 {
        if let Some((username, password, domain)) = ntlm_auth.take() {
            let mut challenges = www_authenticate(&response);
            for _ in 0..3 {
                let type2 = challenges
                    .iter()
                    .find_map(|h| crate::ntlm::challenge_value(h));
                let value = match type2 {
                    Some(challenge) => match crate::ntlm::authenticate(&challenge, &username, &password, &domain) {
                        Ok(v) => v,
                        Err(e) => {
                            script_errors.push(format!("NTLM 认证失败：{e}"));
                            break;
                        }
                    },
                    // 服务端只回裸 `NTLM`：再发一次 Type1
                    None if challenges.iter().any(|h| crate::ntlm::is_ntlm_challenge(h)) => {
                        crate::ntlm::negotiate()
                    }
                    None => break,
                };
                let mut retry_headers = extra_headers.clone();
                retry_headers.retain(|(k, _)| !k.eq_ignore_ascii_case("authorization"));
                retry_headers.push(("authorization".into(), format!("NTLM {value}")));
                match send_prepared(&client, &prepared, &retry_headers).await {
                    Ok(r) => response = r,
                    Err(e) => return Ok(error_response(&started, format!("{e:#}"))),
                }
                if response.status().as_u16() != 401 {
                    break;
                }
                challenges = www_authenticate(&response);
            }
        }
    }

    // digest：401 挑战后重试一次
    if response.status().as_u16() == 401 {
        if let Some((username, password)) = digest_auth {
            if let Some(challenge) = response
                .headers()
                .get("www-authenticate")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string())
            {
                if let Some(auth_header) = digest_authorization(&challenge, &username, &password, &method, &url) {
                    let mut retry_headers = extra_headers.clone();
                    retry_headers.push(("authorization".into(), auth_header));
                    match send_prepared(&client, &prepared, &retry_headers).await {
                        Ok(r) => response = r,
                        Err(e) => return Ok(error_response(&started, format!("{e:#}"))),
                    }
                }
            }
        }
    }

    let status = response.status().as_u16();
    let status_text = response.status().canonical_reason().unwrap_or("").to_string();
    let response_headers: HashMap<String, String> = response
        .headers()
        .iter()
        .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    // 多个 Set-Cookie 会被 reqwest 合并在一个头里，按行拆开
    let set_cookies: Vec<String> = response
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|raw| {
            raw.split("\n")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
        })
        .collect();
    let headers_json = serde_json::to_value(&response_headers).unwrap_or_default();
    let body_bytes = response.bytes().await?.to_vec();
    let size = body_bytes.len();
    let data_buffer = base64::engine::general_purpose::STANDARD.encode(&body_bytes);
    let body_text = String::from_utf8_lossy(&body_bytes).to_string();
    let data = serde_json::from_str::<serde_json::Value>(&body_text)
        .unwrap_or(serde_json::Value::String(body_text.clone()));

    // ---------- 响应后脚本 ----------
    let response_payload = serde_json::json!({
        "status": status,
        "statusText": status_text,
        "data": data,
        "bodyText": body_text,
        "headers": response_headers,
        "duration": started.elapsed().as_millis() as u64,
        "size": size,
    });
    let mut test_results: Vec<ScriptTestResult> = vec![];
    let mut post_tests: Vec<ScriptTestResult> = vec![];

    let tests_code = script_text(&item, &["tests"]);
    if !tests_code.trim().is_empty() {
        let payload = serde_json::json!({
            "response": response_payload,
            "request": item.get("request").cloned().unwrap_or(serde_json::json!({})),
            "vars": vars,
            "collectionPath": base,
            "collectionVars": script_collection_vars.clone(),
            "environmentVars": script_environment_vars.clone(),
            "globalVars": script_global_vars.clone(),
            "requestInfo": request_info.clone(),
            "eventName": "test",
        });
        match run_script(&tests_code, &payload) {
            Ok(out) => {
                test_results.extend(out.tests);
                logs.extend(out.logs);
                record_console(&mut console_logs, out.console_logs, on_console);
                script_errors.extend(out.errors);
            }
            Err(e) => test_results.push(error_result("tests 脚本执行失败", &e)),
        }
    }
    let after_code = script_text(&item, &["script", "res"]);
    if !after_code.trim().is_empty() {
        let payload = serde_json::json!({
            "response": response_payload,
            "request": item.get("request").cloned().unwrap_or(serde_json::json!({})),
            "vars": vars,
            "collectionPath": base,
            "collectionVars": script_collection_vars.clone(),
            "environmentVars": script_environment_vars.clone(),
            "globalVars": script_global_vars.clone(),
            "requestInfo": request_info.clone(),
            "eventName": "test",
        });
        match run_script(&after_code, &payload) {
            Ok(out) => {
                post_tests.extend(out.tests);
                logs.extend(out.logs);
                record_console(&mut console_logs, out.console_logs, on_console);
                script_errors.extend(out.errors);
                if let Some(body) = out.body_override {
                    let _ = body;
                }
                for (k, v) in out.vars {
                    script_vars.insert(k, v);
                }
            }
            Err(e) => post_tests.push(error_result("after-response 脚本执行失败", &e)),
        }
    }

    let assertion_results = run_assertions(
        &req.runtime.assertions,
        status,
        &status_text,
        &body_text,
        if data.is_object() { Some(&data) } else { None },
    );

    let sent_headers: Vec<serde_json::Value> = headers
        .iter()
        .chain(extra_headers.iter())
        .map(|(k, v)| serde_json::json!({ "name": k, "value": v }))
        .collect();

    Ok(ExecutedResponse {
        state: "success".into(),
        status,
        status_text,
        data,
        data_buffer,
        headers: headers_json,
        size,
        duration: started.elapsed().as_millis() as u64,
        timeline: vec![],
        stream: false,
        request_sent: serde_json::json!({
            "url": url,
            "method": method,
            "headers": sent_headers,
            "timestamp": std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .map(|d| d.as_millis())
                .unwrap_or(0),
        }),
        error: None,
        assertion_results,
        test_results,
        pre_request_test_results: pre_tests,
        post_response_test_results: post_tests,
        runtime_variables: script_vars,
        script_logs: logs,
        console_logs,
        script_errors,
        set_cookies,
    })
}

fn error_response(started: &Instant, error: String) -> ExecutedResponse {
    ExecutedResponse {
        state: "error".into(),
        status: 0,
        status_text: String::new(),
        data: serde_json::Value::Null,
        data_buffer: String::new(),
        headers: serde_json::json!({}),
        size: 0,
        duration: started.elapsed().as_millis() as u64,
        timeline: vec![],
        stream: false,
        request_sent: serde_json::json!({}),
        error: Some(error),
        assertion_results: vec![],
        test_results: vec![],
        pre_request_test_results: vec![],
        post_response_test_results: vec![],
        runtime_variables: HashMap::new(),
        script_logs: vec![],
        console_logs: vec![],
        script_errors: vec![],
        set_cookies: vec![],
    }
}

/// 按请求设置 + 偏好设置构建 HTTP client。
/// 优先级：`input.options`（偏好设置注入） > `item.settings`（请求级） > 默认值。
fn build_client(
    item: &serde_json::Value,
    options: Option<&RequestOptions>,
    url: &str,
) -> anyhow::Result<reqwest::Client> {
    let opts = options.cloned().unwrap_or_default();
    let setting_timeout = item
        .pointer("/settings/timeout")
        .and_then(|v| v.as_u64())
        .filter(|v| *v > 0);
    let timeout_ms = opts.timeout_ms.or(setting_timeout).unwrap_or(0);
    let follow = opts
        .follow_redirects
        .or_else(|| item.pointer("/settings/followRedirects").and_then(|v| v.as_bool()))
        .unwrap_or(true);
    let max_redirects = opts
        .max_redirects
        .or_else(|| {
            item.pointer("/settings/maxRedirects")
                .and_then(|v| v.as_u64())
                .map(|v| v as u32)
        })
        .unwrap_or(10);
    let verify = opts.verify_tls.unwrap_or(true);

    let mut builder = reqwest::Client::builder();
    if timeout_ms > 0 {
        builder = builder.timeout(std::time::Duration::from_millis(timeout_ms));
    }
    builder = builder.redirect(if follow {
        reqwest::redirect::Policy::limited(max_redirects.max(1) as usize)
    } else {
        reqwest::redirect::Policy::none()
    });
    if !verify {
        builder = builder.danger_accept_invalid_certs(true);
    }
    // 自定义 CA：keep_default_ca=false 时只信这份证书（内网自签场景）
    if let Some(keep) = opts.keep_default_ca {
        builder = builder.tls_built_in_root_certs(keep);
    }
    if let Some(pem) = opts.ca_pem.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        match reqwest::Certificate::from_pem_bundle(pem.as_bytes()) {
            Ok(certs) if !certs.is_empty() => {
                for cert in certs {
                    builder = builder.add_root_certificate(cert);
                }
            }
            Ok(_) => {}
            Err(e) => {
                return Err(anyhow::anyhow!("自定义 CA 证书解析失败（需要 PEM 格式）：{e}"));
            }
        }
    }
    // 客户端证书：按最终 URL 的 host 选一条
    if let Some(host) = url::Url::parse(url).ok().and_then(|u| u.host_str().map(|h| h.to_string())) {
        if let Some(cert) = opts.client_certs.iter().find(|c| domain_matches(&c.domain, &host)) {
            let pem = format!("{}\n{}", cert.cert_pem.trim(), cert.key_pem.trim());
            match reqwest::Identity::from_pem(pem.as_bytes()) {
                Ok(identity) => builder = builder.identity(identity),
                Err(e) => {
                    return Err(anyhow::anyhow!(
                        "客户端证书解析失败（`{}`，需要 PEM 证书+私钥）：{e}",
                        cert.domain
                    ))
                }
            }
        }
    }
    if let Some(proxy) = opts.proxy.as_ref().filter(|p| !p.url.trim().is_empty()) {
        let mut p = reqwest::Proxy::all(proxy.url.trim())
            .map_err(|e| anyhow::anyhow!("代理地址无效 `{}`：{e}", proxy.url.trim()))?;
        if let Some(bypass) = proxy.bypass.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            p = p.no_proxy(reqwest::NoProxy::from_string(bypass));
        }
        let (user, pass) = (
            proxy.username.as_deref().unwrap_or(""),
            proxy.password.as_deref().unwrap_or(""),
        );
        if !user.is_empty() {
            p = p.basic_auth(user, pass);
        }
        builder = builder.proxy(p);
    }
    builder.build().map_err(|e| anyhow::anyhow!(e))
}

fn resolve_path(base: &str, raw: &str) -> PathBuf {
    let path = Path::new(raw);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        PathBuf::from(base).join(path)
    }
}

/// 构建请求体；同时补齐 content-type（不覆盖用户显式设置的同名头）
fn build_body(
    item: &serde_json::Value,
    vars: &Vars,
    base: &str,
    body_override: Option<&str>,
    headers: &mut Vec<(String, String)>,
) -> anyhow::Result<BodyPayload> {
    let has_header = |headers: &Vec<(String, String)>, name: &str| {
        headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(name))
    };
    if let Some(raw) = body_override {
        if !has_header(headers, "content-type") {
            headers.push(("content-type".into(), "text/plain".into()));
        }
        return Ok(BodyPayload::Bytes(raw.as_bytes().to_vec()));
    }
    let Some(body) = item.get("request").and_then(|r| r.get("body")) else {
        return Ok(BodyPayload::None);
    };
    let mode = body.get("mode").and_then(|v| v.as_str()).unwrap_or("none");
    match mode {
        "json" | "text" | "xml" | "sparql" => {
            let raw = body.get(mode).and_then(|v| v.as_str()).unwrap_or("");
            let text = interpolate(raw, vars);
            if !has_header(headers, "content-type") {
                let ct = match mode {
                    "json" => "application/json",
                    "xml" => "application/xml",
                    "sparql" => "application/sparql-query",
                    _ => "text/plain",
                };
                headers.push(("content-type".into(), ct.into()));
            }
            Ok(BodyPayload::Bytes(text.into_bytes()))
        }
        "formUrlEncoded" => {
            let mut form: Vec<(String, String)> = Vec::new();
            if let Some(arr) = body.get("formUrlEncoded").and_then(|v| v.as_array()) {
                for entry in arr {
                    if entry.get("enabled").and_then(|v| v.as_bool()) == Some(false) {
                        continue;
                    }
                    let name = entry.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    if name.is_empty() {
                        continue;
                    }
                    form.push((
                        name.to_string(),
                        interpolate(entry.get("value").and_then(|v| v.as_str()).unwrap_or(""), vars),
                    ));
                }
            }
            if !has_header(headers, "content-type") {
                headers.push(("content-type".into(), "application/x-www-form-urlencoded".into()));
            }
            Ok(BodyPayload::Form(form))
        }
        "multipartForm" => {
            let mut parts = Vec::new();
            if let Some(arr) = body.get("multipartForm").and_then(|v| v.as_array()) {
                for entry in arr {
                    if entry.get("enabled").and_then(|v| v.as_bool()) == Some(false) {
                        continue;
                    }
                    let name = entry.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    if name.is_empty() {
                        continue;
                    }
                    let kind = entry.get("type").and_then(|v| v.as_str()).unwrap_or("text");
                    let content_type = entry
                        .get("contentType")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if kind == "file" {
                        let paths: Vec<String> = match entry.get("value") {
                            Some(serde_json::Value::Array(arr)) => arr
                                .iter()
                                .filter_map(|v| v.as_str())
                                .map(|s| interpolate(s, vars))
                                .collect(),
                            Some(serde_json::Value::String(s)) => vec![interpolate(s, vars)],
                            _ => vec![],
                        };
                        for raw in paths {
                            if raw.is_empty() {
                                continue;
                            }
                            let path = resolve_path(base, &raw);
                            match std::fs::read(&path) {
                                Ok(bytes) => {
                                    let filename = path
                                        .file_name()
                                        .and_then(|x| x.to_str())
                                        .unwrap_or("file")
                                        .to_string();
                                    parts.push(PartSpec {
                                        name: name.to_string(),
                                        text: None,
                                        file: Some((bytes, filename, content_type.clone())),
                                    });
                                }
                                Err(e) => {
                                    return Err(anyhow::anyhow!("读取上传文件失败 {}：{e}", path.display()))
                                }
                            }
                        }
                    } else {
                        let value = entry.get("value").and_then(|v| v.as_str()).unwrap_or("");
                        parts.push(PartSpec {
                            name: name.to_string(),
                            text: Some(interpolate(value, vars)),
                            file: None,
                        });
                    }
                }
            }
            Ok(BodyPayload::Multipart(parts))
        }
        "graphql" => {
            // GraphQL 请求体：{ query, variables }，variables 在前端是一个 JSON 字符串
            let gql = body.get("graphql");
            let query = gql
                .and_then(|g| g.get("query"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let variables = gql.and_then(|g| g.get("variables"));
            let payload = json!({
                "query": interpolate(query, vars),
                "variables": graphql_variables(variables, vars)?,
            });
            if !has_header(headers, "content-type") {
                headers.push(("content-type".into(), "application/json".into()));
            }
            Ok(BodyPayload::Bytes(payload.to_string().into_bytes()))
        }
        "file" => {
            // 前端用 radio 表达「发送哪个」，所以正常只有一条 selected；
            // 勾了多条时按 multipart 逐个文件发，part 名统一用 `file`（没有字段名可用）
            let entries = body.get("file").and_then(|v| v.as_array());
            let mut selected: Vec<&serde_json::Value> = entries
                .map(|arr| {
                    arr.iter()
                        .filter(|e| e.get("selected").and_then(|v| v.as_bool()) == Some(true))
                        .collect()
                })
                .unwrap_or_default();
            if selected.is_empty() {
                if let Some(first) = entries.and_then(|arr| arr.first()) {
                    selected.push(first);
                }
            }

            let mut loaded: Vec<(Vec<u8>, String, String)> = Vec::new();
            for entry in selected {
                let raw = entry.get("filePath").and_then(|v| v.as_str()).unwrap_or("");
                if raw.is_empty() {
                    continue;
                }
                let path = resolve_path(base, &interpolate(raw, vars));
                let bytes = std::fs::read(&path)
                    .map_err(|e| anyhow::anyhow!("读取请求体文件失败 {}：{e}", path.display()))?;
                let filename = path
                    .file_name()
                    .and_then(|x| x.to_str())
                    .unwrap_or("file")
                    .to_string();
                let declared = entry.get("contentType").and_then(|v| v.as_str()).unwrap_or("");
                let content_type = if declared.is_empty() {
                    guess_content_type(&path).to_string()
                } else {
                    declared.to_string()
                };
                loaded.push((bytes, filename, content_type));
            }
            match loaded.len() {
                0 => Ok(BodyPayload::None),
                1 => {
                    let (bytes, _, content_type) = loaded.remove(0);
                    if !has_header(headers, "content-type") {
                        headers.push(("content-type".into(), content_type));
                    }
                    Ok(BodyPayload::Bytes(bytes))
                }
                _ => {
                    let parts = loaded
                        .into_iter()
                        .map(|(bytes, filename, content_type)| PartSpec {
                            name: "file".into(),
                            text: None,
                            file: Some((bytes, filename, content_type)),
                        })
                        .collect();
                    Ok(BodyPayload::Multipart(parts))
                }
            }
        }
        _ => Ok(BodyPayload::None),
    }
}

/// GraphQL variables：前端存成 JSON 字符串（也可能是对象），插值后要还原成对象再嵌进 body
fn graphql_variables(
    value: Option<&serde_json::Value>,
    vars: &Vars,
) -> anyhow::Result<serde_json::Value> {
    match value {
        None | Some(serde_json::Value::Null) => Ok(serde_json::json!({})),
        Some(serde_json::Value::String(text)) => {
            let text = interpolate(text, vars);
            if text.trim().is_empty() {
                return Ok(serde_json::json!({}));
            }
            serde_json::from_str::<serde_json::Value>(&text)
                .map_err(|e| anyhow::anyhow!("GraphQL variables 不是合法 JSON：{e}"))
        }
        Some(other) => Ok(other.clone()),
    }
}

fn guess_content_type(path: &Path) -> &'static str {    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "json" => "application/json",
        "xml" => "application/xml",
        "html" | "htm" => "text/html",
        "txt" | "md" => "text/plain",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

// ============================================================================
// 认证辅助（OAuth1 / NTLM）
// ============================================================================

fn encode_form_pairs(pairs: &[(String, String)]) -> String {
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        serializer.append_pair(k, v);
    }
    serializer.finish()
}

/// 实际会发出去的 body 文本（签名 / body hash 用）。
fn body_text(body: &BodyPayload) -> Option<String> {
    match body {
        BodyPayload::None => None,
        BodyPayload::Bytes(bytes) => Some(String::from_utf8_lossy(bytes).to_string()),
        BodyPayload::Form(pairs) => Some(encode_form_pairs(pairs)),
        BodyPayload::Multipart(_) => None,
    }
}

fn set_header(headers: &mut Vec<(String, String)>, name: &str, value: &str) {
    if let Some(slot) = headers.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(name)) {
        slot.1 = value.to_string();
    } else {
        headers.push((name.to_string(), value.to_string()));
    }
}

/// OAuth1 placement=body：`oauth_*` 参数并进 form-urlencoded 请求体（同名覆盖）。
fn apply_body_params(
    body: BodyPayload,
    params: &[(String, String)],
    headers: &mut Vec<(String, String)>,
) -> BodyPayload {
    let content_type = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        .map(|(_, v)| v.to_ascii_lowercase())
        .unwrap_or_default();
    let mut pairs: Vec<(String, String)> = match body {
        BodyPayload::Form(pairs) => pairs,
        BodyPayload::Bytes(bytes) if content_type.contains("x-www-form-urlencoded") => {
            url::form_urlencoded::parse(&bytes)
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect()
        }
        _ => Vec::new(),
    };
    for (k, v) in params {
        pairs.retain(|(name, _)| name != k);
        pairs.push((k.clone(), v.clone()));
    }
    set_header(headers, "content-type", "application/x-www-form-urlencoded");
    BodyPayload::Bytes(encode_form_pairs(&pairs).into_bytes())
}

/// 把参数写进 URL（同名覆盖，语义对齐 `URLSearchParams.set`）。
fn set_query_params(url: &str, params: &[(String, String)]) -> anyhow::Result<String> {
    let mut parsed = url::Url::parse(url)?;
    let existing: Vec<(String, String)> = parsed
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let names: Vec<&str> = params.iter().map(|(k, _)| k.as_str()).collect();
    parsed.set_query(None);
    {
        let mut q = parsed.query_pairs_mut();
        for (k, v) in existing {
            if !names.contains(&k.as_str()) {
                q.append_pair(&k, &v);
            }
        }
        for (k, v) in params {
            q.append_pair(k, v);
        }
    }
    Ok(parsed.to_string())
}

fn www_authenticate(response: &reqwest::Response) -> Vec<String> {
    response
        .headers()
        .get_all("www-authenticate")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .map(|s| s.to_string())
        .collect()
}

async fn send_prepared(
    client: &reqwest::Client,
    prepared: &Prepared,
    extra: &[(String, String)],
) -> anyhow::Result<reqwest::Response> {
    let mut builder = client.request(prepared.method.parse()?, &prepared.url);
    for (k, v) in prepared.headers.iter().chain(extra.iter()) {
        if let (Ok(name), Ok(value)) = (
            reqwest::header::HeaderName::from_bytes(k.as_bytes()),
            reqwest::header::HeaderValue::from_str(v),
        ) {
            builder = builder.header(name, value);
        }
    }
    builder = match &prepared.body {
        BodyPayload::None => builder,
        BodyPayload::Bytes(bytes) => builder.body(bytes.clone()),
        BodyPayload::Form(pairs) => {
            let mut serializer = url::form_urlencoded::Serializer::new(String::new());
            for (k, v) in pairs {
                serializer.append_pair(k, v);
            }
            builder.body(serializer.finish())
        }
        BodyPayload::Multipart(parts) => {
            let mut form = reqwest::multipart::Form::new();
            for part in parts {
                if let Some(text) = &part.text {
                    form = form.text(part.name.clone(), text.clone());
                } else if let Some((bytes, filename, content_type)) = &part.file {
                    let mut p = reqwest::multipart::Part::bytes(bytes.clone()).file_name(filename.clone());
                    if !content_type.is_empty() {
                        p = p.mime_str(content_type)?;
                    }
                    form = form.part(part.name.clone(), p);
                }
            }
            builder.multipart(form)
        }
    };
    Ok(builder.send().await?)
}

// ============================================================================
// Digest
// ============================================================================

fn parse_auth_params(header: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let value = header
        .strip_prefix("Digest ")
        .or_else(|| header.strip_prefix("digest "))
        .unwrap_or(header);
    let mut chars = value.chars().peekable();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut fields: Vec<String> = Vec::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                in_quotes = !in_quotes;
                current.push(c);
            }
            ',' if !in_quotes => {
                fields.push(std::mem::take(&mut current));
            }
            _ => current.push(c),
        }
    }
    if !current.trim().is_empty() {
        fields.push(current);
    }
    for field in fields {
        let field = field.trim();
        if let Some((k, v)) = field.split_once('=') {
            out.insert(k.trim().to_string(), v.trim().trim_matches('"').to_string());
        }
    }
    out
}

fn digest_authorization(
    challenge: &str,
    username: &str,
    password: &str,
    method: &str,
    url: &str,
) -> Option<String> {
    let params = parse_auth_params(challenge);
    let realm = params.get("realm")?.clone();
    let nonce = params.get("nonce")?.clone();
    let qop = params.get("qop").cloned().unwrap_or_default();
    let opaque = params.get("opaque").cloned();
    let algorithm = params.get("algorithm").cloned().unwrap_or_else(|| "MD5".into());
    if !algorithm.to_uppercase().starts_with("MD5") {
        return None; // SHA-256 变体暂不支持
    }
    let uri = url::Url::parse(url)
        .map(|u| {
            let mut p = u.path().to_string();
            if let Some(q) = u.query() {
                p.push('?');
                p.push_str(q);
            }
            p
        })
        .unwrap_or_else(|_| "/".into());
    let md5 = |s: &str| {
        use md5::Digest as _;
        hex::encode(md5::Md5::digest(s.as_bytes()))
    };
    let ha1 = md5(&format!("{username}:{realm}:{password}"));
    let ha2 = md5(&format!("{method}:{uri}"));
    let cnonce = hex::encode(uuid::Uuid::new_v4().as_bytes());
    let nc = "00000001";
    let response = if qop.split(',').any(|q| q.trim() == "auth") {
        md5(&format!("{ha1}:{nonce}:{nc}:{cnonce}:auth:{ha2}"))
    } else {
        md5(&format!("{ha1}:{nonce}:{ha2}"))
    };
    let mut header = format!(
        "Digest username=\"{username}\", realm=\"{realm}\", nonce=\"{nonce}\", uri=\"{uri}\", response=\"{response}\", algorithm={algorithm}"
    );
    if qop.split(',').any(|q| q.trim() == "auth") {
        header.push_str(&format!(", qop=auth, nc={nc}, cnonce=\"{cnonce}\""));
    }
    if let Some(opaque) = opaque {
        header.push_str(&format!(", opaque=\"{opaque}\""));
    }
    Some(header)
}

// ============================================================================
// WSSE
// ============================================================================

pub(crate) fn wsse_header(username: &str, password: &str) -> Option<String> {
    use sha1::{Digest as _, Sha1};
    if username.is_empty() && password.is_empty() {
        return None;
    }
    let nonce_bytes = uuid::Uuid::new_v4().as_bytes().to_vec();
    let nonce = base64::engine::general_purpose::STANDARD.encode(&nonce_bytes);
    let (created, _) = utc_now();
    let mut hasher = Sha1::new();
    hasher.update(&nonce_bytes);
    hasher.update(created.as_bytes());
    hasher.update(password.as_bytes());
    let digest = base64::engine::general_purpose::STANDARD.encode(hasher.finalize());
    Some(format!(
        "UsernameToken Username=\"{username}\", PasswordDigest=\"{digest}\", Nonce=\"{nonce}\", Created=\"{created}\""
    ))
}

// ============================================================================
// AWS SigV4
// ============================================================================

fn utc_now() -> (String, String) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    let (hh, mm, ss) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let amz = format!("{y:04}{m:02}{d:02}T{hh:02}{mm:02}{ss:02}Z");
    let date = format!("{y:04}{m:02}{d:02}");
    (amz, date)
}

/// Howard Hinnant 的 civil_from_days
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn hmac_sha256(key: &[u8], data: &str) -> Vec<u8> {
    use hmac::{Hmac, KeyInit, Mac};
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC key");
    mac.update(data.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

#[allow(clippy::too_many_arguments)]
fn aws_v4_authorization(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    extra: &[(String, String)],
    payload_hash: &str,
    access_key: &str,
    secret_key: &str,
    session_token: Option<&str>,
    service: Option<&str>,
    region: Option<&str>,
) -> anyhow::Result<(String, String, String)> {
    let parsed = url::Url::parse(url)?;
    let host = parsed
        .host_str()
        .ok_or_else(|| anyhow::anyhow!("URL 缺少 host"))?
        .to_string();
    let region = region
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| infer_region(&host));
    let service = service
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| infer_service(&host));
    let (amz_date, date) = utc_now();

    // canonical query：按 key 排序，RFC3986 编码
    let mut query: Vec<(String, String)> = parsed
        .query_pairs()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    query.sort();
    let canonical_query = query
        .iter()
        .map(|(k, v)| format!("{}={}", uri_encode(k), uri_encode(v)))
        .collect::<Vec<_>>()
        .join("&");

    let canonical_uri = if parsed.path().is_empty() { "/" } else { parsed.path() };

    // 参与签名的头：host + 用户头 + 额外头（排除 authorization）
    let mut all: Vec<(String, String)> = vec![("host".into(), host.clone())];
    for (k, v) in headers.iter().chain(extra.iter()) {
        let lower = k.to_ascii_lowercase();
        if lower == "authorization" || lower == "host" {
            continue;
        }
        if lower == "content-length" {
            continue;
        }
        all.push((lower, v.trim().to_string()));
    }
    all.sort_by(|a, b| a.0.cmp(&b.0));
    let canonical_headers = all
        .iter()
        .map(|(k, v)| format!("{k}:{v}\n"))
        .collect::<String>();
    let signed_headers = all
        .iter()
        .map(|(k, _)| k.clone())
        .collect::<Vec<_>>()
        .join(";");

    let canonical_request = format!(
        "{method}\n{canonical_uri}\n{canonical_query}\n{canonical_headers}\n{signed_headers}\n{payload_hash}"
    );
    let scope = format!("{date}/{region}/{service}/aws4_request");
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        hex::encode(Sha256::digest(canonical_request.as_bytes()))
    );
    let k_date = hmac_sha256(format!("AWS4{secret_key}").as_bytes(), &date);
    let k_region = hmac_sha256(&k_date, &region);
    let k_service = hmac_sha256(&k_region, &service);
    let k_signing = hmac_sha256(&k_service, "aws4_request");
    let signature = hex::encode(hmac_sha256(&k_signing, &string_to_sign));

    let mut credential = access_key.to_string();
    let _ = session_token;
    credential.push_str(&format!("/{scope}"));
    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={credential}, SignedHeaders={signed_headers}, Signature={signature}"
    );
    Ok((authorization, amz_date, signed_headers))
}

fn infer_region(host: &str) -> String {
    // s3.us-east-1.amazonaws.com / execute-api.eu-west-1.amazonaws.com
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() >= 4 {
        let candidate = parts[1];
        if candidate.contains('-') && candidate.chars().next().map(|c| c.is_ascii_alphabetic()) == Some(true) {
            return candidate.to_string();
        }
    }
    "us-east-1".into()
}

fn infer_service(host: &str) -> String {
    if host.starts_with("s3") || host.contains(".s3.") {
        "s3".into()
    } else if host.starts_with("execute-api") {
        "execute-api".into()
    } else if host.starts_with("dynamodb") {
        "dynamodb".into()
    } else {
        "s3".into()
    }
}

/// AWS SigV4 要求的 RFC3986 编码（空格 %20，保留 -_.~）
fn uri_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

// ============================================================================
// OAuth2
// ============================================================================

pub(crate) async fn fetch_oauth2_token(
    client: &reqwest::Client,
    cfg: &serde_json::Value,
    vars: &Vars,
) -> anyhow::Result<String> {
    let grant = crate::oauth2::grant(cfg);
    // 授权码 / implicit 的 token 是交互式拿的：命令层已经把它塞进 accessToken
    if matches!(grant.as_str(), "authorization_code" | "implicit") {
        let preset = cfg
            .get("accessToken")
            .and_then(|v| v.as_str())
            .map(|v| interpolate(v, vars))
            .unwrap_or_default();
        if !preset.is_empty() {
            return Ok(preset);
        }
        if grant == "implicit" {
            anyhow::bail!("implicit 流程暂无 token，请先在 OAuth2 面板点「获取 Token」");
        }
        let code = cfg.get("code").and_then(|v| v.as_str()).unwrap_or("");
        if code.is_empty() {
            anyhow::bail!("authorization_code 流程暂无 token，请先在 OAuth2 面板点「获取 Token」");
        }
    }
    let json = oauth2_token_json(client, cfg, vars).await?;
    crate::oauth2::pick_token(cfg, &json)
        .ok_or_else(|| anyhow::anyhow!("token 响应缺少 access_token"))
}

/// 换取 token 并返回完整响应（供 UI 的「获取 Token」按钮复用）
pub async fn oauth2_token_json(
    client: &reqwest::Client,
    cfg: &serde_json::Value,
    vars: &Vars,
) -> anyhow::Result<serde_json::Value> {
    let grant = crate::oauth2::grant(cfg);
    if grant == "implicit" {
        let token = cfg
            .get("accessToken")
            .and_then(|v| v.as_str())
            .map(|v| interpolate(v, vars))
            .unwrap_or_default();
        if token.is_empty() {
            anyhow::bail!("implicit 流程没有 token 端点，请先完成授权");
        }
        return Ok(serde_json::json!({
            "access_token": token,
            "token_type": cfg.get("tokenHeaderPrefix").and_then(|v| v.as_str()).unwrap_or("Bearer"),
        }));
    }
    let code = cfg
        .get("code")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let verifier = cfg
        .get("codeVerifier")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let form = crate::oauth2::build_form(cfg, vars, &grant, code.as_deref(), verifier.as_deref())
        .map_err(|e| anyhow::anyhow!(e))?;
    let tab = if grant == "refresh_token" { "refresh" } else { "token" };
    let result = crate::oauth2::post_token(client, cfg, vars, &grant, tab, form)
        .await
        .map_err(|e| anyhow::anyhow!(e))?;
    Ok(result.json)
}

/// 供 UI 直接使用的入口：自建 client，不插值
pub async fn fetch_oauth2_token_response(cfg: &serde_json::Value) -> anyhow::Result<serde_json::Value> {
    let client = reqwest::Client::builder().build()?;
    oauth2_token_json(&client, cfg, &Vars::new()).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn client_cert_domain_matching() {
        assert!(domain_matches("api.example.com", "api.example.com"));
        assert!(domain_matches("API.Example.COM", "api.example.com"));
        assert!(domain_matches("*.example.com", "api.example.com"));
        assert!(domain_matches("*.example.com", "example.com"));
        assert!(domain_matches(".example.com", "deep.api.example.com"));
        assert!(!domain_matches("api.example.com", "other.example.com"));
        // 后缀不能跨域拼接
        assert!(!domain_matches(".example.com", "notexample.com"));
        assert!(!domain_matches("", "api.example.com"));
    }

    #[test]
    fn collect_vars_merges_global_environment_with_correct_priority() {
        let input = SendRequestInput {
            item: json!({
                "request": { "vars": { "req": [
                    { "name": "token", "value": "request", "enabled": true }
                ]}}
            }),
            collection: json!({
                "globalEnvironmentVariables": {
                    "baseUrl": "https://example.com",
                    "token": "global"
                },
                "root": { "request": { "vars": { "req": [
                    { "name": "token", "value": "collection", "enabled": true }
                ]}}}
            }),
            environment: Some(json!({ "variables": [
                { "name": "token", "value": "env", "enabled": true }
            ]})),
            variables: Some(json!({ "token": "runtime" })),
            options: None,
        };
        let vars = collect_vars(&input);
        // 全局环境只有它能提供的变量必须出现（{{baseUrl}} 曾是相对 URL → builder error）
        assert_eq!(vars.get("baseUrl").map(String::as_str), Some("https://example.com"));
        // 同名时层级覆盖：global < collection < environment < request < runtime
        assert_eq!(vars.get("token").map(String::as_str), Some("runtime"));

        // 没选集合环境时，全局仍然生效，且集合变量能覆盖全局
        let no_env = SendRequestInput { environment: None, variables: None, ..input };
        let vars = collect_vars(&no_env);
        assert_eq!(vars.get("baseUrl").map(String::as_str), Some("https://example.com"));
        assert_eq!(vars.get("token").map(String::as_str), Some("request"));
    }

    #[test]
    fn inherit_auth_resolves_nearest_folder_then_falls_back_to_collection() {
        // 集合根是 bearer；f1 自己声明 basic；f2 也是 inherit（应继续往上）；
        // f3 声明 none（等于没声明，也必须继续往上）。r1/r2/r3 都是 inherit。
        let collection = json!({
            "root": { "request": { "auth": {
                "mode": "bearer", "bearer": { "token": "{{root_token}}" }
            } } },
            "items": [
                { "uid": "f1", "type": "folder",
                  "root": { "request": { "auth": {
                      "mode": "basic", "basic": { "username": "u", "password": "p" }
                  } } },
                  "items": [
                      { "uid": "r1", "type": "http-request", "request": { "auth": { "mode": "inherit" } } }
                  ] },
                { "uid": "f2", "type": "folder",
                  "root": { "request": { "auth": { "mode": "inherit" } } },
                  "items": [
                      { "uid": "r2", "type": "http-request", "request": { "auth": { "mode": "inherit" } } }
                  ] },
                { "uid": "f3", "type": "folder",
                  "root": { "request": { "auth": { "mode": "none" } } },
                  "items": [
                      { "uid": "r3", "type": "http-request", "request": { "auth": { "mode": "inherit" } } }
                  ] }
            ]
        });
        let inherit_item = |uid: &str| {
            json!({ "uid": uid, "request": { "auth": { "mode": "inherit" } } })
        };
        // 最近的文件夹有具体认证 → 用它
        assert!(matches!(
            inherited_auth(&inherit_item("r1"), &collection),
            Some(Auth::Typed(AuthTyped::Basic { .. }))
        ));
        // 中间的文件夹都是 inherit → 回落到集合根
        assert!(matches!(
            inherited_auth(&inherit_item("r2"), &collection),
            Some(Auth::Typed(AuthTyped::Bearer { .. }))
        ));
        // mode: none 不算“具体认证”，同样回落
        assert!(matches!(
            inherited_auth(&inherit_item("r3"), &collection),
            Some(Auth::Typed(AuthTyped::Bearer { .. }))
        ));
    }

    #[test]
    fn inherit_auth_returns_none_when_collection_root_has_no_auth() {
        // uid 不在树里（草稿/未保存）也要能回落到集合根，而不是报错或直接放弃
        let collection = json!({
            "root": { "request": { "auth": { "mode": "none" } } },
            "items": []
        });
        let item = json!({ "uid": "missing", "request": { "auth": { "mode": "inherit" } } });
        assert!(inherited_auth(&item, &collection).is_none());
    }

    #[test]
    fn inherit_auth_keeps_concrete_auth_untouched() {
        let collection = json!({ "root": { "request": { "auth": {
            "mode": "bearer", "bearer": { "token": "root" }
        } } } });
        let mut req = parse_item_request(&json!({
            "request": { "method": "GET", "url": "https://example.com", "auth": {
                "mode": "apikey", "apikey": { "key": "X-Key", "value": "v", "placement": "header" }
            } }
        }))
        .unwrap();
        resolve_inherited_auth(&mut req, &json!({ "uid": "r" }), &collection);
        assert!(matches!(
            req.http.unwrap().auth,
            Some(Auth::Typed(AuthTyped::ApiKey { .. }))
        ));
    }

    #[test]
    fn draft_edits_override_saved_request() {
        // 前端编辑只落 draft：认证、body、header 都必须以 draft 为准，
        // 否则「界面上选了 Bearer / 改了 body」发出去还是旧值。
        let item = json!({
            "uid": "r1",
            "type": "http-request",
            "request": {
                "method": "GET",
                "url": "https://example.com",
                "headers": [{ "name": "x-old", "value": "1" }],
                "body": { "mode": "none" },
                "auth": { "mode": "none" }
            },
            "draft": {
                "request": {
                    "method": "GET",
                    "url": "https://example.com",
                    "headers": [{ "name": "x-new", "value": "2" }],
                    "body": { "mode": "json", "json": "{\"a\":1}" },
                    "auth": { "mode": "bearer", "bearer": { "token": "draft-token" } }
                }
            }
        });
        let merged = merge_draft(&item);
        let req = parse_item_request(&merged).unwrap();
        match req.http.unwrap().auth {
            Some(Auth::Typed(AuthTyped::Bearer { token })) => {
                assert_eq!(token.as_deref(), Some("draft-token"));
            }
            other => panic!("draft 的认证没生效：{other:?}"),
        }
        assert_eq!(merged["request"]["body"]["mode"], "json");
        assert_eq!(merged["request"]["headers"][0]["name"], "x-new");
    }

    #[test]
    fn folder_and_collection_drafts_are_visible_to_inherit() {
        // 文件夹 draft 是 root 形状、集合 draft 挂在 draft.root 下；
        // 两者未保存时也必须能被 inherit 解析读到。
        let collection = json!({
            "root": { "request": { "auth": { "mode": "none" } } },
            "draft": { "root": { "request": { "auth": {
                "mode": "bearer", "bearer": { "token": "root-draft" }
            } } } },
            "items": [{
                "uid": "f1", "type": "folder",
                "root": { "request": { "auth": { "mode": "none" } } },
                "draft": { "request": { "auth": {
                    "mode": "basic", "basic": { "username": "u", "password": "p" }
                } } },
                "items": [{ "uid": "r1", "type": "http-request" }]
            }]
        });
        let merged_collection = merge_draft(&collection);
        let item = merge_draft(&json!({
            "uid": "r1", "type": "http-request",
            "request": { "auth": { "mode": "none" } },
            "draft": { "request": { "auth": { "mode": "inherit" } } }
        }));
        assert!(matches!(
            inherited_auth(&item, &merged_collection),
            Some(Auth::Typed(AuthTyped::Basic { .. }))
        ));

        // 文件夹未声明认证时回落到集合根的 draft
        let merged_collection = merge_draft(&json!({
            "root": { "request": { "auth": { "mode": "none" } } },
            "draft": { "root": { "request": { "auth": {
                "mode": "bearer", "bearer": { "token": "root-draft" }
            } } } },
            "items": [{ "uid": "f1", "type": "folder", "root": {}, "items": [
                { "uid": "r1", "type": "http-request" }
            ] }]
        }));
        assert!(matches!(
            inherited_auth(&item, &merged_collection),
            Some(Auth::Typed(AuthTyped::Bearer { .. }))
        ));
    }

    #[test]
    fn parses_digest_challenge_with_quoted_comma() {
        let header = r#"Digest realm="test", qop="auth,auth-int", nonce="abc", opaque="xyz", algorithm=MD5"#;
        let params = parse_auth_params(header);
        assert_eq!(params.get("realm").map(String::as_str), Some("test"));
        assert_eq!(params.get("qop").map(String::as_str), Some("auth,auth-int"));
        let auth = digest_authorization(header, "u", "p", "GET", "http://example.com/a?b=1").unwrap();
        assert!(auth.contains("qop=auth"));
        assert!(auth.contains("uri=\"/a?b=1\""));
        assert!(auth.contains("opaque=\"xyz\""));
    }

    #[test]
    fn uri_encode_matches_rfc3986() {
        assert_eq!(uri_encode("a b/c"), "a%20b%2Fc");
        assert_eq!(uri_encode("a-_.~"), "a-_.~");
    }

    #[test]
    fn utc_formats_are_consistent() {
        let (amz, date) = utc_now();
        assert_eq!(amz.len(), 16);
        assert!(amz.ends_with('Z'));
        assert_eq!(&amz[..8], date);
    }

    #[test]
    fn aws_signature_is_deterministic_shape() {
        let (auth, amz, signed) = aws_v4_authorization(
            "GET",
            "https://examplebucket.s3.amazonaws.com/test.txt",
            &[],
            &[],
            &hex::encode(Sha256::digest(b"")),
            "AKIDEXAMPLE",
            "SECRET",
            None,
            Some("s3"),
            Some("us-east-1"),
        )
        .unwrap();
        assert!(auth.starts_with("AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/"));
        assert!(signed.contains("host"));
        assert!(amz.ends_with('Z'));
    }
}
