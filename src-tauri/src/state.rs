//! 应用状态：集合索引 + 设置 + 偏好 + cookie jar。冷启动不加载任何文档（与 xmind-rs 一致）。

use crate::paths::{self, DataLayout};
use bruno_core::cookies::CookieJar;
use bruno_core::Collection;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceCollection {
    pub name: String,
    pub path: String,
    /// 原版工作区配置里的 collections[].remote
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
}

/// 默认工作区（不落 workspace.yml，集合列表存在 settings.json）
pub const DEFAULT_WORKSPACE_UID: &str = "brunorsdefaultworkspace1";

/// 用户自己建/打开的工作区，对应磁盘上的 `<dir>/workspace.yml`
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
pub struct WorkspaceEntry {
    pub uid: String,
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub collections: Vec<WorkspaceCollection>,
    #[serde(default)]
    pub docs: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub recent_collections: Vec<String>,
    /// 默认工作区里收录的集合（对应原版 workspace.yml 的 collections）
    #[serde(default)]
    pub workspace_collections: Vec<WorkspaceCollection>,
    #[serde(default = "default_theme")]
    pub theme: String,
    /// 默认工作区之外的其它工作区
    #[serde(default)]
    pub workspaces: Vec<WorkspaceEntry>,
    /// 当前激活的工作区；为空表示默认工作区
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_workspace_uid: Option<String>,
}

fn default_theme() -> String {
    "dark".into()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            recent_collections: Vec::new(),
            workspace_collections: Vec::new(),
            theme: "dark".into(),
            workspaces: Vec::new(),
            active_workspace_uid: None,
        }
    }
}

pub struct AppState {
    pub layout: DataLayout,
    pub settings: Mutex<Settings>,
    /// collectionUid -> 已挂载集合
    pub collections: Mutex<HashMap<String, Collection>>,
    /// pathname -> collectionUid
    pub path_to_uid: Mutex<HashMap<String, String>>,
    /// 命令行传入的启动集合路径（在 renderer:ready 时回推给前端）
    pub startup_path: Mutex<Option<String>>,
    /// 前端偏好设置（原版 electron-store）
    pub preferences: Mutex<serde_json::Value>,
    /// 跨请求共享的 cookie jar
    /// 跨请求共享的 cookie jar（Arc 便于把只读 hook 传给 Runner）
    pub cookies: std::sync::Arc<Mutex<CookieJar>>,
    /// 集合 Runner 的取消标志
    pub runner_cancel: AtomicBool,
    /// 单请求的取消句柄（cancelTokenUid -> 发送端）。`send_http_request` 用
    /// `tokio::select!` 挂着这个 channel，取消时 drop 掉请求 future 即可中断连接。
    pub inflight_cancel: Mutex<HashMap<String, tokio::sync::oneshot::Sender<()>>>,
    /// 前端握手是否完成（`renderer:app-ready`）：未完成时收到关闭请求直接放行，
    /// 否则关闭确认走不完，窗口会关不掉
    pub ui_ready: AtomicBool,
    /// pathname -> 文件监听线程的存活标志
    pub watchers: Mutex<HashMap<String, std::sync::Arc<AtomicBool>>>,
    /// 活跃的 WebSocket 连接（requestId -> 连接）
    pub ws_hub: std::sync::Arc<crate::hubs::WsHub>,
    /// 活跃的 gRPC 调用（requestId -> 调用）
    pub grpc_hub: std::sync::Arc<crate::hubs::GrpcHub>,
    /// OAuth2 凭据缓存（按 collectionUid + credentialsId 复用 token）
    pub oauth2_store: Mutex<crate::oauth2_store::Store>,
}

impl AppState {
    pub fn init() -> anyhow::Result<Self> {
        let root = paths::data_dir();
        let layout = paths::layout(&root);
        std::fs::create_dir_all(&layout.root)?;
        // 瞬时请求只在运行期存在：上次异常退出残留的临时文件启动时清掉
        let _ = std::fs::remove_dir_all(layout.root.join("transient"));

        let settings = if layout.settings.is_file() {
            let raw = std::fs::read_to_string(&layout.settings)?;
            serde_json::from_str(&raw).unwrap_or_default()
        } else {
            Settings::default()
        };
        // 激活的工作区已不存在（目录被删/手动改过设置）时回到默认工作区
        let mut settings = settings;
        if let Some(uid) = settings.active_workspace_uid.clone() {
            if !settings.workspaces.iter().any(|w| w.uid == uid) {
                settings.active_workspace_uid = None;
            }
        }

        // 偏好：与前端默认值深合并，老版本缺字段也不会让 UI 读到 undefined
        let mut preferences = default_preferences();
        if layout.preferences.is_file() {
            if let Ok(raw) = std::fs::read_to_string(&layout.preferences) {
                if let Ok(saved) = serde_json::from_str::<serde_json::Value>(&raw) {
                    deep_merge(&mut preferences, &saved);
                }
            }
        }

        let cookies = std::fs::read_to_string(&layout.cookies)
            .map(|raw| CookieJar::from_json(&raw))
            .unwrap_or_default();
        let oauth2_store = crate::oauth2_store::Store::load(&layout.oauth2);
        let _ = std::fs::write(
            &layout.log,
            format!(
                "[bruno-rs] {} data_dir={}\n",
                chrono_stamp(),
                layout.root.display()
            ),
        );

        Ok(Self {
            layout,
            settings: Mutex::new(settings),
            collections: Mutex::new(HashMap::new()),
            path_to_uid: Mutex::new(HashMap::new()),
            startup_path: Mutex::new(None),
            preferences: Mutex::new(preferences),
            cookies: std::sync::Arc::new(Mutex::new(cookies)),
            runner_cancel: AtomicBool::new(false),
            inflight_cancel: Mutex::new(HashMap::new()),
            ui_ready: AtomicBool::new(false),
            watchers: Mutex::new(HashMap::new()),
            ws_hub: std::sync::Arc::new(crate::hubs::WsHub::new()),
            grpc_hub: std::sync::Arc::new(crate::hubs::GrpcHub::new()),
            oauth2_store: Mutex::new(oauth2_store),
        })
    }

