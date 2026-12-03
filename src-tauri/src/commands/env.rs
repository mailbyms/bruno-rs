//! 环境变量命令：集合环境 / 工作区环境 / 全局环境。
//!
//! 集合环境写入 `<collection>/environments/*.yml`，工作区环境写入
//! `<workspace>/environments/*.yml`（原版 Bruno 2.0 的布局），全局环境落在数据目录的
//! `global-environments.json`。

use crate::commands::emit_tree;
use crate::state::AppState;
use bruno_core::envs;
use bruno_core::ops;
use serde_json::{json, Value as J};
use tauri::{Emitter, State};

fn resolve_workspace_path(state: &State<'_, AppState>, provided: Option<String>) -> String {
    provided
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| state.layout.root.to_string_lossy().to_string())
}

fn reload_env_collection(app: &tauri::AppHandle, state: &AppState, pathname: &str) {
    if let Ok(fresh) = state.reload_collection(pathname) {
        emit_tree(app, &fresh, pathname);
    }
}

// ============================================================================
// 集合环境
// ============================================================================

#[tauri::command]
pub fn create_environment(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    collection_pathname: String,
    name: String,
    variables: Option<J>,
    color: Option<String>,
    inherited_environment_name: Option<String>,
) -> Result<J, String> {
    let env = envs::create(
        &collection_pathname,
        &name,
        variables.as_ref(),
        color.as_deref(),
        inherited_environment_name.as_deref(),
    )?;
    reload_env_collection(&app, &state, &collection_pathname);
    Ok(env)
}

#[tauri::command]
pub fn save_environment(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    collection_pathname: String,
    environment: J,
) -> Result<J, String> {
    let env = envs::save(&collection_pathname, &environment)?;
    reload_env_collection(&app, &state, &collection_pathname);
    Ok(env)
}

#[tauri::command]
pub fn delete_environment(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    collection_pathname: String,
    environment_name: String,
) -> Result<(), String> {
    envs::delete(&collection_pathname, &environment_name)?;
    reload_env_collection(&app, &state, &collection_pathname);
    Ok(())
}

#[tauri::command]
pub fn rename_environment(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    collection_pathname: String,
    old_name: String,
    new_name: String,
) -> Result<J, String> {
    let env = envs::rename(&collection_pathname, &old_name, &new_name)?;
    reload_env_collection(&app, &state, &collection_pathname);
    Ok(env)
}

#[tauri::command]
pub fn update_environment_color(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    collection_pathname: String,
    environment_name: String,
    color: String,
) -> Result<J, String> {
    let env = envs::update_color(&collection_pathname, &environment_name, &color)?;
    reload_env_collection(&app, &state, &collection_pathname);
    Ok(env)
}

#[tauri::command]
pub fn save_environment_extends(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    collection_pathname: String,
    environment_name: String,
    inherited_environment_name: Option<String>,
) -> Result<J, String> {
    let env = envs::save_extends(
        &collection_pathname,
        &environment_name,
        inherited_environment_name.as_deref().unwrap_or(""),
    )?;
    reload_env_collection(&app, &state, &collection_pathname);
    Ok(env)
}

// ============================================================================
// 工作区环境
// ============================================================================

#[tauri::command]
pub fn load_workspace_environments(state: State<'_, AppState>, workspace_path: Option<String>) -> Vec<J> {
    let base = resolve_workspace_path(&state, workspace_path);
    envs::list(&base)
}

#[tauri::command]
pub fn create_workspace_environment(
    state: State<'_, AppState>,
    workspace_path: Option<String>,
    environment_name: String,
) -> Result<J, String> {
    let base = resolve_workspace_path(&state, workspace_path);
    envs::create(&base, &environment_name, None, None, None)
}

#[tauri::command]
pub fn update_workspace_environment(
    state: State<'_, AppState>,
    workspace_path: Option<String>,
    environment_uid: String,
    environment_data: J,
) -> Result<J, String> {
    let base = resolve_workspace_path(&state, workspace_path);
    envs::save_by_uid(&base, &environment_uid, &environment_data)
}

#[tauri::command]
pub fn rename_workspace_environment(
    state: State<'_, AppState>,
    workspace_path: Option<String>,
    environment_uid: String,
    new_name: String,
) -> Result<J, String> {
    let base = resolve_workspace_path(&state, workspace_path);
    envs::rename_by_uid(&base, &environment_uid, &new_name)
}

