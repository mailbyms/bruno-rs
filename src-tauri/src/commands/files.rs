//! 文件落盘类命令：响应另存为文件、瞬时请求另存到集合、请求文本转 JSON。
//!
//! 这三个通道在原版里都属于「看起来成功、其实没保存」的静默失败点：
//! - `renderer:save-response-to-file`：响应面板的下载按钮与大响应提示都调它
//! - `renderer:save-transient-request`：瞬时请求（Scratch 集合里未保存的请求）
//!   另存到正式集合
//! - `renderer:convert-to-json`：文件模式（原文编辑）保存前把文本解析回 item 做校验

use crate::commands::emit_tree;
use crate::state::AppState;
use bruno_core::ops;
use serde_json::{json, Value as J};
use std::path::{Path, PathBuf};
use tauri::State;

/// 重新装载集合并推送树（目标集合没打开时静默跳过）
fn reload_and_emit(app: &tauri::AppHandle, state: &AppState, collection_pathname: &str) {
    if let Ok(fresh) = state.reload_collection(collection_pathname) {
        emit_tree(app, &fresh, collection_pathname);
    }
}

/// MIME → 扩展名（原版用 mime 包，这里只覆盖常见响应类型，其余落到 txt）
fn extension_for_content_type(content_type: &str) -> &'static str {
    let base = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match base.as_str() {
        "application/json" | "application/ld+json" => "json",
        "text/xml" | "application/xml" => "xml",
        "text/html" | "application/xhtml+xml" => "html",
        "text/yaml" | "application/x-yaml" | "application/yaml" => "yml",
        "text/csv" => "csv",
        "text/plain" => "txt",
        "text/markdown" => "md",
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "application/pdf" => "pdf",
        "application/zip" => "zip",
        "application/gzip" => "gz",
        "application/octet-stream" => "bin",
        "audio/mpeg" => "mp3",
        "video/mp4" => "mp4",
        _ => "txt",
    }
}

/// `Content-Disposition` 里取文件名（支持 `filename*=UTF-8''x` 与 `filename="x"`）
fn file_name_from_content_disposition(value: &str) -> Option<String> {
    let pick = |key: &str| -> Option<String> {
        let idx = value.find(key)?;
        let rest = &value[idx + key.len()..];
        let rest = rest.trim_start_matches('=').trim_start();
        if let Some(stripped) = rest.strip_prefix('"') {
            return stripped.split('"').next().map(|s| s.to_string());
        }
        let end = rest.find([';', ' ']).unwrap_or(rest.len());
        Some(rest[..end].to_string())
    };
    let raw = pick("filename*").or_else(|| pick("filename"))?;
    // filename*=UTF-8''%E6%8A%A5%E5%91%8A.pdf
    let raw = match raw.split_once("''") {
        Some((_charset, encoded)) => percent_encoding::percent_decode_str(encoded)
            .decode_utf8_lossy()
            .to_string(),
        None => raw,
    };
    let name = raw.rsplit(['/', '\\']).next().unwrap_or("").trim().to_string();
    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

/// URL 最后一段（必须带扩展名；`http://host` 这种没有路径的返回 None）
fn file_name_from_url(url: &str) -> Option<String> {
    let path = url.split(['?', '#']).next().unwrap_or("");
    let last = path.trim_end_matches('/').rsplit('/').next()?;
    if last.is_empty() || !last.contains('.') {
        return None;
    }
    if path.matches('/').count() <= 2 {
        return None;
    }
    Some(
        percent_encoding::percent_decode_str(last)
            .decode_utf8_lossy()
            .to_string(),
    )
}

/// 响应另存为文件（原版 `renderer:save-response-to-file`）。
/// `targetPath` 供回归脚本直接给路径，跳过系统保存对话框。
#[tauri::command]
pub async fn save_response_to_file(
    app: tauri::AppHandle,
    response: J,
    url: Option<String>,
    pathname: Option<String>,
    target_path: Option<String>,
) -> Result<J, String> {
    use base64::Engine as _;

    let header = |name: &str| -> Option<String> {
        response
            .get("headers")?
            .as_object()?
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .and_then(|(_, v)| v.as_str().map(|s| s.to_string()))
    };

    let encoded = response
        .get("dataBuffer")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if encoded.is_empty() {
        // Runner 历史的响应体存在 SQLite 里（未实现），没有可写的字节
        return Err("响应体不可用（可能来自 Runner 历史结果）".to_string());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|e| format!("响应数据解码失败：{e}"))?;

    let file_name = header("content-disposition")
        .and_then(|v| file_name_from_content_disposition(&v))
        .or_else(|| url.as_deref().and_then(file_name_from_url))
        .unwrap_or_else(|| {
            let ext = extension_for_content_type(header("content-type").as_deref().unwrap_or(""));
            format!("response.{ext}")
        });

    let target = match target_path.filter(|p| !p.trim().is_empty()) {
        Some(path) => path,
        None => {
            use tauri_plugin_dialog::DialogExt;
            let mut builder = app.dialog().file().set_file_name(&file_name);
            if let Some(dir) = pathname.as_deref().and_then(|p| {
                // pathname 通常是集合内的相对路径（"demo.yml"），parent 为空时不要 set_directory
                ops::to_path(p)
                    .parent()
                    .filter(|d| !d.as_os_str().is_empty())
                    .map(|d| d.to_path_buf())
            }) {
                builder = builder.set_directory(dir);
            }
            let (tx, rx) = tokio::sync::oneshot::channel();
            builder.save_file(move |picked| {
                let _ = tx.send(
                    picked.map(|p| {
                        p.into_path()
                            .map(|x| x.to_string_lossy().to_string())
                            .unwrap_or_default()
                    }),
                );
            });
            match rx.await.map_err(|e| e.to_string())? {
                Some(path) => path,
                None => return Ok(json!({ "success": false, "cancelled": true })),
            }
        }
    };

    let target_path = ops::to_path(&target);
    if let Some(parent) = target_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
    }
    std::fs::write(&target_path, &bytes).map_err(|e| format!("写入文件失败：{e}"))?;
    Ok(json!({ "success": true, "filePath": target }))
}