    pub fn save_preferences(&self) {
        let prefs = self.preferences.lock().unwrap();
        let _ = std::fs::write(
            &self.layout.preferences,
            serde_json::to_string_pretty(&*prefs).unwrap_or_default(),
        );
    }

    pub fn save_oauth2(&self) {
        let store = self.oauth2_store.lock().unwrap();
        store.save(&self.layout.oauth2);
    }

    pub fn save_cookies(&self) {
        let jar = self.cookies.lock().unwrap();
        let _ = std::fs::write(&self.layout.cookies, jar.to_json());
    }

    /// 请求级参数：把偏好设置翻译成 `RequestOptions` 的默认值。
    ///
    /// `collection` 用来读集合级覆盖（`brunoConfig.proxy` / 客户端证书），
    /// 传 `None` 表示只按全局偏好（例如 Runner 之外的一次性探测）。
    pub fn request_defaults(&self, collection: Option<&serde_json::Value>) -> bruno_core::RequestOptions {
        let prefs = self.preferences.lock().unwrap();
        let request = prefs.get("request");
        let timeout = request
            .and_then(|r| r.get("timeout"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let verify = request
            .and_then(|r| r.get("sslVerification"))
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        bruno_core::RequestOptions {
            timeout_ms: if timeout > 0 { Some(timeout) } else { None },
            verify_tls: Some(verify),
            proxy: proxy_for(&prefs, collection),
            ca_pem: custom_ca_pem(request),
            keep_default_ca: keep_default_ca(request),
            client_certs: client_certs(&prefs, collection),
            ..Default::default()
        }
    }

    pub fn save_settings(&self) {
        let settings = self.settings.lock().unwrap();
        let _ = std::fs::write(
            &self.layout.settings,
            serde_json::to_string_pretty(&*settings).unwrap_or_default(),
        );
    }

    /// 每个集合专属的瞬时请求目录：`<data>/transient/<collection_uid>`。
    /// 放在数据目录里（不是集合目录），避免未保存的请求污染用户仓库。
    pub fn transient_dir_for(&self, collection_uid: &str) -> PathBuf {
        let safe: String = collection_uid
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.layout.root.join("transient").join(safe)
    }

    pub fn mount(&self, path: PathBuf) -> Result<Collection, String> {
        self.mount_with(path, true)
    }

    /// `remember=false` 用于 Scratch 集合：它不该出现在最近打开列表里
    pub fn mount_with(&self, path: PathBuf, remember: bool) -> Result<Collection, String> {
        let canonical = path
            .canonicalize()
            .map_err(|e| format!("路径无效：{e}"))?;
        // Windows 的 canonicalize 会加 `\\?\` 长路径前缀，前端按字符串比较路径会不匹配
        let canonical = strip_verbatim(canonical);
        let pathname = canonical.to_string_lossy().replace('\\', "/");
        // 已挂载则直接返回
        if let Some(uid) = self.path_to_uid.lock().unwrap().get(&pathname).cloned() {
            if let Some(collection) = self.collections.lock().unwrap().get(&uid) {
                return Ok(collection.clone());
            }
        }
        let collection = bruno_core::load_collection(&canonical)?;
        let uid = collection.uid.clone();
        self.collections
            .lock()
            .unwrap()
            .insert(uid.clone(), collection.clone());
        self.path_to_uid
            .lock()
            .unwrap()
            .insert(pathname.clone(), uid);
        if remember {
            self.remember(&pathname, &collection.name);
        }
        Ok(collection)
    }

    /// 把后端按路径生成的 uid 换成前端手里的 uid。
    ///
    /// Scratch 集合的 uid 由前端 `generateUidBasedOnHash` 算出，与后端 `stable_uid`
    /// 不同；不换的话 `main:collection-tree-loaded` 推过去的 collectionUid 前端不认，
    /// 新建的瞬时请求不会出现在树里（OPEN_REQUEST 任务会一直挂着）。
    pub fn adopt_uid(&self, old_uid: &str, new_uid: &str) {
        if old_uid == new_uid || new_uid.is_empty() {
            return;
        }
        // 先取出再插入：`if let Some(..) = self.collections.lock()...` 的临时守卫会活到
        // if 体结束，里面再取同一把锁就自死锁
        let removed = self.collections.lock().unwrap().remove(old_uid);
        if let Some(mut collection) = removed {
            collection.uid = new_uid.to_string();
            self.collections
                .lock()
                .unwrap()
                .insert(new_uid.to_string(), collection);
        }
        let mut map = self.path_to_uid.lock().unwrap();
        for uid in map.values_mut() {
            if uid == old_uid {
                *uid = new_uid.to_string();
            }
        }
    }

    /// 请求保存后同步内存索引（按前端传来的相对 pathname 找到所在集合）
    pub fn reload_request(&self, pathname: &str) {
        let normalized = pathname.replace('\\', "/");
        let mut collections = self.collections.lock().unwrap();
        for collection in collections.values_mut() {
            if collection.requests.contains_key(&normalized) {
                let _ = bruno_core::collection::reload_request(collection, &normalized);
                break;
            }
        }
    }

    /// 结构变化（增删改移）后整份重载集合并替换缓存。
    /// uid 按路径稳定生成，所以前端 mergeTreeItems 能保住草稿与已打开的标签页。
    pub fn reload_collection(&self, pathname: &str) -> Result<Collection, String> {
        let key = pathname.replace('\\', "/");
        let canonical = PathBuf::from(&key)
            .canonicalize()
            .map(|p| strip_verbatim(p))
            .unwrap_or_else(|_| PathBuf::from(&key));
        let uid = {
            let map = self.path_to_uid.lock().unwrap();
            map.get(&key)
                .cloned()
                .or_else(|| map.get(&canonical.to_string_lossy().replace('\\', "/")).cloned())
        };
        let mut fresh = bruno_core::load_collection(&canonical)?;
        let uid = uid.unwrap_or_else(|| fresh.uid.clone());
        fresh.uid = uid.clone();
        self.collections.lock().unwrap().insert(uid, fresh.clone());
        Ok(fresh)
    }

    /// 记入最近打开 + 当前激活工作区
    pub fn remember(&self, pathname: &str, name: &str) {
        let normalized = pathname.replace('\\', "/");
        {
            let mut settings = self.settings.lock().unwrap();
            if !settings.recent_collections.contains(&normalized) {
                settings.recent_collections.insert(0, normalized.clone());
                settings.recent_collections.truncate(20);
            }
            let entry = WorkspaceCollection {
                name: name.to_string(),
                path: normalized.clone(),
                remote: None,
            };
            match settings.active_workspace_uid.clone().as_deref() {
                // 只有默认工作区会自动收录「打开过的集合」；
                // 非默认工作区的集合由用户显式添加（add-collection-to-workspace），
                // 否则切换工作区后打开旧集合会把它们静默塞进新工作区。
                None | Some("") | Some(DEFAULT_WORKSPACE_UID) => {
                    if !settings
                        .workspace_collections
                        .iter()
                        .any(|c| c.path.eq_ignore_ascii_case(&normalized))
                    {
                        settings.workspace_collections.push(entry);
                    }
                }
                Some(_) => {}
            }
        }
        self.save_settings();
    }

    pub fn active_workspace_uid(&self) -> String {
        self.settings
            .lock()
            .unwrap()
            .active_workspace_uid
            .clone()
            .filter(|uid| !uid.is_empty())
            .unwrap_or_else(|| DEFAULT_WORKSPACE_UID.to_string())
    }

    pub fn set_active_workspace(&self, uid: &str) -> bool {
        let ok = {
            let mut settings = self.settings.lock().unwrap();
            let exists = uid == DEFAULT_WORKSPACE_UID
                || settings.workspaces.iter().any(|w| w.uid == uid);
            if exists {
                settings.active_workspace_uid = if uid == DEFAULT_WORKSPACE_UID {
                    None
                } else {
                    Some(uid.to_string())
                };
            }
            exists
        };
        if ok {
            self.save_settings();
        }
        ok
    }

    /// 所有工作区（默认工作区排第一），供 `renderer:load-workspaces` 使用
    pub fn workspace_entries(&self) -> Vec<serde_json::Value> {
        let settings = self.settings.lock().unwrap();
        let default_path = self.layout.root.to_string_lossy().replace('\\', "/");
        let mut list = vec![serde_json::json!({
            "uid": DEFAULT_WORKSPACE_UID,
            "name": "Bruno RS Workspace",
            "pathname": default_path,
            "type": "default",
            "collections": settings
                .workspace_collections
                .iter()
                .map(|c| collection_json(c))
                .collect::<Vec<_>>(),
        })];
        for ws in &settings.workspaces {
            list.push(serde_json::json!({
                "uid": ws.uid,
                "name": ws.name,
                "pathname": ws.path,
                "type": "workspace",
                "collections": ws.collections.iter().map(collection_json).collect::<Vec<_>>(),
            }));
        }
        list
    }

    /// 某个工作区的配置（前端 buildSidebarEntries 依赖 collections[].path）
    pub fn workspace_config_for(&self, uid: &str) -> serde_json::Value {
        let (mut config, path) = {
            let settings = self.settings.lock().unwrap();
            let default_path = self.layout.root.to_string_lossy().replace('\\', "/");
            let config = if uid == DEFAULT_WORKSPACE_UID {
                serde_json::json!({
                    "name": "Bruno RS Workspace",
                    "type": "default",
                    "pathname": default_path,
                    "collections": settings
                        .workspace_collections
                        .iter()
                        .map(collection_json)
                        .collect::<Vec<_>>(),
                })
            } else {
                match settings.workspaces.iter().find(|w| w.uid == uid) {
                    Some(ws) => serde_json::json!({
                        "name": ws.name,
                        "type": "workspace",
                        "pathname": ws.path,
                        "docs": ws.docs,
                        "collections": ws.collections.iter().map(collection_json).collect::<Vec<_>>(),
                    }),
                    None => serde_json::json!({
                        "name": "Bruno RS Workspace",
                        "type": "default",
                        "pathname": default_path,
                        "collections": [],
                    }),
                }
            };
            let path = config
                .get("pathname")
                .and_then(serde_json::Value::as_str)
                .unwrap_or(&default_path)
                .to_string();
            (config, path)
        };

        // `.env*` 文件列表随 workspace-opened 一起下发：前端工作台的
        // `workspaceOpenedEvent` 会把 config 展开进 Redux，避免异步事件早到被丢。
        let files = bruno_core::dotenv::list(Path::new(&path));
        config["dotEnvFiles"] = serde_json::Value::Array(files.clone());
        config["processEnvVariables"] = bruno_core::dotenv::process_env(&files);
        config
    }

    /// 当前激活工作区的配置
    #[allow(dead_code)]
    pub fn workspace_config(&self) -> serde_json::Value {
        let uid = self.active_workspace_uid();
        self.workspace_config_for(&uid)
    }

    pub fn workspace_by_uid(&self, uid: &str) -> Option<WorkspaceEntry> {
        self.settings
            .lock()
            .unwrap()
            .workspaces
            .iter()
            .find(|w| w.uid == uid)
            .cloned()
    }

    /// 工作区目录（默认工作区就是数据目录）
    pub fn workspace_pathname(&self, uid: &str) -> String {
        if uid == DEFAULT_WORKSPACE_UID {
            return self.layout.root.to_string_lossy().replace('\\', "/");
        }
        self.settings
            .lock()
            .unwrap()
            .workspaces
            .iter()
            .find(|w| w.uid == uid)
            .map(|w| w.path.clone())
            .unwrap_or_default()
    }

    /// 按目录路径反查工作区 uid（默认工作区的路径是数据目录）
    pub fn workspace_uid_by_path(&self, path: &str) -> Option<String> {        let normalized = path.replace('\\', "/");
        let default_path = self.layout.root.to_string_lossy().replace('\\', "/");
        if normalized.is_empty() || normalized.eq_ignore_ascii_case(&default_path) {
            return Some(DEFAULT_WORKSPACE_UID.to_string());
        }
        self.settings
            .lock()
            .unwrap()
            .workspaces
            .iter()
            .find(|w| w.path.eq_ignore_ascii_case(&normalized))
            .map(|w| w.uid.clone())
    }

    /// 按工作区路径取集合列表（默认工作区用设置里的列表）
    pub fn collections_for_workspace_path(&self, workspace_path: &str) -> Vec<WorkspaceCollection> {
        let normalized = workspace_path.replace('\\', "/");
        let settings = self.settings.lock().unwrap();
        let default_path = self.layout.root.to_string_lossy().replace('\\', "/");
        if normalized.eq_ignore_ascii_case(&default_path) {
            return settings.workspace_collections.clone();
        }
        settings
            .workspaces
            .iter()
            .find(|w| w.path.eq_ignore_ascii_case(&normalized))
            .map(|w| w.collections.clone())
            .unwrap_or_default()
    }

    /// 把集合加入指定路径的工作区
    pub fn add_collection_to(&self, workspace_path: &str, name: &str, path: &str) {
        let normalized_ws = workspace_path.replace('\\', "/");
        let normalized = path.replace('\\', "/");
        let mut touched: Option<WorkspaceEntry> = None;
        {
            let mut settings = self.settings.lock().unwrap();
            let default_path = self.layout.root.to_string_lossy().replace('\\', "/");
            if normalized_ws.is_empty() || normalized_ws.eq_ignore_ascii_case(&default_path) {
                if !settings
                    .workspace_collections
                    .iter()
                    .any(|c| c.path.eq_ignore_ascii_case(&normalized))
                {
                    settings.workspace_collections.push(WorkspaceCollection {
                        name: name.to_string(),
                        path: normalized.clone(),
                        remote: None,
                    });
                }
            } else if let Some(ws) = settings
                .workspaces
                .iter_mut()
                .find(|w| w.path.eq_ignore_ascii_case(&normalized_ws))
            {
                if !ws
                    .collections
                    .iter()
                    .any(|c| c.path.eq_ignore_ascii_case(&normalized))
                {
                    ws.collections.push(WorkspaceCollection {
                        name: name.to_string(),
                        path: normalized.clone(),
                        remote: None,
                    });
                }
                touched = Some(ws.clone());
            }
        }
        if let Some(ws) = touched {
            self.persist_workspace(&ws);
        }
        self.save_settings();
    }

    /// 该集合是否还属于某个工作区（移除后决定要不要卸载并停止监听）
    pub fn is_collection_in_any_workspace(&self, path: &str) -> bool {
        let normalized = path.replace('\\', "/");
        let settings = self.settings.lock().unwrap();
        settings
            .workspace_collections
            .iter()
            .any(|c| c.path.eq_ignore_ascii_case(&normalized))
            || settings
                .workspaces
                .iter()
                .any(|w| w.collections.iter().any(|c| c.path.eq_ignore_ascii_case(&normalized)))
    }

    /// 从指定路径的工作区移除集合
    pub fn remove_collection_from(&self, workspace_path: &str, path: &str) {
        let normalized_ws = workspace_path.replace('\\', "/");
        let normalized = path.replace('\\', "/");
        let mut touched: Option<WorkspaceEntry> = None;
        {
            let mut settings = self.settings.lock().unwrap();
            let default_path = self.layout.root.to_string_lossy().replace('\\', "/");
            if normalized_ws.is_empty() || normalized_ws.eq_ignore_ascii_case(&default_path) {
                settings
                    .workspace_collections
                    .retain(|c| !c.path.eq_ignore_ascii_case(&normalized));
            } else if let Some(ws) = settings
                .workspaces
                .iter_mut()
                .find(|w| w.path.eq_ignore_ascii_case(&normalized_ws))
            {
                ws.collections
                    .retain(|c| !c.path.eq_ignore_ascii_case(&normalized));
                touched = Some(ws.clone());
            }
        }
        if let Some(ws) = touched {
            self.persist_workspace(&ws);
        }
        self.save_settings();
    }

    /// 创建并注册一个工作区目录（写 workspace.yml），并切为当前工作区
    pub fn create_workspace(
        &self,
        name: &str,
        folder_name: &str,
        location: &str,
    ) -> Result<WorkspaceEntry, String> {
        let folder = if folder_name.trim().is_empty() {
            name.to_string()
        } else {
            folder_name.to_string()
        };
        let dir = std::path::Path::new(location).join(&folder);
        std::fs::create_dir_all(&dir).map_err(|e| format!("创建工作区目录失败：{e}"))?;
        let path = dir.to_string_lossy().replace('\\', "/");
        let uid = bruno_core::ops::stable_uid(&path);
        let entry = WorkspaceEntry {
            uid: uid.clone(),
            name: name.to_string(),
            path: path.clone(),
            collections: Vec::new(),
            docs: String::new(),
        };
        self.persist_workspace(&entry);
        {
            let mut settings = self.settings.lock().unwrap();
            settings.workspaces.retain(|w| w.uid != uid);
            settings.workspaces.push(entry.clone());
            settings.active_workspace_uid = Some(uid);
        }
        self.save_settings();
        Ok(entry)
    }

    /// 打开已有工作区目录：读 workspace.yml，没有就按目录名补一个
    pub fn register_workspace(&self, path: &str) -> Result<WorkspaceEntry, String> {
        let dir = std::path::Path::new(path);
        if !dir.is_dir() {
            return Err(format!("目录不存在：{path}"));
        }
        let normalized = dir
            .canonicalize()
            .map(|p| strip_verbatim(p))
            .unwrap_or_else(|_| dir.to_path_buf())
            .to_string_lossy()
            .replace('\\', "/");
        let (name, collections, docs) = read_workspace_yaml(dir).unwrap_or_else(|| {
            let fallback = dir
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "Workspace".into());
            (fallback, Vec::new(), String::new())
        });
        let uid = bruno_core::ops::stable_uid(&normalized);
        let entry = WorkspaceEntry {
            uid: uid.clone(),
            name,
            path: normalized,
            collections,
            docs,
        };
        {
            let mut settings = self.settings.lock().unwrap();
            settings.workspaces.retain(|w| w.uid != uid);
            settings.workspaces.push(entry.clone());
        }
        self.save_settings();
        Ok(entry)
    }

    pub fn rename_workspace(&self, uid: &str, name: &str) -> bool {
        let mut touched: Option<WorkspaceEntry> = None;
        {
            let mut settings = self.settings.lock().unwrap();
            if let Some(ws) = settings.workspaces.iter_mut().find(|w| w.uid == uid) {
                ws.name = name.to_string();
                touched = Some(ws.clone());
            }
        }
        if let Some(ws) = touched {
            self.persist_workspace(&ws);
            self.save_settings();
            true
        } else {
            false
        }
    }

    pub fn close_workspace(&self, uid: &str) {
        {
            let mut settings = self.settings.lock().unwrap();
            settings.workspaces.retain(|w| w.uid != uid);
            if settings.active_workspace_uid.as_deref() == Some(uid) {
                settings.active_workspace_uid = None;
            }
        }
        self.save_settings();
    }

    pub fn save_workspace_docs(&self, uid: &str, docs: &str) -> bool {
        let mut touched: Option<WorkspaceEntry> = None;
        {
            let mut settings = self.settings.lock().unwrap();
            if let Some(ws) = settings.workspaces.iter_mut().find(|w| w.uid == uid) {
                ws.docs = docs.to_string();
                touched = Some(ws.clone());
            }
        }
        match touched {
            Some(ws) => {
                self.persist_workspace(&ws);
                self.save_settings();
                true
            }
            None => false,
        }
    }

    /// 把工作区写回 `<dir>/workspace.yml`（默认工作区不落盘，避免和 settings 双份真相）
    fn persist_workspace(&self, entry: &WorkspaceEntry) {
        write_workspace_yaml(entry);
    }

    /// 连接/断开 Git 远端（只改工作区配置，不碰仓库本身）
    pub fn set_collection_remote(&self, pathname: &str, remote: Option<&str>) -> bool {
        let normalized = pathname.replace('\\', "/");
        let mut matched = false;
        let mut touched: Vec<WorkspaceEntry> = Vec::new();
        {
            let mut settings = self.settings.lock().unwrap();
            for collection in settings.workspace_collections.iter_mut() {
                if collection.path.eq_ignore_ascii_case(&normalized) {
                    collection.remote = remote.map(|r| r.to_string());
                    matched = true;
                }
            }
            for ws in settings.workspaces.iter_mut() {
                let mut hit = false;
                for collection in ws.collections.iter_mut() {
                    if collection.path.eq_ignore_ascii_case(&normalized) {
                        collection.remote = remote.map(|r| r.to_string());
                        matched = true;
                        hit = true;
                    }
                }
                if hit {
                    touched.push(ws.clone());
                }
            }
        }
        for ws in &touched {
            self.persist_workspace(ws);
        }
        if matched {
            self.save_settings();
        }
        matched
    }

    pub fn remove_from_workspace(&self, pathname: &str) {
        let normalized = pathname.replace('\\', "/");
        let mut touched: Vec<WorkspaceEntry> = Vec::new();
        {
            let mut settings = self.settings.lock().unwrap();
            settings
                .workspace_collections
                .retain(|c| !c.path.eq_ignore_ascii_case(&normalized));
            settings
                .recent_collections
                .retain(|c| !c.eq_ignore_ascii_case(&normalized));
            for ws in settings.workspaces.iter_mut() {
                let before = ws.collections.len();
                ws.collections
                    .retain(|c| !c.path.eq_ignore_ascii_case(&normalized));
                if ws.collections.len() != before {
                    touched.push(ws.clone());
                }
            }
        }
        for ws in &touched {
            self.persist_workspace(ws);
        }
        self.save_settings();
    }

    pub fn rename_in_workspace(&self, pathname: &str, new_name: &str) {
        let normalized = pathname.replace('\\', "/");
        let mut touched: Vec<WorkspaceEntry> = Vec::new();
        {
            let mut settings = self.settings.lock().unwrap();
            for collection in settings.workspace_collections.iter_mut() {
                if collection.path.eq_ignore_ascii_case(&normalized) {
                    collection.name = new_name.to_string();
                }
            }
            for ws in settings.workspaces.iter_mut() {
                let mut hit = false;
                for collection in ws.collections.iter_mut() {
                    if collection.path.eq_ignore_ascii_case(&normalized) {
                        collection.name = new_name.to_string();
                        hit = true;
                    }
                }
                if hit {
                    touched.push(ws.clone());
                }
            }
        }
        for ws in &touched {
            self.persist_workspace(ws);
        }
        self.save_settings();
    }
}

fn collection_json(collection: &WorkspaceCollection) -> serde_json::Value {
    let mut value = serde_json::json!({ "name": collection.name, "path": collection.path });
    if let Some(remote) = &collection.remote {
        value["remote"] = serde_json::json!(remote);
    }
    value
}

/// 读 `<dir>/workspace.yml`：返回 (name, collections, docs)
fn read_workspace_yaml(dir: &std::path::Path) -> Option<(String, Vec<WorkspaceCollection>, String)> {
    let file = dir.join("workspace.yml");
    let raw = std::fs::read_to_string(&file).ok()?;
    let doc: serde_yaml::Value = serde_yaml::from_str(&raw).ok()?;
    let name = doc
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("Workspace")
        .to_string();
    let docs = doc
        .get("docs")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let mut collections = Vec::new();
    if let Some(list) = doc.get("collections").and_then(|v| v.as_sequence()) {
        for item in list {
            let path = item.get("path").and_then(|v| v.as_str()).unwrap_or("");
            if path.is_empty() {
                continue;
            }
            let display = item
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            collections.push(WorkspaceCollection {
                name: display,
                path: path.replace('\\', "/"),
                remote: item
                    .get("remote")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string()),
            });
        }
    }
    Some((name, collections, docs))
}

