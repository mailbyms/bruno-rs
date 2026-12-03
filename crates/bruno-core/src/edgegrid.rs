//! Akamai EdgeGrid（EG1-HMAC-SHA256）请求签名。
//!
//! 逐字节对齐 Akamai 官方客户端与 `packages/bruno-common/src/utils/edgegrid.ts`：
//! data-to-sign 用 `\t` 连接，签名密钥是 `base64(HMAC(timestamp, clientSecret))` 的**字符串**。

use crate::interpolate::{interpolate, Vars};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub const MAX_BODY_SIZE_DEFAULT: usize = 131072;

fn present(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty() && t != "undefined"
}

fn hmac_b64(data: &str, key: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(key.as_bytes()).expect("hmac key");
    mac.update(data.as_bytes());
    B64.encode(mac.finalize().into_bytes())
}

fn sha256_b64(data: &str) -> String {
    B64.encode(Sha256::digest(data.as_bytes()))
}

/// `YYYYMMDDTHH:MM:SS+0000`（UTC）
pub fn timestamp_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format_timestamp(secs)
}

fn format_timestamp(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (h, mi, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // Howard Hinnant civil_from_days
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}{m:02}{d:02}T{h:02}:{mi:02}:{s:02}+0000")
}

fn canonical_headers(headers_to_sign: &str, headers: &[(String, String)]) -> String {
    if !present(headers_to_sign) {
        return String::new();
    }
    headers_to_sign
        .split(',')
        .map(|n| n.trim().to_lowercase())
        .filter(|n| !n.is_empty())
        .filter_map(|name| {
            headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(&name))
                .map(|(_, v)| {
                    let collapsed = v.split_whitespace().collect::<Vec<_>>().join(" ");
                    format!("{name}:{collapsed}")
                })
        })
        .collect::<Vec<_>>()
        .join("\t")
}

/// Akamai 只对 POST 计算 body hash，按字符截断到 maxBodySize（与原版 substring 一致）。
fn content_hash(method: &str, body: Option<&str>, max: usize) -> String {
    if method.to_uppercase() != "POST" {
        return String::new();
    }
    let Some(body) = body else { return String::new() };
    if body.is_empty() {
        return String::new();
    }
    let truncated: String = body.chars().take(max).collect();
    sha256_b64(&truncated)
}

