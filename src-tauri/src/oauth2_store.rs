//! OAuth2 凭据缓存（对齐原版 electron-store 的 oauth2 存储）。
//!
//! 只落在应用自己的数据目录 `<data>/oauth2-credentials.json`；
//! UI 侧还有一份 Redux 缓存，两边按 (collectionUid, credentialsId) 对齐。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CredentialEntry {
    #[serde(default)]
    pub collection_uid: String,
    #[serde(default)]
    pub credentials_id: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub credentials: Value,
    #[serde(default)]
    pub created_at: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub entries: Vec<CredentialEntry>,
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl Store {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        if let Ok(raw) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, raw);
        }
    }

    pub fn upsert(&mut self, entry: CredentialEntry) {
        self.entries.retain(|e| {
            !(e.collection_uid == entry.collection_uid
                && e.credentials_id == entry.credentials_id)
        });
        self.entries.push(entry);
    }

    pub fn find(&self, collection_uid: &str, credentials_id: &str) -> Option<&CredentialEntry> {
        self.entries.iter().find(|e| {
            e.collection_uid == collection_uid && e.credentials_id == credentials_id
        })
    }

    /// 与原版 clear-oauth2-cache 的入参一致：三个条件都参与匹配（url 为空则忽略）。
    pub fn clear(&mut self, collection_uid: &str, url: &str, credentials_id: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| {
            !(e.collection_uid == collection_uid
                && e.credentials_id == credentials_id
                && (url.is_empty() || e.url == url))
        });
        before != self.entries.len()
    }
}

/// 取 token 文本；`tokenSource=id_token` 时优先 id_token。
pub fn access_token(credentials: &Value, token_source: Option<&str>) -> Option<String> {
    let pick = |key: &str| credentials.get(key).and_then(|v| v.as_str());
    match token_source {
        Some("id_token") => pick("id_token").or_else(|| pick("access_token")),
        _ => pick("access_token").or_else(|| pick("id_token")),
    }
    .map(|s| s.to_string())
    .filter(|s| !s.is_empty())
}

/// `expires_in` 已过（留 5 秒余量）；没有 expires_in 视为不过期。
pub fn is_expired(credentials: &Value, now: i64) -> bool {
    let expires_in = credentials
        .get("expires_in")
        .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())));
    let created_at = credentials
        .get("created_at")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    match (expires_in, created_at) {
        (Some(ttl), created) if ttl > 0 && created > 0 => now > created + ttl * 1000 - 5000,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn upsert_replaces_same_key_and_clear_matches_all_fields() {
        let mut store = Store::default();
        store.upsert(CredentialEntry {
            collection_uid: "c1".into(),
            credentials_id: "id".into(),
            url: "https://a/token".into(),
            credentials: json!({"access_token": "t1"}),
            created_at: 1,
        });
        store.upsert(CredentialEntry {
            collection_uid: "c1".into(),
            credentials_id: "id".into(),
            url: "https://a/token".into(),
            credentials: json!({"access_token": "t2"}),
            created_at: 2,
        });
        assert_eq!(store.entries.len(), 1);
        assert_eq!(store.find("c1", "id").unwrap().created_at, 2);

        assert!(!store.clear("c1", "https://other/token", "id"));
        assert!(store.clear("c1", "https://a/token", "id"));
        assert!(store.entries.is_empty());
    }

    #[test]
    fn expiry_uses_expires_in_and_created_at() {
        let now = 10_000_000;
        let fresh = json!({"expires_in": 3600, "created_at": now - 1000});
        assert!(!is_expired(&fresh, now));
        let stale = json!({"expires_in": 60, "created_at": now - 120_000});
        assert!(is_expired(&stale, now));
        // 没有 expires_in 的一律当作长期有效
        assert!(!is_expired(&json!({"access_token": "t"}), now));
    }

    #[test]
    fn token_source_picks_id_token() {
        let creds = json!({"access_token": "a", "id_token": "i"});
        assert_eq!(access_token(&creds, None).as_deref(), Some("a"));
        assert_eq!(access_token(&creds, Some("id_token")).as_deref(), Some("i"));
    }
}