fn write_workspace_yaml(entry: &WorkspaceEntry) {
    let dir = std::path::Path::new(&entry.path);
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let mut map = serde_yaml::Mapping::new();
    map.insert("name".into(), entry.name.clone().into());
    map.insert("type".into(), "workspace".into());
    let mut list = Vec::new();
    for collection in &entry.collections {
        let mut item = serde_yaml::Mapping::new();
        item.insert("name".into(), collection.name.clone().into());
        item.insert("path".into(), collection.path.clone().into());
        if let Some(remote) = &collection.remote {
            item.insert("remote".into(), remote.clone().into());
        }
        list.push(serde_yaml::Value::Mapping(item));
    }
    map.insert("collections".into(), serde_yaml::Value::Sequence(list));
    if !entry.docs.is_empty() {
        map.insert("docs".into(), entry.docs.clone().into());
    }
    if let Ok(body) = serde_yaml::to_string(&serde_yaml::Value::Mapping(map)) {
        let _ = std::fs::write(dir.join("workspace.yml"), body);
    }
}

/// 全局自定义 CA：`request.customCaCertificate = { enabled, filePath }`
fn custom_ca_pem(request: Option<&serde_json::Value>) -> Option<String> {
    let ca = request?.get("customCaCertificate")?;
    if ca.get("enabled").and_then(|v| v.as_bool()) != Some(true) {
        return None;
    }
    let path = ca.get("filePath").and_then(|v| v.as_str()).map(str::trim)?;
    if path.is_empty() {
        return None;
    }
    // 读不出来就当没配：真正的握手失败会在请求结果里报出来，比这里直接失败更直观
    std::fs::read_to_string(path).ok()
}

