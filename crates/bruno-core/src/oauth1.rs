//! OAuth 1.0a（RFC 5849）请求签名。
//!
//! 语义对齐原版 `packages/bruno-requests/src/auth/oauth1-request-authorization.ts`：
//! HMAC-SHA1/256/512、PLAINTEXT 已实现；RSA-SHA* 需要私钥解析，暂未实现（返回明确错误）。
//! 签名参数可放 header / query / body 三处，form-urlencoded 请求体参与签名基串。

use crate::interpolate::{interpolate, Vars};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use hmac::{Hmac, KeyInit, Mac};
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde_json::Value;
use sha1::Sha1;
use sha2::{Sha256, Sha512};

/// RFC 5849 §3.6：除 `A-Za-z0-9-._~` 外全部百分号编码。
const RFC3986: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

#[derive(Debug, Clone, Default)]
pub struct Config {
    pub consumer_key: String,
    pub consumer_secret: String,
    pub access_token: String,
    pub access_token_secret: String,
    pub callback_url: String,
    pub verifier: String,
    pub signature_method: String,
    pub private_key: String,
    pub private_key_type: String,
    pub timestamp: String,
    pub nonce: String,
    pub version: String,
    pub realm: String,
    pub placement: String,
    pub include_body_hash: bool,
}

pub fn config_from_json(cfg: &Value, vars: &Vars) -> Config {
    let s = |key: &str| {
        cfg.get(key)
            .and_then(|v| v.as_str())
            .map(|v| interpolate(v, vars))
            .unwrap_or_default()
    };
    Config {
        consumer_key: s("consumerKey"),
        consumer_secret: s("consumerSecret"),
        access_token: s("accessToken"),
        access_token_secret: s("accessTokenSecret"),
        callback_url: s("callbackUrl"),
        verifier: s("verifier"),
        signature_method: {
            let v = s("signatureMethod");
            if v.is_empty() {
                "HMAC-SHA1".into()
            } else {
                v
            }
        },
        private_key: s("privateKey"),
        private_key_type: {
            let v = s("privateKeyType");
            if v.is_empty() {
                "text".into()
            } else {
                v
            }
        },
        timestamp: s("timestamp"),
        nonce: s("nonce"),
        version: {
            let v = s("version");
            if v.is_empty() {
                "1.0".into()
            } else {
                v
            }
        },
        realm: s("realm"),
        placement: {
            let v = s("placement");
            if v.is_empty() {
                "header".into()
            } else {
                v
            }
        },
        include_body_hash: cfg
            .get("includeBodyHash")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
    }
}

/// 签名产物：调用方按放置位置落到 header / query / body。
#[derive(Debug, Default, Clone)]
pub struct Signed {
    pub authorization: Option<String>,
    pub query_params: Vec<(String, String)>,
    pub body_params: Vec<(String, String)>,
}

fn pct(input: &str) -> String {
    utf8_percent_encode(input, RFC3986).to_string()
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn nonce() -> String {
    use rand::RngExt;
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut rng = rand::rng();
    (0..32)
        .map(|_| CHARS[rng.random_range(0..CHARS.len())] as char)
        .collect()
}

/// 只解 `%XX`，不把 `+` 当空格（RFC 5849 里 `+` 是字面量）。
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn query_pairs(url: &str) -> Vec<(String, String)> {
    let Some((_, rest)) = url.split_once('?') else {
        return Vec::new();
    };
    let query = rest.split('#').next().unwrap_or("");
    query
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|pair| match pair.split_once('=') {
            Some((k, v)) => (percent_decode(k), percent_decode(v)),
            None => (percent_decode(pair), String::new()),
        })
        .collect()
}

/// RFC 5849 §3.4.1.2：小写 scheme/host、去掉默认端口、丢弃 query 与 fragment。
fn base_url(url: &str) -> String {
    match url::Url::parse(url) {
        Ok(parsed) => {
            let scheme = parsed.scheme().to_lowercase();
            let host = parsed.host_str().unwrap_or("").to_lowercase();
            let port = parsed.port().map(|p| p.to_string()).filter(|p| {
                !((scheme == "http" && p == "80") || (scheme == "https" && p == "443"))
            });
            let authority = match port {
                Some(p) => format!("{host}:{p}"),
                None => host,
            };
            format!("{scheme}://{authority}{}", parsed.path())
        }
        Err(_) => url.split('?').next().unwrap_or("").split('#').next().unwrap_or("").to_string(),
    }
}

