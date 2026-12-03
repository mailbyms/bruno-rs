//! OAuth2 公共部分：授权 URL、PKCE、token 端点交换。
//!
//! 交互式授权（打开窗口 / 本地回调）在 `src-tauri` 里做，这里只保留与平台无关的逻辑，
//! 供 runner（发送请求时取 token）与命令层（UI「获取 Token」）共用。

use crate::interpolate::{interpolate, Vars};
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
use base64::Engine as _;
use rand::RngExt;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;

fn get(cfg: &Value, key: &str) -> String {
    cfg.get(key)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

pub fn grant(cfg: &Value) -> String {
    let g = get(cfg, "grantType");
    if g.is_empty() {
        "client_credentials".into()
    } else {
        g
    }
}

pub fn is_interactive(cfg: &Value) -> bool {
    matches!(grant(cfg).as_str(), "authorization_code" | "implicit")
}

fn random_hex(bytes: usize) -> String {
    let mut rng = rand::rng();
    (0..bytes)
        .map(|_| format!("{:02x}", rng.random_range(0..=255u8)))
        .collect()
}

pub fn code_verifier() -> String {
    let mut rng = rand::rng();
    let raw: Vec<u8> = (0..32).map(|_| rng.random_range(0..=255u8)).collect();
    B64URL.encode(raw)
}

pub fn code_challenge(verifier: &str) -> String {
    B64URL.encode(Sha256::digest(verifier.as_bytes()))
}

/// 用户填了 state 就按原样用（去掉首尾空白），否则生成随机值防 CSRF。
pub fn effective_state(cfg: &Value, vars: &Vars) -> String {
    let given = get(cfg, "state");
    let given = interpolate(&given, vars);
    let trimmed = given.trim();
    if trimmed.is_empty() {
        random_hex(16)
    } else {
        trimmed.to_string()
    }
}

/// 回调地址：为空时由调用方注入本地回环地址。
pub fn redirect_uri(cfg: &Value) -> String {
    get(cfg, "callbackUrl")
}

pub fn authorize_url(
    cfg: &Value,
    vars: &Vars,
    state: &str,
    challenge: Option<&str>,
    response_type: &str,
) -> Result<String, String> {
    let raw = get(cfg, "authorizationUrl");
    let raw = interpolate(&raw, vars);
    if raw.trim().is_empty() {
        return Err("OAuth2 缺少 authorizationUrl".into());
    }
    let mut url = url::Url::parse(raw.trim()).map_err(|e| format!("authorizationUrl 非法：{e}"))?;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("response_type", response_type);
        q.append_pair("client_id", &interpolate(&get(cfg, "clientId"), vars));
        let redirect = redirect_uri(cfg);
        if !redirect.is_empty() {
            q.append_pair("redirect_uri", &interpolate(&redirect, vars));
        }
        let scope = interpolate(&get(cfg, "scope"), vars);
        if !scope.is_empty() {
            q.append_pair("scope", &scope);
        }
        if let Some(challenge) = challenge {
            q.append_pair("code_challenge", challenge);
            q.append_pair("code_challenge_method", "S256");
        }
        if !state.is_empty() {
            q.append_pair("state", state);
        }
        if let Some(extra) = cfg.get("additionalParameters").and_then(|v| v.get("authorization")).and_then(|v| v.as_array()) {
            for entry in extra {
                if entry.get("enabled").and_then(|v| v.as_bool()) == Some(false) {
                    continue;
                }
                let name = entry.get("name").and_then(|v| v.as_str()).unwrap_or("");
                if name.is_empty() || entry.get("sendIn").and_then(|v| v.as_str()) != Some("queryparams") {
                    continue;
                }
                let value = interpolate(entry.get("value").and_then(|v| v.as_str()).unwrap_or(""), vars);
                q.append_pair(name, &value);
            }
        }
    }
    Ok(url.to_string())
}

fn apply_additional(
    cfg: &Value,
    vars: &Vars,
    tab: &str,
    form: &mut Vec<(String, String)>,
    headers: &mut Vec<(String, String)>,
    url: &mut String,
) {
    let Some(list) = cfg.get("additionalParameters").and_then(|v| v.get(tab)).and_then(|v| v.as_array()) else {
        return;
    };
    for entry in list {
        if entry.get("enabled").and_then(|v| v.as_bool()) == Some(false) {
            continue;
        }
        let name = entry.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if name.is_empty() {
            continue;
        }
        let value = interpolate(entry.get("value").and_then(|v| v.as_str()).unwrap_or(""), vars);
        match entry.get("sendIn").and_then(|v| v.as_str()).unwrap_or("body") {
            "headers" => headers.push((name.to_string(), value)),
            "queryparams" => {
                if let Ok(mut parsed) = url::Url::parse(url) {
                    parsed.query_pairs_mut().append_pair(name, &value);
                    *url = parsed.to_string();
                }
            }
            _ => form.push((name.to_string(), value)),
        }
    }
}