/// `request.keepDefaultCaCertificates = { enabled }`，缺省为 true
fn keep_default_ca(request: Option<&serde_json::Value>) -> Option<bool> {
    request?
        .get("keepDefaultCaCertificates")?
        .get("enabled")
        .and_then(|v| v.as_bool())
        .map(Some)?
}

/// 客户端证书：全局 `request.clientCertificates.certs` + 集合级 `brunoConfig.clientCertificates`
///
/// 集合级同 domain 覆盖全局。只支持 `type: 'cert'`（PEM 证书 + 私钥），
/// pfx/p12 需要额外解析，直接跳过而不是发一个半残的握手。
fn client_certs(
    prefs: &serde_json::Value,
    collection: Option<&serde_json::Value>,
) -> Vec<bruno_core::ClientCert> {
    let mut out: Vec<bruno_core::ClientCert> = Vec::new();

    let push_list = |list: Option<&serde_json::Value>, base: Option<&str>, out: &mut Vec<bruno_core::ClientCert>| {
        let Some(entries) = cert_list(list) else { return };
        for entry in entries {
            let Some(cert) = read_cert_entry(entry, base) else { continue };
            if let Some(slot) = out.iter_mut().find(|c| c.domain.eq_ignore_ascii_case(&cert.domain)) {
                *slot = cert;
            } else {
                out.push(cert);
            }
        }
    };

    push_list(
        prefs.pointer("/request/clientCertificates/certs"),
        None,
        &mut out,
    );

    if let Some(collection) = collection {
        let config = collection
            .pointer("/draft/brunoConfig")
            .or_else(|| collection.get("brunoConfig"));
        let base = collection.get("pathname").and_then(|v| v.as_str());
        push_list(
            config.and_then(|c| c.get("clientCertificates").and_then(|v| v.get("certs").or(Some(v)))),
            base,
            &mut out,
        );
    }
    out
}

