//! 脚本宿主：gRPC 与 WebSocket 共用「跑钩子 → 推结果」这套逻辑。
//!
//! 两边的差别只有事件名（`grpc:script-error` / `main:ws:script-error`）和
//! 传给脚本的上下文，所以这里只放公共部分，各协议自己的钩子包装留在各自模块里。
//!
//! 钩子脚本按 `script type`（`before-message-send` 这类）索引：前端面板里写的是
//! `request.script.beforeMessageSend`，命令层把它翻成 script type 再塞进 `codes`。

use crate::ws::Emit;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// 一个钩子的产出。
///
/// `body` 是 `req.setBody` 改写过的新报文（没有改动就是 None）；
/// `request` 是脚本改过的 request（UI 形状），用来支持 `req.setUrl` / `req.setHeader`。
#[derive(Debug, Default)]
pub struct HookResult {
    pub body: Option<String>,
    pub request: Option<Value>,
}

/// 脚本宿主：共享变量 + 公共上下文 + 事件出口。
///
/// 变量用 `Arc<Mutex<..>>` 而不是 `&mut`：同一次调用里多个钩子会用到，但只有
/// `bru.setVar` 需要写，锁的粒度很小。
pub struct ScriptHost {
    /// script type → 脚本源码
    pub codes: HashMap<String, String>,
    pub vars: Arc<Mutex<HashMap<String, String>>>,
    /// 每个钩子都带的公共上下文（request / 变量分层 / requestInfo）
    pub base: Value,
    pub emit: Emit,
    pub rid: String,
    pub cuid: String,
    /// 脚本报错事件名，如 `grpc:script-error`
    pub error_event: &'static str,
    /// 断言结果事件名，如 `grpc:test-results`
    pub results_event: &'static str,
}

impl ScriptHost {
    pub fn emit_event(&self, name: &'static str, data: Value) {
        (self.emit)(name, json!([self.rid, self.cuid, data]));
    }

    pub fn script_error(&self, script_type: &str, message: String) {
        self.emit_event(
            self.error_event,
            json!({ "scriptType": script_type, "errorMessage": message, "errorContext": Value::Null }),
        );
    }

    /// 跑一个钩子。`extra` 合并进脚本入参，`message_index` 存在时一并上报。
    pub fn run_hook(
        &self,
        script_type: &str,
        extra: Value,
        message_index: Option<usize>,
    ) -> HookResult {
        let code = self.codes.get(script_type).map(String::as_str).unwrap_or("");
        if code.trim().is_empty() {
            return HookResult::default();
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
                return HookResult::default();
            }
        };
        for log in &outcome.console_logs {
            (self.emit)(
                "main:console-log",
                json!({ "type": log.level, "args": log.args }),
            );
        }
        if !outcome.errors.is_empty() {
            self.script_error(script_type, outcome.errors.join("\n"));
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
            self.emit_event(self.results_event, payload);
        }
        HookResult {
            body: outcome.body_override,
            request: outcome.request,
        }
    }

    /// 从脚本改过的 request 里取 `{name,value}` 列表 → Vec<(String,String)>
    pub fn header_list(request: &Value) -> Option<Vec<(String, String)>> {
        let list = request.get("headers")?.as_array()?;
        let mut out = Vec::new();
        for entry in list {
            if entry.get("enabled").and_then(Value::as_bool) == Some(false) {
                continue;
            }
            let Some(name) = entry.get("name").and_then(Value::as_str) else {
                continue;
            };
            if name.is_empty() {
                continue;
            }
            let value = entry.get("value").and_then(Value::as_str).unwrap_or("");
            out.push((name.to_string(), value.to_string()));
        }
        Some(out)
    }
}