/// 从目标目录向上找集合根（有 opencollection.yml 的目录）
fn find_collection_root(dir: &Path) -> Option<PathBuf> {
    let mut current = Some(dir);
    while let Some(path) = current {
        if path.join(bruno_core::collection::ROOT_FILE).is_file() {
            return Some(path.to_path_buf());
        }
        current = path.parent();
    }
    None
}

/// 请求文件名（不含扩展名）校验：禁止路径分隔符与 Windows 非法字符
fn validate_request_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("请求名称不能为空".to_string());
    }
    if name == "." || name == ".." {
        return Err(format!("{name} 不是合法的文件名"));
    }
    if name
        .chars()
        .any(|c| matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
    {
        return Err(format!("{name} 不是合法的文件名"));
    }
    Ok(())
}

/// `dir/stem.yml` 已存在时换成 `stem-1.yml`、`stem-2.yml`……（与原版一样静默避让）
fn unique_target(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let candidate = dir.join(format!("{stem}.{ext}"));
    if !candidate.exists() {
        return candidate;
    }
    for i in 1..1000 {
        let next = dir.join(format!("{stem}-{i}.{ext}"));
        if !next.exists() {
            return next;
        }
    }
    candidate
}

/// 瞬时请求另存到集合（原版 `renderer:save-transient-request`）。
/// 目标文件还不存在，直接用 `request_yaml` 生成内容，不走读-合并-写。
#[tauri::command]
pub fn save_transient_request(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    source_pathname: String,
    target_dirname: String,
    target_filename: Option<String>,
    request: J,
    #[allow(unused_variables)] format: Option<String>,
    #[allow(unused_variables)] source_format: Option<String>,
) -> Result<J, String> {
    if !ops::to_path(&source_pathname).exists() {
        return Err(format!("Source path: {source_pathname} does not exist"));
    }
    let dir = ops::to_path(&target_dirname);
    if !dir.is_dir() {
        return Err(format!("Target directory: {target_dirname} does not exist"));
    }
    let root = find_collection_root(&dir).ok_or_else(|| {
        format!("Could not determine collection for target directory: {target_dirname}")
    })?;

    let raw_name = target_filename
        .filter(|n| !n.trim().is_empty())
        .or_else(|| {
            ops::to_path(&source_pathname)
                .file_name()
                .and_then(|f| f.to_str())
                .map(|s| s.to_string())
        })
        .ok_or_else(|| "缺少目标文件名".to_string())?;
    let stem = raw_name
        .trim_end()
        .trim_end_matches(".bru")
        .trim_end_matches(".yml")
        .trim_end_matches(".yaml")
        .to_string();
    validate_request_name(&stem)?;

    let content = bruno_core::request_yaml(None, &request)?;
    let target = unique_target(&dir, &stem, "yml");
    std::fs::write(&target, content).map_err(|e| format!("写入请求文件失败：{e}"))?;

    // 目标集合已打开时重新装载并推树，否则侧栏看不到新请求
    reload_and_emit(&app, &state, &ops::to_slash(&root));
    let relative = target
        .strip_prefix(&root)
        .map(|p| ops::to_slash(p))
        .unwrap_or_else(|_| ops::to_slash(&target));
    Ok(json!({ "newPathname": relative }))
}

/// 请求文件文本 → 前端 item（原版 `renderer:convert-to-json`）
#[tauri::command]
pub fn convert_to_json(
    #[allow(unused_variables)] item: J,
    content: String,
    #[allow(unused_variables)] format: Option<String>,
) -> Result<J, String> {
    bruno_core::collection::parse_request_content(&content)
}