/// `clientCertificates` 可能是 `{ certs: [...] }` 也可能是裸数组
fn cert_list(value: Option<&serde_json::Value>) -> Option<&Vec<serde_json::Value>> {
    match value? {
        serde_json::Value::Array(list) => Some(list),
        object => object.get("certs")?.as_array(),
    }
}

fn read_cert_entry(entry: &serde_json::Value, base: Option<&str>) -> Option<bruno_core::ClientCert> {
    let kind = entry.get("type").and_then(|v| v.as_str()).unwrap_or("cert");
    if kind != "cert" {
        return None;
    }
    let domain = entry.get("domain").and_then(|v| v.as_str()).map(str::trim)?;
    if domain.is_empty() {
        return None;
    }
    let cert_pem = read_text_file(entry.get("certFilePath")?, base)?;
    let key_pem = read_text_file(entry.get("keyFilePath")?, base)?;
    Some(bruno_core::ClientCert {
        domain: domain.to_string(),
        cert_pem,
        key_pem,
    })
}

/// 证书路径可能是相对集合目录的（原版把集合内的证书存成相对路径）
fn read_text_file(value: &serde_json::Value, base: Option<&str>) -> Option<String> {
    let raw = value.as_str().map(str::trim).filter(|s| !s.is_empty())?;
    let path = Path::new(raw);
    let full = if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.map(|b| Path::new(b).join(path)).unwrap_or_else(|| path.to_path_buf())
    };
    std::fs::read_to_string(full).ok()
}