pub fn sign(
    cfg: &Value,
    vars: &Vars,
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body_text: Option<&str>,
) -> Result<String, String> {
    let get = |k: &str| {
        cfg.get(k)
            .and_then(|v| v.as_str())
            .map(|s| interpolate(s, vars))
            .unwrap_or_default()
    };
    let access_token = get("accessToken");
    let client_token = get("clientToken");
    let client_secret = get("clientSecret");
    if !present(&access_token) {
        return Err("EdgeGrid：accessToken 为空".into());
    }
    if !present(&client_token) {
        return Err("EdgeGrid：clientToken 为空".into());
    }
    if !present(&client_secret) {
        return Err("EdgeGrid：clientSecret 为空".into());
    }

    let nonce = {
        let given = get("nonce");
        if present(&given) {
            given
        } else {
            uuid::Uuid::new_v4().to_string()
        }
    };
    let timestamp = {
        let given = get("timestamp");
        if present(&given) {
            given
        } else {
            timestamp_now()
        }
    };

    let max_body_size = cfg
        .get("maxBodySize")
        .and_then(|v| {
            v.as_u64()
                .map(|n| n as usize)
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
        .unwrap_or(MAX_BODY_SIZE_DEFAULT);

    let parsed = url::Url::parse(url).map_err(|e| format!("EdgeGrid：请求 URL 非法：{e}"))?;
    let base_url = get("baseURL");
    let url_to_sign = if present(&base_url) {
        let trimmed = base_url.trim();
        let has_scheme = {
            let b = trimmed.as_bytes();
            b.len() > 3 && b[0].is_ascii_alphabetic() && trimmed.contains("://")
        };
        let normalized = if has_scheme {
            trimmed.to_string()
        } else {
            format!("{}://{}", parsed.scheme(), trimmed)
        };
        let base = url::Url::parse(&normalized).map_err(|e| format!("EdgeGrid：baseURL 非法：{e}"))?;
        let host = base.host_str().unwrap_or("");
        let host = match base.port() {
            Some(p) => format!("{host}:{p}"),
            None => host.to_string(),
        };
        let mut out = format!("{}://{}{}", base.scheme(), host, parsed.path());
        if let Some(q) = parsed.query() {
            out.push('?');
            out.push_str(q);
        }
        out
    } else {
        url.to_string()
    };
    let sign_url = url::Url::parse(&url_to_sign).map_err(|e| format!("EdgeGrid：签名 URL 非法：{e}"))?;

    let auth_header = format!(
        "EG1-HMAC-SHA256 client_token={client_token};access_token={access_token};timestamp={timestamp};nonce={nonce};"
    );

    let data_to_sign = [
        method.to_uppercase(),
        sign_url.scheme().to_string(),
        match sign_url.port() {
            Some(p) => format!("{}:{}", sign_url.host_str().unwrap_or(""), p),
            None => sign_url.host_str().unwrap_or("").to_string(),
        },
        match sign_url.query() {
            Some(q) => format!("{}?{}", sign_url.path(), q),
            None => sign_url.path().to_string(),
        },
        canonical_headers(&get("headersToSign"), headers),
        content_hash(method, body_text, max_body_size),
        auth_header.clone(),
    ]
    .join("\t");

    let signing_key = hmac_b64(&timestamp, &client_secret);
    let signature = hmac_b64(&data_to_sign, &signing_key);
    Ok(format!("{auth_header}signature={signature}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn timestamp_has_edgegrid_shape() {
        // 2024-01-02T03:04:05Z
        assert_eq!(format_timestamp(1_704_164_645), "20240102T03:04:05+0000");
    }

    #[test]
    fn content_hash_only_for_post() {
        assert_eq!(content_hash("GET", Some("abc"), 1024), "");
        assert_eq!(content_hash("POST", None, 1024), "");
        assert_eq!(content_hash("POST", Some(""), 1024), "");
        assert_eq!(content_hash("POST", Some("abc"), 1024), sha256_b64("abc"));
        // 截断按字符数
        assert_eq!(content_hash("POST", Some("abcdef"), 3), sha256_b64("abc"));
    }

    #[test]
    fn canonical_headers_lowercases_and_collapses() {
        let headers = vec![
            ("Content-Type".to_string(), "application/json".to_string()),
            ("X-Custom".to_string(), "  a   b ".to_string()),
        ];
        assert_eq!(
            canonical_headers("content-type, x-custom, missing", &headers),
            "content-type:application/json\tx-custom:a b"
        );
        assert_eq!(canonical_headers("", &headers), "");
    }

    #[test]
    fn signature_is_stable_for_fixed_inputs() {
        let cfg = json!({
            "accessToken": "akab-access",
            "clientToken": "akab-client",
            "clientSecret": "secret",
            "nonce": "nonce-1",
            "timestamp": "20240102T030405+0000",
            "headersToSign": "content-type"
        });
        let headers = vec![("content-type".to_string(), "application/json".to_string())];
        let header = sign(
            &cfg,
            &Vars::new(),
            "POST",
            "https://akab-xxx.luna.akamaiapis.net/identity-management/v1/users?limit=5",
            &headers,
            Some("{\"a\":1}"),
        )
        .unwrap();
        assert!(header.starts_with(
            "EG1-HMAC-SHA256 client_token=akab-client;access_token=akab-access;timestamp=20240102T030405+0000;nonce=nonce-1;signature="
        ));
        // 同样输入必须得到同样签名
        let again = sign(
            &cfg,
            &Vars::new(),
            "POST",
            "https://akab-xxx.luna.akamaiapis.net/identity-management/v1/users?limit=5",
            &headers,
            Some("{\"a\":1}"),
        )
        .unwrap();
        assert_eq!(header, again);
    }

    #[test]
    fn missing_credentials_are_reported() {
        let err = sign(
            &json!({"clientToken": "c"}),
            &Vars::new(),
            "GET",
            "https://example.com/",
            &[],
            None,
        )
        .unwrap_err();
        assert!(err.contains("accessToken"));
    }
}
