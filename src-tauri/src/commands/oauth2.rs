//! OAuth2 相关 IPC：获取 / 刷新 token、清缓存、交互式授权进度与取消。
//!
//! 交互式流程（授权码 / implicit）由 `crate::oauth2` 打开授权窗口完成，
//! 其余 grant_type 直接打 token 端点。凭据同时写进 `<data>/oauth2-credentials.json`，
//! 前端 Redux 里那套 `collection.oauth2Credentials` 仍然按原形状返回。

use crate::oauth2::FlowState;
use crate::oauth2_store::{self, CredentialEntry};
use crate::state::AppState;
use bruno_core::interpolate::{interpolate, Vars};
use bruno_core::oauth2 as core_oauth2;
use serde_json::{json, Map, Value};
use std::time::Duration;
use tauri::{Manager, State};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    /// UI 的「获取 Token」：强制拿新的
    Fetch,
    /// UI 的「刷新 Token」
    Refresh,
    /// 发送请求前的自动补齐：有可用缓存就不重新授权
    Auto,
}

fn config_value(request: &Value) -> Value {
    let Some(auth) = request.get("auth") else {
        return Value::Object(Map::new());
    };
    if let Some(cfg) = auth.get("oauth2") {
        if cfg.is_object() {
            return cfg.clone();
        }
    }
    let mut flat = auth.clone();
    if let Some(obj) = flat.as_object_mut() {
        obj.remove("mode");
    }
    flat
}