/// 集合级代理的三种意图：用这份配置 / 显式关掉 / 继承全局
///
/// 集合级的 `brunoConfig.proxy` 是 `{ disabled, inherit, config }`：
/// `disabled` → Off（该集合不走代理，也不回落全局）、`inherit` → 走全局偏好、
/// 否则用 `config`。全局偏好又有两种形状（新面板 / 老 `{enabled}`），见 `global_proxy`。
enum ProxyChoice {
    Use(bruno_core::ProxyConfig),
    Off,
    Inherit,
}

fn proxy_for(
    prefs: &serde_json::Value,
    collection: Option<&serde_json::Value>,
) -> Option<bruno_core::ProxyConfig> {
    // 集合级优先：`disabled`（Off）/ `inherit`（Inherit）/ 自己那份配置
    if let Some(choice) = collection.and_then(collection_proxy_choice) {
        match choice {
            ProxyChoice::Use(config) => return Some(config),
            ProxyChoice::Off => return None,
            ProxyChoice::Inherit => {}
        }
    }
    global_proxy(prefs)
}

/// 集合级 `brunoConfig.proxy`：`{ disabled, inherit, config }`，三者组合决定走哪条路
fn collection_proxy_choice(collection: &serde_json::Value) -> Option<ProxyChoice> {
    // 集合设置先落 draft.brunoConfig，未保存时以草稿为准
    let config = collection
        .pointer("/draft/brunoConfig")
        .or_else(|| collection.get("brunoConfig"))?;
    let proxy = config.get("proxy")?;
    if proxy.get("disabled").and_then(|v| v.as_bool()) == Some(true) {
        return Some(ProxyChoice::Off);
    }
    if proxy.get("inherit").and_then(|v| v.as_bool()).unwrap_or(true) {
        return Some(ProxyChoice::Inherit);
    }
    let inner = proxy.get("config")?;
    // 选了 Custom 但没填 hostname：当作继承，避免把请求打到空地址
    match build_proxy_config(proxy, inner) {
        Some(config) => Some(ProxyChoice::Use(config)),
        None => Some(ProxyChoice::Inherit),
    }
}

