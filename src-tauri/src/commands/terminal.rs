//! DevTools 终端命令层（`terminal:*`）。
//!
//! 通道名与参数形状对齐原版 `bruno-electron/src/ipc/terminal.js`，并扩展 Shell 选择：
//! `terminal:list-shells` 返回本机可用 Shell；`terminal:create` 接受可选 `shell`，
//! 返回 sessionId；`terminal:list-sessions` 返回数组。
//!
//! 这些命令都是 `async`：Tauri 的同步命令跑在主线程上，PTY 创建/销毁（ConPTY 的
//! ClosePseudoConsole 可能等待 conhost 退出）一旦阻塞会连带冻结所有 IPC。

use crate::terminal::{available_shells, ShellOption, TerminalManager};
use serde_json::{json, Value};
use tauri::{AppHandle, State};

#[tauri::command]
pub async fn terminal_create(
    app: AppHandle,
    manager: State<'_, TerminalManager>,
    cwd: Option<String>,
    shell: Option<String>,
) -> Result<Option<String>, String> {
    match manager.create(&app, cwd, shell) {
        Ok(session_id) => Ok(Some(session_id)),
        Err(error) => {
            eprintln!("[bruno-rs] terminal create failed: {error}");
            Ok(None)
        }
    }
}

/// 本机可用 Shell 列表（供前端下拉选择；含默认项标记）
#[tauri::command]
pub async fn terminal_list_shells() -> Vec<ShellOption> {
    available_shells()
}

#[tauri::command]
pub async fn terminal_list_sessions(
    manager: State<'_, TerminalManager>,
) -> Result<Vec<Value>, String> {
    Ok(manager.list())
}

#[tauri::command]
pub async fn terminal_attach(
    manager: State<'_, TerminalManager>,
    session_id: String,
) -> Result<String, String> {
    Ok(manager.attach(&session_id))
}

#[tauri::command]
pub async fn terminal_input(
    manager: State<'_, TerminalManager>,
    session_id: String,
    data: String,
) -> Result<(), String> {
    manager.input(&session_id, &data);
    Ok(())
}

#[tauri::command]
pub async fn terminal_resize(
    manager: State<'_, TerminalManager>,
    session_id: String,
    cols: Option<u16>,
    rows: Option<u16>,
) -> Result<(), String> {
    if let (Some(cols), Some(rows)) = (cols, rows) {
        manager.resize(&session_id, cols, rows);
    }
    Ok(())
}

#[tauri::command]
pub async fn terminal_kill(
    manager: State<'_, TerminalManager>,
    session_id: String,
) -> Result<Value, String> {
    manager.kill(&session_id);
    Ok(json!({ "success": true }))
}