#[tauri::command]
pub fn delete_workspace_environment(
    state: State<'_, AppState>,
    workspace_path: Option<String>,
    environment_uid: String,
) -> Result<(), String> {
    let base = resolve_workspace_path(&state, workspace_path);
    envs::delete_by_uid(&base, &environment_uid)
}

#[tauri::command]
pub fn copy_workspace_environment(
    state: State<'_, AppState>,
    workspace_path: Option<String>,
    environment_uid: String,
    new_name: String,
) -> Result<J, String> {
    let base = resolve_workspace_path(&state, workspace_path);
    envs::copy_by_uid(&base, &environment_uid, &new_name)
}

#[tauri::command]
pub async fn export_workspace(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    workspace_path: Option<String>,
    workspace_name: String,
    target_path: Option<String>,
) -> Result<J, String> {
    use tauri_plugin_dialog::DialogExt;
    let base = resolve_workspace_path(&state, workspace_path);
    let target = match target_path.filter(|p| !p.is_empty()) {
        // 回归脚本用：跳过系统保存对话框
        Some(path) => path,
        None => {
            let (tx, rx) = tokio::sync::oneshot::channel();
            let default_name = format!("{}.zip", ops::sanitize_file_name(&workspace_name));
            app.dialog()
                .file()
                .set_file_name(&default_name)
                .add_filter("Zip", &["zip"])
                .save_file(move |path| {
                    let _ = tx.send(path.map(|p| p.into_path().map(|x| x.to_string_lossy().to_string()).unwrap_or_default()));
                });
            let picked = rx.await.map_err(|e| e.to_string())?;
            let Some(picked) = picked else {
                return Ok(json!({ "success": false, "cancelled": true }));
            };
            picked
        }
    };

    // 登记在工作区目录之外的集合要单独挂进来，否则导出的 zip 里只有 workspace.yml
    let base_path = ops::to_path(&base);
    let extras: Vec<(String, std::path::PathBuf)> = {
        let settings = state.settings.lock().unwrap();
        settings
            .workspace_collections
            .iter()
            .filter_map(|entry| {
                let dir = ops::to_path(&entry.path);
                if !dir.is_dir() || dir.starts_with(&base_path) {
                    return None;
                }
                let name = if entry.name.trim().is_empty() {
                    dir.file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("collection")
                        .to_string()
                } else {
                    entry.name.clone()
                };
                Some((format!("collections/{}", ops::sanitize_file_name(&name)), dir))
            })
            .collect()
    };

    ops::export_zip_with_extras(&base_path, &ops::to_path(&target), &extras)?;
    Ok(json!({ "success": true, "path": target, "externalCollections": extras.len() }))
}

// ============================================================================
// 全局环境
// ============================================================================

fn global_store(state: &AppState) -> std::path::PathBuf {
    state.layout.global_environments.clone()
}

#[tauri::command]
pub fn get_global_environments(state: State<'_, AppState>) -> J {
    let value = envs::load_global(&global_store(&state));
    let active = value.get("activeUid").cloned().unwrap_or(J::Null);
    json!({
        "globalEnvironments": value.get("environments").cloned().unwrap_or_else(|| json!([])),
        "activeGlobalEnvironmentUid": active,
    })
}

#[tauri::command]
pub fn create_global_environment(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    payload: J,
) -> Result<J, String> {
    let env = envs::global_upsert(&global_store(&state), &payload)?;
    let _ = app.emit("main:load-global-environments", get_global_environments(state));
    Ok(env)
}

#[tauri::command]
pub fn save_global_environment(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    payload: J,
) -> Result<J, String> {
    let env = envs::global_upsert(&global_store(&state), &payload)?;
    let _ = app.emit("main:load-global-environments", get_global_environments(state));
    Ok(env)
}

#[tauri::command]
pub fn delete_global_environment(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    environment_uid: String,
) -> Result<(), String> {
    envs::global_delete(&global_store(&state), &environment_uid)?;
    let _ = app.emit("main:load-global-environments", get_global_environments(state));
    Ok(())
}