fn global_proxy(prefs: &serde_json::Value) -> Option<bruno_core::ProxyConfig> {
    let proxy = prefs.get("proxy")?;

    // 新形状优先：老版本存下的 `{enabled}` 会残留在同一份文件里
    // （save_preferences 是深合并），有 source/disabled 就按新形状解释
    if proxy.get("source").is_some() || proxy.get("disabled").is_some() {
        if proxy.get("disabled").and_then(|v| v.as_bool()) == Some(true) {
            return None;
        }
        return match proxy.get("source").and_then(|v| v.as_str()).unwrap_or("manual") {
            "manual" => build_proxy_config(proxy.get("config")?, proxy.get("config")?),
            // inherit = 系统代理，reqwest 默认会读 HTTP(S)_PROXY 环境变量；pac 不支持
            _ => None,
        };
    }

    // 老形状 `{ enabled, protocol, host, port }`
    let enabled = proxy.get("enabled").and_then(|v| v.as_bool())?;
    if !enabled {
        return None;
    }
    build_proxy_config(proxy, proxy)
}

/// `outer` 只用来读 bypass（集合级放在 config 里，也有顶层写的），`inner` 是 host/port/auth
fn build_proxy_config(
    outer: &serde_json::Value,
    inner: &serde_json::Value,
) -> Option<bruno_core::ProxyConfig> {
    // 老形状的 hostname 叫 host
    let host = inner
        .get("hostname")
        .or_else(|| inner.get("host"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let protocol = inner
        .get("protocol")
        .and_then(|v| v.as_str())
        .unwrap_or("http");
    // 端口可能是数字、字符串或空
    let port = inner
        .get("port")
        .and_then(|v| match v {
            serde_json::Value::Number(n) => n.as_u64(),
            serde_json::Value::String(s) => s.trim().parse::<u64>().ok(),
            _ => None,
        })
        .filter(|p| *p > 0 && *p <= 65535);
    let url = match port {
        Some(port) => format!("{protocol}://{host}:{port}"),
        None => format!("{protocol}://{host}"),
    };
    let bypass = inner
        .get("bypassProxy")
        .or_else(|| outer.get("bypassProxy"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let auth = inner.get("auth");
    let auth_enabled = auth
        .and_then(|a| a.get("disabled"))
        .and_then(|v| v.as_bool())
        .map(|disabled| !disabled)
        .unwrap_or(false);
    let (username, password) = if auth_enabled {
        (
            auth.and_then(|a| a.get("username"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            auth.and_then(|a| a.get("password"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
        )
    } else {
        (None, None)
    };
    Some(bruno_core::ProxyConfig { url, bypass, username, password })
}

/// 前端 `app.js` 的 initialPreferences 快照。
/// 前端收到 `main:load-preferences` 后是整体替换 `state.preferences`，
/// 所以后端必须给完整对象，不能只给增量。
pub fn default_preferences() -> serde_json::Value {
    serde_json::json!({
        "request": {
            "sslVerification": true,
            "customCaCertificate": { "enabled": false, "filePath": null },
            "keepDefaultCaCertificates": { "enabled": true },
            "timeout": 0,
            "oauth2": { "useSystemBrowser": false },
            "clientCertificates": { "certs": [] }
        },
        "font": { "codeFont": "default" },
        "general": { "defaultLocation": "" },
        "onboarding": { "hasLaunchedBefore": false, "hasSeenWelcomeModal": true, "lastSeenVersion": null },
        "autoSave": { "enabled": false, "interval": 1000 },
        "cache": { "sslSession": { "enabled": false } },
        "ai": {
            "enabled": false,
            "providers": {
                "openai": { "enabled": false },
                "anthropic": { "enabled": false },
                "github-copilot": { "enabled": false }
            },
            "models": {},
            "defaultModel": "",
            "autocomplete": { "enabled": true, "model": "", "triggerMode": "debounced" },
            "security": {
                "redactHeaders": true,
                "redactBody": true,
                "redactVariables": true,
                "redactResponse": true,
                "customRedactedHeaders": [],
                "customRedactedVariables": []
            }
        },
        // 形状必须与前端 Preferences/ProxySettings 的 formik 初值一致：
        // { disabled, source: manual|pac|inherit, pac:{source}, config:{...} }
        "proxy": {
            "disabled": true,
            "source": "manual",
            "pac": { "source": "" },
            "config": {
                "protocol": "http",
                "hostname": "",
                "port": 8080,
                "auth": { "disabled": true, "username": "", "password": "" },
                "bypassProxy": ""
            }
        },
        "display": { "theme": "dark" }
    })
}

/// 递归合并：saved 覆盖 base；对象逐层合并，数组整体替换
pub fn deep_merge(base: &mut serde_json::Value, saved: &serde_json::Value) {
    match (base, saved) {
        (serde_json::Value::Object(base_map), serde_json::Value::Object(saved_map)) => {
            for (k, v) in saved_map {
                match base_map.get_mut(k) {
                    Some(existing) => deep_merge(existing, v),
                    None => {
                        base_map.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (base_slot, saved_value) => *base_slot = saved_value.clone(),
    }
}

/// Windows：去掉 canonicalize 产生的 `\\?\` / `\\?\UNC\` 前缀
fn strip_verbatim(path: PathBuf) -> PathBuf {
    let raw = path.to_string_lossy().to_string();
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        if let Some(unc) = rest.strip_prefix(r"UNC\") {
            return PathBuf::from(format!(r"\\{unc}"));
        }
        return PathBuf::from(rest.to_string());
    }
    path
}

fn chrono_stamp() -> String {    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs().to_string())
        .unwrap_or_else(|_| "0".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn proxy_prefs_new_shape_manual() {
        let prefs = json!({
            "proxy": {
                "disabled": false,
                "source": "manual",
                "config": {
                    "protocol": "http",
                    "hostname": "127.0.0.1",
                    "port": 7890,
                    "auth": { "disabled": false, "username": "u", "password": "p" },
                    "bypassProxy": "localhost, .corp.example"
                }
            }
        });
        let config = proxy_for(&prefs, None).expect("manual 代理应生效");
        assert_eq!(config.url, "http://127.0.0.1:7890");
        assert_eq!(config.bypass.as_deref(), Some("localhost, .corp.example"));
        assert_eq!(config.username.as_deref(), Some("u"));
        assert_eq!(config.password.as_deref(), Some("p"));
    }

    #[test]
    fn proxy_prefs_off_and_inherit() {
        let off = json!({ "proxy": { "disabled": true, "source": "manual" } });
        assert!(proxy_for(&off, None).is_none());
        // inherit 交给 reqwest 读环境变量；pac 不支持
        let inherit = json!({ "proxy": { "disabled": false, "source": "inherit" } });
        assert!(proxy_for(&inherit, None).is_none());
        let pac = json!({ "proxy": { "disabled": false, "source": "pac" } });
        assert!(proxy_for(&pac, None).is_none());
    }

    #[test]
    fn proxy_prefs_legacy_shape() {
        let prefs = json!({ "proxy": { "enabled": true, "protocol": "socks5", "host": "10.0.0.1", "port": 1080 } });
        let config = proxy_for(&prefs, None).expect("老形状仍要能用");
        assert_eq!(config.url, "socks5://10.0.0.1:1080");
    }

    #[test]
    fn proxy_collection_override_wins_unless_inherit() {
        let prefs = json!({
            "proxy": { "disabled": false, "source": "manual",
                "config": { "protocol": "http", "hostname": "global.proxy", "port": 8080 } }
        });
        let inherit = json!({ "brunoConfig": { "proxy": { "inherit": true } } });
        assert_eq!(proxy_for(&prefs, Some(&inherit)).unwrap().url, "http://global.proxy:8080");

        let override_cfg = json!({ "brunoConfig": { "proxy": {
            "inherit": false,
            "config": { "protocol": "http", "hostname": "coll.proxy", "port": "9000",
                        "auth": { "username": "", "password": "" }, "bypassProxy": "127.0.0.1" }
        } } });
        let config = proxy_for(&prefs, Some(&override_cfg)).expect("集合级代理应覆盖全局");
        assert_eq!(config.url, "http://coll.proxy:9000");
        assert_eq!(config.bypass.as_deref(), Some("127.0.0.1"));

        // 草稿优先于已保存的配置
        let draft = json!({
            "brunoConfig": { "proxy": { "inherit": false,
                "config": { "hostname": "saved.proxy", "port": 1111 } } },
            "draft": { "brunoConfig": { "proxy": { "inherit": false,
                "config": { "hostname": "draft.proxy", "port": 2222 } } } }
        });
        assert_eq!(proxy_for(&prefs, Some(&draft)).unwrap().url, "http://draft.proxy:2222");
    }

    #[test]
    fn proxy_collection_off_does_not_fall_back_to_global() {
        let prefs = json!({
            "proxy": { "disabled": false, "source": "manual",
                "config": { "protocol": "http", "hostname": "global.proxy", "port": 8080 } }
        });
        let off = json!({ "brunoConfig": { "proxy": { "disabled": true, "inherit": false } } });
        assert!(proxy_for(&prefs, Some(&off)).is_none(), "集合选 Off 时不能打全局代理");

        // 选了 Custom 但没填地址：当作继承，不要生成空地址
        let empty = json!({ "brunoConfig": { "proxy": { "inherit": false, "config": { "hostname": "", "port": 0 } } } });
        assert_eq!(proxy_for(&prefs, Some(&empty)).unwrap().url, "http://global.proxy:8080");
    }

    #[test]
    fn client_certs_merge_global_and_collection() {
        let dir = std::env::temp_dir().join("brs-state-certs");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("g.pem"), "GLOBAL-CERT").unwrap();
        std::fs::write(dir.join("g.key"), "GLOBAL-KEY").unwrap();
        std::fs::write(dir.join("c.pem"), "COLL-CERT").unwrap();
        std::fs::write(dir.join("c.key"), "COLL-KEY").unwrap();

        let prefs = json!({ "request": { "clientCertificates": { "certs": [
            { "domain": "api.example.com", "type": "cert",
              "certFilePath": dir.join("g.pem").to_string_lossy(), "keyFilePath": dir.join("g.key").to_string_lossy() },
            { "domain": "pfx.example.com", "type": "pfx", "pfxFilePath": "x.p12" }
        ] } } });
        // 集合级用相对路径 + 同 domain 覆盖
        let collection = json!({
            "pathname": dir.to_string_lossy().replace('\\', "/"),
            "brunoConfig": { "clientCertificates": { "enabled": true, "certs": [
                { "domain": "API.example.com", "type": "cert", "certFilePath": "c.pem", "keyFilePath": "c.key" }
            ] } }
        });
        let certs = client_certs(&prefs, Some(&collection));
        assert_eq!(certs.len(), 1, "pfx 应被跳过：{certs:?}");
        assert_eq!(certs[0].cert_pem, "COLL-CERT");
        assert_eq!(certs[0].key_pem, "COLL-KEY");
    }

    #[test]
    fn custom_ca_and_keep_default_round_trip() {
        let dir = std::env::temp_dir().join("brs-state-ca");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ca = dir.join("ca.pem");
        std::fs::write(&ca, "CA-PEM").unwrap();

        let request = json!({
            "customCaCertificate": { "enabled": true, "filePath": ca.to_string_lossy() },
            "keepDefaultCaCertificates": { "enabled": false }
        });
        assert_eq!(custom_ca_pem(Some(&request)).as_deref(), Some("CA-PEM"));
        assert_eq!(keep_default_ca(Some(&request)), Some(false));

        let off = json!({ "customCaCertificate": { "enabled": false, "filePath": ca.to_string_lossy() } });
        assert!(custom_ca_pem(Some(&off)).is_none());
        assert!(keep_default_ca(Some(&json!({}))).is_none());
    }
}
