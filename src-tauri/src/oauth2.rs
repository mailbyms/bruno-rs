//! OAuth2 交互式授权：本地回环回调 + 授权窗口 + 取消。
//!
//! 授权码流程优先用 127.0.0.1 临时 HTTP 监听收 `code`（服务商要求登记的 loopback 回调也能用），
//! 用户自己填了 callbackUrl 或者是 implicit 流程（token 在 fragment 里，服务端收不到）时，
//! 用 webview 窗口拦截回调地址，顺带轮询窗口 URL 处理 SPA 式跳转。

use bruno_core::interpolate::Vars;
use bruno_core::oauth2 as core_oauth2;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Manager};
use tokio::sync::mpsc;

const TIMEOUT: Duration = Duration::from_secs(300);

/// 全局的授权进行状态（`manage` 到 app 上，克隆成本很低）。
#[derive(Clone, Default)]
pub struct FlowState {
    active: Arc<AtomicBool>,
    cancel: Arc<Mutex<Option<Arc<AtomicBool>>>>,
}

impl FlowState {
    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }

    /// 请求取消；没有进行中的授权时返回 false。
    pub fn request_cancel(&self) -> bool {
        let guard = self.cancel.lock().unwrap();
        match guard.as_ref() {
            Some(flag) => {
                flag.store(true, Ordering::SeqCst);
                true
            }
            None => false,
        }
    }
}

pub struct AuthResult {
    pub code: Option<String>,
    pub verifier: Option<String>,
    pub redirect_uri: String,
    /// implicit 流程直接拿到的 token 字段
    pub implicit: Option<Value>,
    pub authorize_url: String,
}

struct Loopback {
    port: u16,
    stop: Arc<AtomicBool>,
}

impl Drop for Loopback {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// 起一个只听 127.0.0.1 的临时 HTTP 服务收授权码回调。
fn start_loopback(tx: mpsc::UnboundedSender<String>) -> Result<Loopback, String> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("无法监听本地回调端口：{e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("无法读取本地回调端口：{e}"))?
        .port();
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("本地回调监听设置失败：{e}"))?;
    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = stop.clone();
    std::thread::spawn(move || {
        while !stop_flag.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    stream
                        .set_read_timeout(Some(Duration::from_secs(3)))
                        .ok();
                    let mut buf = [0u8; 8192];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let request = String::from_utf8_lossy(&buf[..n]).to_string();
                    let target = request
                        .lines()
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or("/")
                        .to_string();
                    let body = "<!doctype html><meta charset=\"utf-8\"><title>OAuth2</title>\
                        <body style=\"font-family:system-ui,sans-serif;padding:48px;text-align:center\">\
                        <h2>授权已完成</h2><p>可以关闭这个窗口，回到 Bruno 继续。</p>\
                        <script>setTimeout(function(){window.close()},1200)</script>"
                        .to_string();
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(response.as_bytes());
                    let _ = stream.flush();
                    // favicon 之类的旁路请求不算回调
                    if target.contains("code=") || target.contains("error=") {
                        let _ = tx.send(format!("http://127.0.0.1:{port}{target}"));
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(80));
                }
                Err(_) => return,
            }
        }
    });
    Ok(Loopback { port, stop })
}

fn callback_matches(url: &str, base: &str) -> bool {
    if base.is_empty() {
        return false;
    }
    if !url.starts_with(base) {
        return false;
    }
    // 中间页（/auth/login 之类）不算回调，必须有 OAuth2 响应标记
    url.contains("code=")
        || url.contains("error=")
        || url.contains("access_token=")
        || url.contains("token_type=")
}

fn parse_callback(
    raw: &str,
    expected_state: &str,
    implicit: bool,
) -> Result<(Option<String>, Option<Value>), String> {
    let url = url::Url::parse(raw).map_err(|e| format!("回调地址非法：{e}"))?;
    let param = |name: &str| url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned());

    if let Some(error) = param("error") {
        let desc = param("error_description").unwrap_or_default();
        let uri = param("error_uri").unwrap_or_default();
        return Err(if desc.is_empty() {
            format!("授权失败：{error}")
        } else {
            format!("授权失败：{error}（{desc}{uri}）")
        });
    }

    let fragment: std::collections::HashMap<String, String> = url
        .fragment()
        .map(|f| {
            f.split('&')
                .filter_map(|pair| pair.split_once('='))
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        })
        .unwrap_or_default();

    let returned_state = param("state").or_else(|| fragment.get("state").cloned()).unwrap_or_default();
    if !expected_state.is_empty() && returned_state != expected_state {
        return Err("OAuth2 state 不匹配：回调可能被伪造，已中止".into());
    }

    if implicit {
        let Some(token) = fragment.get("access_token") else {
            return Err("回调里没有 access_token".into());
        };
        let mut credentials = json!({
            "access_token": token,
            "token_type": fragment.get("token_type").cloned().unwrap_or_else(|| "Bearer".into()),
        });
        if let Some(expires) = fragment.get("expires_in").and_then(|v| v.parse::<i64>().ok()) {
            credentials["expires_in"] = json!(expires);
        }
        if let Some(scope) = fragment.get("scope") {
            credentials["scope"] = json!(scope);
        }
        if !returned_state.is_empty() {
            credentials["state"] = json!(returned_state);
        }
        return Ok((None, Some(credentials)));
    }

    match param("code") {
        Some(code) if !code.is_empty() => Ok((Some(code), None)),
        _ => Err("回调里没有授权码".into()),
    }
}