#[tauri::command]
pub fn rename_global_environment(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    environment_uid: String,
    new_name: String,
) -> Result<J, String> {
    let mut payload = json!({ "uid": environment_uid, "name": new_name });
    {
        let current = envs::load_global(&global_store(&state));
        if let Some(list) = current.get("environments").and_then(|v| v.as_array()) {
            if let Some(env) = list
                .iter()
                .find(|e| e.get("uid").and_then(|v| v.as_str()) == Some(environment_uid.as_str()))
            {
                payload = env.clone();
                payload["name"] = json!(new_name);
            }
        }
    }
    let env = envs::global_upsert(&global_store(&state), &payload)?;
    let _ = app.emit("main:load-global-environments", get_global_environments(state));
    Ok(env)
}

#[tauri::command]
pub fn select_global_environment(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    environment_uid: Option<String>,
) -> Result<(), String> {
    envs::global_select(&global_store(&state), environment_uid.as_deref())?;
    let _ = app.emit("main:load-global-environments", get_global_environments(state));
    Ok(())
}

#[tauri::command]
pub fn save_global_environment_extends(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    environment_uid: String,
    extends: Option<String>,
    _workspace_uid: Option<String>,
    _workspace_path: Option<String>,
) -> Result<J, String> {
    let payload = json!({ "environmentUid": environment_uid, "extends": extends });
    let env = envs::global_upsert(&global_store(&state), &payload)?;
    let _ = app.emit("main:load-global-environments", get_global_environments(state));
    Ok(env)
}

#[tauri::command]
pub fn update_global_environment_color(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    environment_uid: String,
    color: Option<String>,
    _workspace_uid: Option<String>,
    _workspace_path: Option<String>,
) -> Result<J, String> {
    let payload = json!({ "environmentUid": environment_uid, "color": color });
    let env = envs::global_upsert(&global_store(&state), &payload)?;
    let _ = app.emit("main:load-global-environments", get_global_environments(state));
    Ok(env)
}

// ============================================================================
// `.env` 文件（集合级 / 工作区级）
// ============================================================================

fn dotenv_collection_uid(state: &AppState, pathname: &str) -> String {
    let key = pathname.replace('\\', "/");
    state
        .path_to_uid
        .lock()
        .unwrap()
        .get(&key)
        .cloned()
        .unwrap_or_else(|| ops::stable_uid(&key))
}

fn dotenv_workspace_uid(state: &AppState, pathname: &str) -> String {
    state
        .workspace_uid_by_path(pathname)
        .unwrap_or_else(|| crate::state::DEFAULT_WORKSPACE_UID.to_string())
}

/// 每次增删 / 保存后回推文件列表，让 UI 的变量表、raw 视图与 process.env 同时更新。
fn emit_dotenv_update(
    app: &tauri::AppHandle,
    dir: &std::path::Path,
    scope: &str,
    uid: &str,
) {
    let files = bruno_core::dotenv::list(dir);
    let process_env = bruno_core::dotenv::process_env(&files);
    for file in files {
        let mut payload = file;
        if let Some(map) = payload.as_object_mut() {
            map.insert("type".into(), json!(scope));
            map.insert(
                if scope == "workspace" {
                    "workspaceUid".into()
                } else {
                    "collectionUid".into()
                },
                json!(uid),
            );
            map.insert("processEnvVariables".into(), process_env.clone());
        }
        let _ = app.emit("main:dotenv-file-update", payload);
    }
    // 删掉最后一个 .env 时也要把 process.env 清空：dotenv-file-update 没有文件可发。
    if scope == "workspace" {
        let _ = app.emit(
            "main:workspace-dotenv-update",
            json!({ "workspaceUid": uid, "processEnvVariables": process_env }),
        );
    } else {
        let _ = app.emit(
            "main:process-env-update",
            json!({ "collectionUid": uid, "processEnvVariables": process_env }),
        );
    }
}

/// 删除要单独推一条 `exists: false`，否则前端 `setDotEnvVariables` 不知道要从列表里移除。
fn emit_dotenv_deleted(
    app: &tauri::AppHandle,
    dir: &std::path::Path,
    scope: &str,
    uid: &str,
    filename: &str,
) {
    let process_env = bruno_core::dotenv::process_env(&bruno_core::dotenv::list(dir));
    let mut payload = json!({
        "type": scope,
        "filename": filename,
        "variables": [],
        "exists": false,
        "processEnvVariables": process_env
    });
    if let Some(map) = payload.as_object_mut() {
        map.insert(
            if scope == "workspace" {
                "workspaceUid".into()
            } else {
                "collectionUid".into()
            },
            json!(uid),
        );
    }
    let _ = app.emit("main:dotenv-file-update", payload);
}