fn sign_with(method: &str, base_string: &str, key: &str) -> Result<String, String> {
    let bytes = base_string.as_bytes();
    match method {
        "PLAINTEXT" => Ok(key.to_string()),
        "HMAC-SHA1" => {
            let mut mac = Hmac::<Sha1>::new_from_slice(key.as_bytes()).map_err(|e| e.to_string())?;
            mac.update(bytes);
            Ok(B64.encode(mac.finalize().into_bytes()))
        }
        "HMAC-SHA256" => {
            let mut mac = Hmac::<Sha256>::new_from_slice(key.as_bytes()).map_err(|e| e.to_string())?;
            mac.update(bytes);
            Ok(B64.encode(mac.finalize().into_bytes()))
        }
        "HMAC-SHA512" => {
            let mut mac = Hmac::<Sha512>::new_from_slice(key.as_bytes()).map_err(|e| e.to_string())?;
            mac.update(bytes);
            Ok(B64.encode(mac.finalize().into_bytes()))
        }
        other if other.starts_with("RSA-") => Err(format!(
            "OAuth1 的 {other} 签名需要私钥解析，当前版本未支持，请改用 HMAC-SHA1/256"
        )),
        other => Err(format!("不支持的 OAuth1 签名方法：{other}")),
    }
}

fn body_hash(cfg: &Config, body: &str) -> String {
    match cfg.signature_method.as_str() {
        "HMAC-SHA512" | "RSA-SHA512" => {
            use sha2::Digest;
            B64.encode(Sha512::digest(body.as_bytes()))
        }
        "HMAC-SHA256" | "RSA-SHA256" => {
            use sha2::Digest;
            B64.encode(Sha256::digest(body.as_bytes()))
        }
        _ => {
            use sha1::Digest;
            B64.encode(Sha1::digest(body.as_bytes()))
        }
    }
}

fn header_value(realm: &str, params: &[(String, String)]) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !realm.is_empty() {
        let escaped = realm.replace('\\', "\\\\").replace('"', "\\\"");
        parts.push(format!("realm=\"{escaped}\""));
    }
    let mut sorted = params.to_vec();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    for (k, v) in sorted {
        parts.push(format!("{}=\"{}\"", pct(&k), pct(&v)));
    }
    format!("OAuth {}", parts.join(", "))
}