fn create_window(
    app: &AppHandle,
    label: &str,
    url: url::Url,
    base: String,
    nav_tx: mpsc::UnboundedSender<String>,
) -> Result<(), String> {
    let (done_tx, done_rx) = std::sync::mpsc::channel::<Result<(), String>>();
    let app_handle = app.clone();
    let label = label.to_string();
    app.run_on_main_thread(move || {
        let builder = tauri::WebviewWindowBuilder::new(
            &app_handle,
            &label,
            tauri::WebviewUrl::External(url),
        )
        .title("OAuth2 Authorization")
        .inner_size(600.0, 800.0)
        .center()
        .focused(true)
        .on_navigation(move |target| {
            let raw = target.as_str();
            if callback_matches(raw, &base) {
                let _ = nav_tx.send(raw.to_string());
                return false;
            }
            true
        });
        let result = builder
            .build()
            .map(|_| ())
            .map_err(|e| format!("创建授权窗口失败：{e}"));
        let _ = done_tx.send(result);
    })
    .map_err(|e| format!("无法调度授权窗口：{e}"))?;
    match done_rx.recv_timeout(Duration::from_secs(10)) {
        Ok(result) => result,
        Err(_) => Err("创建授权窗口超时".into()),
    }
}

static WINDOW_SEQ: AtomicUsize = AtomicUsize::new(0);

/// 跑完一次交互式授权。
pub async fn authorize(
    app: &AppHandle,
    flow: &FlowState,
    cfg: &Value,
    vars: &Vars,
    use_system_browser: bool,
) -> Result<AuthResult, String> {
    if flow.is_active() {
        return Err("已有授权请求正在进行".into());
    }
    let grant = core_oauth2::grant(cfg);
    let implicit = grant == "implicit";

    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let _keep = tx.clone();

    let user_callback = core_oauth2::redirect_uri(cfg);
    let user_callback = bruno_core::interpolate::interpolate(&user_callback, vars);
    let loopback = if user_callback.trim().is_empty() {
        Some(start_loopback(tx.clone())?)
    } else {
        None
    };
    let redirect_uri = match &loopback {
        Some(lb) => format!("http://127.0.0.1:{}/callback", lb.port),
        None => user_callback.trim().to_string(),
    };

    let state = core_oauth2::effective_state(cfg, vars);
    let (verifier, challenge) = if !implicit && cfg.get("pkce").and_then(|v| v.as_bool()) == Some(true)
    {
        let verifier = core_oauth2::code_verifier();
        let challenge = core_oauth2::code_challenge(&verifier);
        (Some(verifier), Some(challenge))
    } else {
        (None, None)
    };

    let mut run_cfg = cfg.clone();
    if let Some(obj) = run_cfg.as_object_mut() {
        obj.insert("callbackUrl".into(), json!(redirect_uri));
    }
    let authorize_url = core_oauth2::authorize_url(
        &run_cfg,
        vars,
        &state,
        challenge.as_deref(),
        if implicit { "token" } else { "code" },
    )?;
    let parsed = url::Url::parse(&authorize_url)
        .map_err(|e| format!("授权地址非法：{e}"))?;

    let label = format!(
        "oauth2-auth-{}",
        WINDOW_SEQ.fetch_add(1, Ordering::SeqCst) + 1
    );
    let cancel_flag = Arc::new(AtomicBool::new(false));
    {
        let mut slot = flow.cancel.lock().unwrap();
        *slot = Some(cancel_flag.clone());
    }
    flow.active.store(true, Ordering::SeqCst);

    // implicit 的 token 在 fragment 里，只有窗口能读到；授权码只要本地回环在就交给系统浏览器
    let in_window = !(use_system_browser && loopback.is_some() && !implicit);
    let created = if in_window {
        create_window(app, &label, parsed, redirect_uri.clone(), tx.clone())
    } else {
        use tauri_plugin_opener::OpenerExt;
        app.opener()
            .open_url(authorize_url.clone(), None::<&str>)
            .map_err(|e| format!("打开系统浏览器失败：{e}"))
    };
    let outcome = async {
        created?;
        let mut ticker = tokio::time::interval(Duration::from_millis(250));
        let deadline = tokio::time::Instant::now() + TIMEOUT;
        loop {
            tokio::select! {
                biased;
                _ = tokio::time::sleep_until(deadline) => {
                    return Err("授权超时（5 分钟），已关闭授权窗口".to_string());
                }
                maybe = rx.recv() => {
                    if let Some(url) = maybe {
                        return Ok(url);
                    }
                }
                _ = ticker.tick() => {
                    if cancel_flag.load(Ordering::SeqCst) {
                        return Err("授权已被取消".to_string());
                    }
                    if !in_window {
                        continue;
                    }
                    match app.get_webview_window(&label) {
                        // 用户手动关掉窗口
                        None => return Err("授权窗口已关闭".to_string()),
                        Some(window) => {
                            if let Ok(current) = window.url() {
                                let raw = current.as_str().to_string();
                                if callback_matches(&raw, &redirect_uri) {
                                    return Ok(raw);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    .await;

    flow.active.store(false, Ordering::SeqCst);
    {
        let mut slot = flow.cancel.lock().unwrap();
        *slot = None;
    }
    if let Some(window) = app.get_webview_window(&label) {
        let _ = window.close();
    }
    drop(loopback);

    let raw = outcome?;
    let (code, implicit_credentials) = parse_callback(&raw, &state, implicit)?;
    Ok(AuthResult {
        code,
        verifier,
        redirect_uri,
        implicit: implicit_credentials,
        authorize_url,
    })
}