/// 构造 token 端点表单。`code` / `verifier` 仅授权码流程需要。
pub fn build_form(
    cfg: &Value,
    vars: &Vars,
    grant: &str,
    code: Option<&str>,
    verifier: Option<&str>,
) -> Result<Vec<(String, String)>, String> {
    let s = |key: &str| interpolate(&get(cfg, key), vars);
    let client_id = s("clientId");
    let client_secret = s("clientSecret");
    let basic = cfg.get("credentialsPlacement").and_then(|v| v.as_str()) == Some("basic_auth_header");
    let mut form: Vec<(String, String)> = vec![("grant_type".into(), grant.to_string())];
    let push_creds = |form: &mut Vec<(String, String)>| {
        if !basic {
            if !client_id.is_empty() {
                form.push(("client_id".into(), client_id.clone()));
            }
            if !client_secret.trim().is_empty() {
                form.push(("client_secret".into(), client_secret.clone()));
            }
        }
    };
    match grant {
        "client_credentials" => {
            push_creds(&mut form);
            let scope = s("scope");
            if !scope.is_empty() {
                form.push(("scope".into(), scope));
            }
        }
        "password" => {
            form.push(("username".into(), s("username")));
            form.push(("password".into(), s("password")));
            push_creds(&mut form);
            let scope = s("scope");
            if !scope.is_empty() {
                form.push(("scope".into(), scope));
            }
        }
        "refresh_token" => {
            let token = s("refreshToken");
            if token.is_empty() {
                return Err("refresh_token grant 缺少 refreshToken".into());
            }
            form.push(("refresh_token".into(), token));
            push_creds(&mut form);
        }
        "authorization_code" => {
            let code = code.ok_or_else(|| "authorization_code grant 缺少授权码".to_string())?;
            form.push(("code".into(), code.to_string()));
            let redirect = s("callbackUrl");
            if !redirect.is_empty() {
                form.push(("redirect_uri".into(), redirect));
            }
            push_creds(&mut form);
            if let Some(verifier) = verifier {
                form.push(("code_verifier".into(), verifier.to_string()));
            }
        }
        "" => {}
        other => return Err(format!("不支持的 grant_type：{other}")),
    }
    Ok(form)
}

/// token 端点的完整往返结果（`debug` 供 UI 的 Token Viewer 展示）。
pub struct TokenResult {
    pub json: Value,
    pub debug: Value,
}

pub async fn post_token(
    client: &reqwest::Client,
    cfg: &Value,
    vars: &Vars,
    _grant: &str,
    tab: &str,
    mut form: Vec<(String, String)>,
) -> Result<TokenResult, String> {
    let url = {
        let primary = if tab == "refresh" && !get(cfg, "refreshTokenUrl").trim().is_empty() {
            get(cfg, "refreshTokenUrl")
        } else {
            get(cfg, "accessTokenUrl")
        };
        interpolate(&primary, vars)
    };
    if url.trim().is_empty() {
        return Err("OAuth2 缺少 accessTokenUrl".into());
    }
    let mut headers: Vec<(String, String)> = vec![
        ("content-type".into(), "application/x-www-form-urlencoded".into()),
        ("accept".into(), "application/json".into()),
    ];
    let client_id = interpolate(&get(cfg, "clientId"), vars);
    let client_secret = interpolate(&get(cfg, "clientSecret"), vars);
    if cfg.get("credentialsPlacement").and_then(|v| v.as_str()) == Some("basic_auth_header") {
        use base64::engine::general_purpose::STANDARD as B64;
        headers.push((
            "authorization".into(),
            format!("Basic {}", B64.encode(format!("{client_id}:{client_secret}"))),
        ));
        form.retain(|(k, _)| k != "client_id" && k != "client_secret");
    }
    let mut url = url;
    apply_additional(cfg, vars, tab, &mut form, &mut headers, &mut url);

    let body = {
        let mut serializer = url::form_urlencoded::Serializer::new(String::new());
        for (k, v) in &form {
            serializer.append_pair(k, v);
        }
        serializer.finish()
    };
    let mut request = client.post(&url);
    for (k, v) in &headers {
        request = request.header(k, v);
    }
    let response = request
        .body(body.clone())
        .send()
        .await
        .map_err(|e| format!("token 端点请求失败：{e:#}"))?;
    let status = response.status();
    let response_headers: HashMap<String, String> = response
        .headers()
        .iter()
        .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    let text = response.text().await.unwrap_or_default();
    let headers_json = serde_json::to_value(&headers).unwrap_or_default();
    let debug = serde_json::json!({
        "request": {
            "url": url,
            "method": "POST",
            "headers": headers_json,
            "data": body,
        },
        "response": {
            "status": status.as_u16(),
            "statusText": status.canonical_reason().unwrap_or(""),
            "headers": response_headers,
            "data": serde_json::from_str::<Value>(&text).unwrap_or_else(|_| Value::String(text.clone())),
        }
    });
    if !status.is_success() {
        return Err(format!("token 端点返回 {status}：{text}"));
    }
    let json: Value =
        serde_json::from_str(&text).map_err(|e| format!("token 响应不是 JSON：{e}；{text}"))?;
    Ok(TokenResult { json, debug })
}