/// 生成签名。`form_body` 是 content-type 为 form-urlencoded 时的请求体参数，
/// `body_text` 是实际发送的 body（body hash 用）。
pub fn sign(
    cfg: &Config,
    method: &str,
    url: &str,
    headers: &[(String, String)],
    form_body: Option<&[(String, String)]>,
    body_text: Option<&str>,
) -> Result<Signed, String> {
    if cfg.consumer_key.is_empty() {
        return Err("OAuth1：consumerKey 为空".into());
    }
    let method_upper = method.to_uppercase();
    let mut oauth: Vec<(String, String)> = vec![
        ("oauth_consumer_key".into(), cfg.consumer_key.clone()),
        (
            "oauth_nonce".into(),
            if cfg.nonce.is_empty() { nonce() } else { cfg.nonce.clone() },
        ),
        ("oauth_signature_method".into(), cfg.signature_method.clone()),
        (
            "oauth_timestamp".into(),
            if cfg.timestamp.is_empty() {
                unix_now().to_string()
            } else {
                cfg.timestamp.clone()
            },
        ),
        ("oauth_version".into(), cfg.version.clone()),
    ];
    if !cfg.access_token.is_empty() {
        oauth.push(("oauth_token".into(), cfg.access_token.clone()));
    }
    if !cfg.callback_url.is_empty() {
        oauth.push(("oauth_callback".into(), cfg.callback_url.clone()));
    }
    if !cfg.verifier.is_empty() {
        oauth.push(("oauth_verifier".into(), cfg.verifier.clone()));
    }

    let content_type = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        .map(|(_, v)| v.to_ascii_lowercase())
        .unwrap_or_default();
    let is_form = content_type.contains("application/x-www-form-urlencoded");

    let mut extra: Vec<(String, String)> = query_pairs(url);
    let mut body_params: Vec<(String, String)> = Vec::new();
    if is_form {
        if let Some(pairs) = form_body {
            for (k, v) in pairs {
                if k.starts_with("oauth_") {
                    oauth.push((k.clone(), v.clone()));
                } else {
                    body_params.push((k.clone(), v.clone()));
                }
            }
        }
    }
    // draft-eaton-oauth-bodyhash-00：form-urlencoded 时不得带 oauth_body_hash
    if cfg.include_body_hash && !is_form {
        let hash = body_hash(cfg, body_text.unwrap_or(""));
        oauth.push(("oauth_body_hash".into(), hash));
    }
    extra.extend(body_params.iter().cloned());

    // RFC 5849 §3.4.1.3.2：encoded key / encoded value 排序后拼接
    let mut collected: Vec<(String, String)> = oauth
        .iter()
        .map(|(k, v)| (pct(k), pct(v)))
        .chain(extra.iter().map(|(k, v)| (pct(k), pct(v))))
        .collect();
    collected.sort();
    let parameter_string = collected
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");

    let base_string = format!(
        "{}&{}&{}",
        method_upper,
        pct(&base_url(url)),
        pct(&parameter_string)
    );
    let signing_key = format!(
        "{}&{}",
        pct(&cfg.consumer_secret),
        pct(&cfg.access_token_secret)
    );
    let signature = sign_with(&cfg.signature_method, &base_string, &signing_key)?;
    oauth.push(("oauth_signature".into(), signature));

    let mut out = Signed::default();
    match cfg.placement.as_str() {
        "query" => {
            // 原版用 searchParams.set，同名参数会被替换
            out.query_params = oauth.clone();
        }
        "body" => {
            out.body_params = oauth.clone();
        }
        _ => {
            out.authorization = Some(header_value(&cfg.realm, &oauth));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        Config {
            consumer_key: "dpf43f3p2l4k3l03".into(),
            consumer_secret: "kd94hf93k423kf44".into(),
            access_token: "nnch734d00sl2jdk".into(),
            access_token_secret: "pfkkdhi9sl3r4s00".into(),
            signature_method: "HMAC-SHA1".into(),
            timestamp: "1191242096".into(),
            nonce: "kllo9940pd9333jh".into(),
            version: "1.0".into(),
            placement: "header".into(),
            ..Default::default()
        }
    }

    // RFC 5849 §3.4.1 的官方示例（GET /request?b5=%3D%253D&a3=a&c%40=&a2=r%20b）
    #[test]
    fn rfc5849_reference_signature() {
        let cfg = Config {
            consumer_key: "9djdj82h48djs9d2".into(),
            consumer_secret: "j49sk3j29djd".into(),
            access_token: "kkk9d7dh3k39sjv7".into(),
            access_token_secret: "dh893hdasih9".into(),
            signature_method: "HMAC-SHA1".into(),
            timestamp: "137131201".into(),
            nonce: "7d8f3e4a".into(),
            version: "1.0".into(),
            ..Default::default()
        };
        let signed = sign(
            &cfg,
            "POST",
            "http://example.com/request?b5=%3D%253D&a3=a&c%40=&a2=r%20b",
            &[(
                "content-type".into(),
                "application/x-www-form-urlencoded".into(),
            )],
            Some(&[("c2".into(), String::new()), ("a3".into(), "2 q".into())]),
            Some("c2=&a3=2+q"),
        )
        .unwrap();
        let header = signed.authorization.unwrap();
        // 期望的 base string（官方文档）
        let expected_base = "POST&http%3A%2F%2Fexample.com%2Frequest&a2%3Dr%2520b%26a3%3D2%2520q%26a3%3Da%26b5%3D%253D%25253D%26c%2540%3D%26c2%3D%26oauth_consumer_key%3D9djdj82h48djs9d2%26oauth_nonce%3D7d8f3e4a%26oauth_signature_method%3DHMAC-SHA1%26oauth_timestamp%3D137131201%26oauth_token%3Dkkk9d7dh3k39sjv7%26oauth_version%3D1.0";
        let key = "j49sk3j29djd&dh893hdasih9";
        let expected_sig = sign_with("HMAC-SHA1", expected_base, key).unwrap();
        assert!(
            header.contains(&format!("oauth_signature=\"{}\"", pct(&expected_sig))),
            "header={header} sig={expected_sig}"
        );
    }

    #[test]
    fn percent_encoding_matches_rfc5849() {
        assert_eq!(pct("r b"), "r%20b");
        assert_eq!(pct("="), "%3D");
        assert_eq!(pct("!*'()"), "%21%2A%27%28%29");
        assert_eq!(pct("~-._"), "~-._");
    }

    #[test]
    fn plaintext_signature_is_signing_key() {
        let mut c = cfg();
        c.signature_method = "PLAINTEXT".into();
        let signed = sign(&c, "GET", "http://example.com/", &[], None, None).unwrap();
        let header = signed.authorization.unwrap();
        assert!(header.contains("oauth_signature=\"kd94hf93k423kf44%26pfkkdhi9sl3r4s00\""));
    }

    #[test]
    fn rsasignature_reports_unsupported() {
        let mut c = cfg();
        c.signature_method = "RSA-SHA1".into();
        let err = sign(&c, "GET", "http://example.com/", &[], None, None).unwrap_err();
        assert!(err.contains("未支持"));
    }

    #[test]
    fn query_placement_returns_params() {
        let mut c = cfg();
        c.placement = "query".into();
        let signed = sign(&c, "GET", "http://example.com/a?x=1", &[], None, None).unwrap();
        assert!(signed.query_params.iter().any(|(k, _)| k == "oauth_signature"));
        assert!(signed.authorization.is_none());
    }
}