fn string_at(cfg: &Value, key: &str) -> String {
    cfg.get(key)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

fn credentials_id(cfg: &Value) -> String {
    let id = string_at(cfg, "credentialsId");
    if id.is_empty() {
        "credentials".into()
    } else {
        id
    }
}

/// 前端只把各层变量塞在 payload 里，这里拼出 OAuth2 需要的几层（够用于 {{}} 插值）。
fn payload_vars(payload: &Value) -> Vars {
    let mut vars = Vars::new();
    let mut put = |value: Option<&Value>| {
        let Some(Value::Object(map)) = value else { return };
        for (k, v) in map {
            match v {
                Value::String(s) => {
                    vars.insert(k.clone(), s.clone());
                }
                Value::Number(n) => {
                    vars.insert(k.clone(), n.to_string());
                }
                Value::Bool(b) => {
                    vars.insert(k.clone(), b.to_string());
                }
                _ => {}
            }
        }
    };
    put(payload
        .get("collection")
        .and_then(|c| c.get("globalEnvironmentVariables")));
    put(payload.get("collection").and_then(|c| c.get("variables")));
    put(payload.get("request").and_then(|r| r.get("variables")));
    put(payload.get("variables"));
    vars
}

fn token_url(cfg: &Value) -> String {
    if core_oauth2::grant(cfg) == "implicit" {
        return string_at(cfg, "authorizationUrl");
    }
    string_at(cfg, "accessTokenUrl")
}

fn debug_entry(request: Value, response: Value) -> Value {
    json!({ "data": [ { "request": request, "response": response, "fromCache": false, "completed": true, "requests": [] } ] })
}

fn build_response(
    collection_uid: &str,
    credentials_id: &str,
    url: String,
    credentials: Value,
    debug: Value,
) -> Value {
    json!({
        "credentials": credentials,
        "url": url,
        "collectionUid": collection_uid,
        "credentialsId": credentials_id,
        "debugInfo": debug,
    })
}

fn persist(state: &AppState, entry: CredentialEntry) {
    {
        let mut store = state.oauth2_store.lock().unwrap();
        store.upsert(entry);
    }
    state.save_oauth2();
}

fn cached_credentials(
    state: &AppState,
    collection_uid: &str,
    credentials_id: &str,
) -> Option<CredentialEntry> {
    state
        .oauth2_store
        .lock()
        .unwrap()
        .find(collection_uid, credentials_id)
        .cloned()
}

fn token_source(cfg: &Value) -> Option<String> {
    cfg.get("tokenSource")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

fn auto_fetch(cfg: &Value) -> bool {
    cfg.get("autoFetchToken").and_then(|v| v.as_bool()) != Some(false)
}

fn auto_refresh(cfg: &Value) -> bool {
    cfg.get("autoRefreshToken").and_then(|v| v.as_bool()) != Some(false)
}

fn refresh_token_of(credentials: &Value) -> Option<String> {
    credentials
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
}

pub async fn run(
    app: tauri::AppHandle,
    state: &AppState,
    payload: Value,
    mode: Mode,
) -> Result<Value, String> {
    let request = payload.get("request").cloned().unwrap_or_default();
    let collection = payload.get("collection").cloned().unwrap_or_default();
    let collection_uid = collection
        .get("uid")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let vars = payload_vars(&payload);
    let mut cfg = config_value(&request);
    let credentials_id = credentials_id(&cfg);
    let grant = core_oauth2::grant(&cfg);
    let url = token_url(&cfg);
    let mut mode = mode;

    if url.trim().is_empty() {
        return Err(match grant.as_str() {
            "implicit" => "OAuth2 缺少 authorizationUrl".to_string(),
            _ => "OAuth2 缺少 accessTokenUrl".to_string(),
        });
    }

    let cached = cached_credentials(state, &collection_uid, &credentials_id);

    // 自动模式先看缓存：没过期就直接用，省掉一次授权/换 token
    if mode == Mode::Auto {
        if let Some(entry) = &cached {
            let expired = oauth2_store::is_expired(&entry.credentials, oauth2_store::now_ms());
            if !expired {
                let has_token = oauth2_store::access_token(&entry.credentials, token_source(&cfg).as_deref())
                    .is_some();
                if has_token {
                    return Ok(build_response(
                        &collection_uid,
                        &credentials_id,
                        url,
                        entry.credentials.clone(),
                        json!({ "data": [], "fromCache": true }),
                    ));
                }
            } else if auto_refresh(&cfg) && refresh_token_of(&entry.credentials).is_some() {
                // 过期但有 refresh_token：转成刷新
                mode = Mode::Refresh;
            } else if !auto_fetch(&cfg) {
                // 不能自动获取：沿用过期 token（原版行为）
                return Ok(build_response(
                    &collection_uid,
                    &credentials_id,
                    url,
                    entry.credentials.clone(),
                    json!({ "data": [], "fromCache": true, "expired": true }),
                ));
            }
        } else if !auto_fetch(&cfg) {
            return Ok(build_response(
                &collection_uid,
                &credentials_id,
                url,
                Value::Null,
                json!({ "data": [], "fromCache": true, "missing": true }),
            ));
        }
    }

    // 刷新：refresh_token 来自缓存，其次取配置里的值
    if mode == Mode::Refresh || grant == "refresh_token" {
        let refresh = cached
            .as_ref()
            .and_then(|entry| refresh_token_of(&entry.credentials))
            .or_else(|| {
                let configured = interpolate(&string_at(&cfg, "refreshToken"), &vars);
                if configured.is_empty() {
                    None
                } else {
                    Some(configured)
                }
            })
            .ok_or_else(|| "没有可用的 refresh_token，请先获取 Token".to_string())?;
        if let Some(obj) = cfg.as_object_mut() {
            obj.insert("refreshToken".into(), json!(refresh));
            obj.insert("grantType".into(), json!("refresh_token"));
        }
    }

    // 交互式授权（授权码 / implicit）
    if core_oauth2::is_interactive(&cfg)
        && mode != Mode::Refresh
        && core_oauth2::grant(&cfg) != "refresh_token"
    {
        let flow = app.state::<FlowState>().inner().clone();
        let use_system_browser = state
            .preferences
            .lock()
            .unwrap()
            .get("request")
            .and_then(|r| r.get("oauth2"))
            .and_then(|o| o.get("useSystemBrowser"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let auth = crate::oauth2::authorize(&app, &flow, &cfg, &vars, use_system_browser).await?;
        let mut credentials = if let Some(implicit) = auth.implicit {
            implicit
        } else {
            let mut exchange = cfg.clone();
            if let Some(obj) = exchange.as_object_mut() {
                obj.insert("callbackUrl".into(), json!(auth.redirect_uri));
                if let Some(code) = &auth.code {
                    obj.insert("code".into(), json!(code));
                }
                if let Some(verifier) = &auth.verifier {
                    obj.insert("codeVerifier".into(), json!(verifier));
                }
            }
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(60))
                .build()
                .map_err(|e| format!("创建 HTTP 客户端失败：{e}"))?;
            let form = core_oauth2::build_form(
                &exchange,
                &vars,
                "authorization_code",
                auth.code.as_deref(),
                auth.verifier.as_deref(),
            )?;
            core_oauth2::post_token(&client, &exchange, &vars, "authorization_code", "token", form)
                .await?
                .json
        };
        if let Some(obj) = credentials.as_object_mut() {
            obj.insert("created_at".into(), json!(oauth2_store::now_ms()));
        }
        persist(
            state,
            CredentialEntry {
                collection_uid: collection_uid.clone(),
                credentials_id: credentials_id.clone(),
                url: url.clone(),
                credentials: credentials.clone(),
                created_at: oauth2_store::now_ms(),
            },
        );
        let debug = json!({ "authorizeUrl": auth.authorize_url, "data": [] });
        return Ok(build_response(
            &collection_uid,
            &credentials_id,
            url,
            credentials,
            debug,
        ));
    }

    // 直接打 token 端点
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败：{e}"))?;
    let tab = if core_oauth2::grant(&cfg) == "refresh_token" {
        "refresh"
    } else {
        "token"
    };
    let form = core_oauth2::build_form(&cfg, &vars, &core_oauth2::grant(&cfg), None, None)?;
    let result = core_oauth2::post_token(&client, &cfg, &vars, &core_oauth2::grant(&cfg), tab, form).await?;
    let mut credentials = result.json;
    if let Some(obj) = credentials.as_object_mut() {
        obj.insert("created_at".into(), json!(oauth2_store::now_ms()));
    }
    persist(
        state,
        CredentialEntry {
            collection_uid: collection_uid.clone(),
            credentials_id: credentials_id.clone(),
            url: url.clone(),
            credentials: credentials.clone(),
            created_at: oauth2_store::now_ms(),
        },
    );
    Ok(build_response(
        &collection_uid,
        &credentials_id,
        url,
        credentials,
        debug_entry(
            result.debug.get("request").cloned().unwrap_or_default(),
            result.debug.get("response").cloned().unwrap_or_default(),
        ),
    ))
}

#[tauri::command]
pub async fn fetch_oauth2_credentials(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    payload: Value,
) -> Result<Value, String> {
    run(app, &state, payload, Mode::Fetch).await
}

#[tauri::command]
pub async fn refresh_oauth2_credentials(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    payload: Value,
) -> Result<Value, String> {
    run(app, &state, payload, Mode::Refresh).await
}

/// 前端 `clear-oauth2-cache`：三个位置参数
#[tauri::command]
pub fn clear_oauth2_cache(
    state: State<'_, AppState>,
    collection_uid: String,
    url: String,
    credentials_id: String,
) -> Result<Value, String> {
    let removed = {
        let mut store = state.oauth2_store.lock().unwrap();
        store.clear(&collection_uid, &url, &credentials_id)
    };
    if removed {
        state.save_oauth2();
    }
    Ok(json!({ "success": true, "cleared": removed }))
}

#[tauri::command]
pub fn oauth2_authorization_in_progress(app: tauri::AppHandle) -> bool {
    app.state::<FlowState>().is_active()
}

#[tauri::command]
pub fn cancel_oauth2_authorization(app: tauri::AppHandle) -> Value {
    let cancelled = app.state::<FlowState>().request_cancel();
    json!({ "success": true, "cancelled": cancelled })
}

/// 发送请求前拿到本次要用的 OAuth2 access token。
/// `item` / `collection` 必须是**合并过 draft** 的副本，否则读到的是旧认证配置。
pub async fn resolve_token_for_request(
    app: &tauri::AppHandle,
    state: &AppState,
    item: &Value,
    collection: &Value,
) -> Option<String> {
    let auth = bruno_core::runner::effective_ui_auth(item, collection)?;
    if auth.get("mode").and_then(|v| v.as_str()) != Some("oauth2") {
        return None;
    }
    let cfg = config_value(&json!({ "auth": auth }));
    let collection_uid = collection
        .get("uid")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let credentials_id = credentials_id(&cfg);
    let source = token_source(&cfg);

    if let Some(entry) = cached_credentials(state, &collection_uid, &credentials_id) {
        if !oauth2_store::is_expired(&entry.credentials, oauth2_store::now_ms()) {
            if let Some(token) = oauth2_store::access_token(&entry.credentials, source.as_deref()) {
                return Some(token);
            }
        }
    }
    if !auto_fetch(&cfg) {
        return None;
    }

    let payload = json!({
        "request": { "auth": auth },
        "collection": collection,
    });
    match run(app.clone(), state, payload, Mode::Auto).await {
        Ok(result) => oauth2_store::access_token(
            result.get("credentials").unwrap_or(&Value::Null),
            source.as_deref(),
        ),
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_value_prefers_nested_oauth2() {
        let request = json!({ "auth": { "mode": "oauth2", "oauth2": { "clientId": "c" } } });
        assert_eq!(config_value(&request)["clientId"], json!("c"));

        // 扁平形状（旧数据）也要认
        let request = json!({ "auth": { "mode": "oauth2", "clientId": "flat" } });
        assert_eq!(config_value(&request)["clientId"], json!("flat"));
        assert!(config_value(&json!({}))["mode"].is_null());
    }

    #[test]
    fn credentials_id_defaults() {
        assert_eq!(credentials_id(&json!({})), "credentials");
        assert_eq!(credentials_id(&json!({ "credentialsId": "x" })), "x");
    }

    #[test]
    fn payload_vars_merges_layers() {
        let payload = json!({
            "collection": { "globalEnvironmentVariables": { "host": "g" } },
            "request": { "variables": { "token": "r" } },
            "variables": { "rt": 1 }
        });
        let vars = payload_vars(&payload);
        assert_eq!(vars.get("host"), Some(&"g".to_string()));
        assert_eq!(vars.get("token"), Some(&"r".to_string()));
        assert_eq!(vars.get("rt"), Some(&"1".to_string()));
    }

    #[test]
    fn token_url_for_implicit_is_authorization_url() {
        assert_eq!(
            token_url(&json!({ "grantType": "implicit", "authorizationUrl": "https://a" })),
            "https://a"
        );
        assert_eq!(
            token_url(&json!({ "grantType": "client_credentials", "accessTokenUrl": "https://t" })),
            "https://t"
        );
    }
}