/// 从 token 响应里挑出实际要用的那个（`tokenSource=id_token` 时取 id_token）。
pub fn pick_token(cfg: &Value, json: &Value) -> Option<String> {
    let field = if cfg.get("tokenSource").and_then(|v| v.as_str()) == Some("id_token") {
        "id_token"
    } else {
        "access_token"
    };
    json.get(field)
        .or_else(|| json.get("access_token"))
        .or_else(|| json.get("id_token"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn authorize_url_contains_required_params() {
        let cfg = json!({
            "authorizationUrl": "https://id.example.com/oauth2/authorize?prompt=consent",
            "clientId": "cid",
            "callbackUrl": "http://127.0.0.1:1234/callback",
            "scope": "openid profile",
            "additionalParameters": { "authorization": [
                { "name": "audience", "value": "api", "enabled": true, "sendIn": "queryparams" },
                { "name": "x-header", "value": "1", "enabled": true, "sendIn": "headers" }
            ]}
        });
        let url = authorize_url(&cfg, &Vars::new(), "st", Some("ch"), "code").unwrap();
        assert!(url.contains("prompt=consent"), "{url}");
        assert!(url.contains("response_type=code"));
        assert!(url.contains("client_id=cid"));
        assert!(url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A1234%2Fcallback"));
        assert!(url.contains("scope=openid+profile") || url.contains("scope=openid%20profile"));
        assert!(url.contains("code_challenge=ch"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("state=st"));
        assert!(url.contains("audience=api"));
        // sendIn=headers 的参数不能进 query
        assert!(!url.contains("x-header"));
    }

    #[test]
    fn pkce_challenge_is_s256_base64url() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        // RFC 7636 附录 B
        assert_eq!(
            code_challenge(verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn state_falls_back_to_random() {
        let cfg = json!({ "state": "   " });
        let a = effective_state(&cfg, &Vars::new());
        let b = effective_state(&cfg, &Vars::new());
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);

        let cfg = json!({ "state": " my-state " });
        assert_eq!(effective_state(&cfg, &Vars::new()), "my-state");
    }

    #[test]
    fn form_uses_basic_auth_when_configured() {
        let cfg = json!({
            "clientId": "cid",
            "clientSecret": "sec",
            "credentialsPlacement": "basic_auth_header"
        });
        let form = build_form(&cfg, &Vars::new(), "client_credentials", None, None).unwrap();
        assert!(form.iter().all(|(k, _)| k != "client_id"));
        assert_eq!(form[0], ("grant_type".to_string(), "client_credentials".to_string()));
    }

    #[test]
    fn authorization_code_form_requires_code() {
        let cfg = json!({ "clientId": "cid", "callbackUrl": "http://127.0.0.1/cb" });
        assert!(build_form(&cfg, &Vars::new(), "authorization_code", None, None).is_err());
        let form = build_form(
            &cfg,
            &Vars::new(),
            "authorization_code",
            Some("abc"),
            Some("verifier"),
        )
        .unwrap();
        assert!(form.contains(&("code".into(), "abc".into())));
        assert!(form.contains(&("redirect_uri".into(), "http://127.0.0.1/cb".into())));
        assert!(form.contains(&("code_verifier".into(), "verifier".into())));
    }

    #[test]
    fn pick_token_honours_token_source() {
        let json = json!({ "access_token": "a", "id_token": "i" });
        assert_eq!(pick_token(&json!({}), &json).as_deref(), Some("a"));
        assert_eq!(
            pick_token(&json!({ "tokenSource": "id_token" }), &json).as_deref(),
            Some("i")
        );
    }
}