#[tauri::command]
pub fn save_dotenv_variables(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    collection_pathname: String,
    variables: J,
    filename: String,
) -> Result<(), String> {
    let raw = bruno_core::dotenv::serialize(variables.as_array().map(Vec::as_slice).unwrap_or(&[]));
    bruno_core::dotenv::write(std::path::Path::new(&collection_pathname), &filename, &raw)?;
    let uid = dotenv_collection_uid(&state, &collection_pathname);
    emit_dotenv_update(
        &app,
        std::path::Path::new(&collection_pathname),
        "collection",
        &uid,
    );
    Ok(())
}

#[tauri::command]
pub fn save_dotenv_raw(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    collection_pathname: String,
    content: String,
    filename: String,
) -> Result<(), String> {
    bruno_core::dotenv::write(std::path::Path::new(&collection_pathname), &filename, &content)?;
    let uid = dotenv_collection_uid(&state, &collection_pathname);
    emit_dotenv_update(
        &app,
        std::path::Path::new(&collection_pathname),
        "collection",
        &uid,
    );
    Ok(())
}

#[tauri::command]
pub fn create_dotenv_file(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    collection_pathname: String,
    filename: String,
) -> Result<(), String> {
    bruno_core::dotenv::create(std::path::Path::new(&collection_pathname), &filename)?;
    let uid = dotenv_collection_uid(&state, &collection_pathname);
    emit_dotenv_update(
        &app,
        std::path::Path::new(&collection_pathname),
        "collection",
        &uid,
    );
    Ok(())
}

#[tauri::command]
pub fn delete_dotenv_file(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    collection_pathname: String,
    filename: String,
) -> Result<(), String> {
    bruno_core::dotenv::delete(std::path::Path::new(&collection_pathname), &filename)?;
    let uid = dotenv_collection_uid(&state, &collection_pathname);
    emit_dotenv_deleted(
        &app,
        std::path::Path::new(&collection_pathname),
        "collection",
        &uid,
        &filename,
    );
    emit_dotenv_update(
        &app,
        std::path::Path::new(&collection_pathname),
        "collection",
        &uid,
    );
    Ok(())
}

#[tauri::command]
pub fn save_workspace_dotenv_variables(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    workspace_path: String,
    variables: J,
    filename: String,
) -> Result<(), String> {
    let raw = bruno_core::dotenv::serialize(variables.as_array().map(Vec::as_slice).unwrap_or(&[]));
    bruno_core::dotenv::write(std::path::Path::new(&workspace_path), &filename, &raw)?;
    let uid = dotenv_workspace_uid(&state, &workspace_path);
    emit_dotenv_update(
        &app,
        std::path::Path::new(&workspace_path),
        "workspace",
        &uid,
    );
    Ok(())
}

#[tauri::command]
pub fn save_workspace_dotenv_raw(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    workspace_path: String,
    content: String,
    filename: String,
) -> Result<(), String> {
    bruno_core::dotenv::write(std::path::Path::new(&workspace_path), &filename, &content)?;
    let uid = dotenv_workspace_uid(&state, &workspace_path);
    emit_dotenv_update(
        &app,
        std::path::Path::new(&workspace_path),
        "workspace",
        &uid,
    );
    Ok(())
}

#[tauri::command]
pub fn create_workspace_dotenv_file(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    workspace_path: String,
    filename: String,
) -> Result<(), String> {
    bruno_core::dotenv::create(std::path::Path::new(&workspace_path), &filename)?;
    let uid = dotenv_workspace_uid(&state, &workspace_path);
    emit_dotenv_update(
        &app,
        std::path::Path::new(&workspace_path),
        "workspace",
        &uid,
    );
    Ok(())
}

#[tauri::command]
pub fn delete_workspace_dotenv_file(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    workspace_path: String,
    filename: String,
) -> Result<(), String> {
    bruno_core::dotenv::delete(std::path::Path::new(&workspace_path), &filename)?;
    let uid = dotenv_workspace_uid(&state, &workspace_path);
    emit_dotenv_deleted(
        &app,
        std::path::Path::new(&workspace_path),
        "workspace",
        &uid,
        &filename,
    );
    emit_dotenv_update(
        &app,
        std::path::Path::new(&workspace_path),
        "workspace",
        &uid,
    );
    Ok(())
}
