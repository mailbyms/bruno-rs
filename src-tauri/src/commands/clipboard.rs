//! 系统剪贴板读写：右键文本菜单的复制 / 剪切 / 粘贴使用。
//! 通过 tauri-plugin-clipboard-manager 的桌面端实现，避免各 WebView 的
//! navigator.clipboard 权限差异（特别是 WebView2 / WKWebView 自定义协议下）。

use tauri::AppHandle;
use tauri_plugin_clipboard_manager::ClipboardExt;

#[tauri::command]
pub fn clipboard_read_text(app: AppHandle) -> Result<String, String> {
    app.clipboard().read_text().map_err(|err| err.to_string())
}

#[tauri::command]
pub fn clipboard_write_text(app: AppHandle, text: String) -> Result<(), String> {
    app.clipboard().write_text(text).map_err(|err| err.to_string())
}
