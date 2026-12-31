//! 终端会话管理（DevTools → Terminal）。
//!
//! 用 `portable-pty` 起真实 PTY（Windows 走 ConPTY，Unix 走 openpty），契约对齐
//! 原版 `bruno-electron/src/ipc/terminal.js` 并扩展了 Shell 选择：
//! - `terminal:list-shells` → 检测本机可用 Shell（PowerShell / PowerShell 7 / Git Bash / cmd，
//!   Unix 为 zsh / bash / fish / sh 等），标记默认项
//! - `terminal:create({ cwd?, shell? })` → sessionId；`shell` 为 Shell id 或可执行文件路径
//! - `terminal:list-sessions` → `[{ sessionId, cwd, pid, shell, shellName, shellPath }]`
//! - `terminal:input(sessionId, data)` / `terminal:resize(sessionId, { cols, rows })` / `terminal:kill(sessionId)`
//! - 输出事件 `terminal:data:<sessionId>`（字符串）、退出事件 `terminal:exit:<sessionId>`（`{ exitCode, signal }`）

use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

/// 可选的终端 Shell（前端下拉列表的数据源）
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellOption {
    /// 稳定标识：powershell / pwsh / gitbash / cmd / bash / zsh / sh / fish ...
    pub id: String,
    /// 展示名称（如 "Git Bash"）
    pub name: String,
    /// 可执行文件绝对路径
    pub path: String,
    /// 启动参数（如 Git Bash 的 `--login -i`）
    pub args: Vec<String>,
    /// 是否为默认 Shell（不带 `shell` 创建会话时使用）
    pub is_default: bool,
}

/// 前端挂载 xterm 前暂存输出：shell 启动提示符往往比前端注册监听更早到达，
/// 不缓存就会丢掉初始提示符/首屏输出，终端看起来一片空白。
#[derive(Default)]
struct OutputGate {
    streaming: bool,
    pending: String,
}

/// 暂存缓冲上限：只保留最近的输出，避免长时间未查看的会话无限占用内存
const MAX_PENDING_OUTPUT: usize = 64 * 1024;

struct TerminalSession {
    session_id: String,
    cwd: String,
    pid: Option<u32>,
    shell_id: String,
    shell_name: String,
    shell_path: String,
    output: Arc<Mutex<OutputGate>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: Mutex<Box<dyn Write + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
}

#[derive(Default)]
pub struct TerminalManager {
    sessions: Arc<Mutex<HashMap<String, Arc<TerminalSession>>>>,
}

impl TerminalManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// 创建终端会话。`cwd` 为空或不存在时回落到用户主目录；
    /// `shell` 为 `available_shells()` 的 id 或可执行文件路径，缺省用默认 Shell。
    pub fn create(
        &self,
        app: &AppHandle,
        cwd: Option<String>,
        shell: Option<String>,
    ) -> Result<String, String> {
        let cwd = resolve_cwd(cwd);
        let shells = available_shells();
        let chosen = resolve_shell(shell.as_deref(), &shells);
        let default = default_shell_option(&shells);
        match self.spawn(app, &cwd, &chosen) {
            Ok(session_id) => Ok(session_id),
            Err(err) => {
                // 选中的 Shell 启动失败时回落到默认 Shell，避免整个终端不可用
                if default.id != chosen.id {
                    self.spawn(app, &cwd, &default).map_err(|_| err)
                } else {
                    Err(err)
                }
            }
        }
    }

    fn spawn(&self, app: &AppHandle, cwd: &str, shell: &ShellOption) -> Result<String, String> {
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("创建终端失败：{e}"))?;

        let mut cmd = CommandBuilder::new(&shell.path);
        for arg in &shell.args {
            cmd.arg(arg);
        }
        cmd.cwd(cwd);
        // xterm.js 依赖 TERM 选择转义序列；ConPTY 下设置也无害
        cmd.env("TERM", "xterm-256color");
        #[cfg(windows)]
        if shell.id == "gitbash" {
            // Git Bash 的登录脚本默认会 cd 到 $HOME；CHERE_INVOKING 让它保留 cmd.cwd
            cmd.env("CHERE_INVOKING", "1");
        }

        let mut child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("启动终端进程失败（{}）：{e}", shell.name))?;
        // 关键：父进程必须关掉 slave 端，子进程退出后 master 读端才会 EOF
        drop(pair.slave);

        let pid = child.process_id();
        let killer = child.clone_killer();
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| format!("读取终端输出失败：{e}"))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|e| format!("写入终端输入失败：{e}"))?;

        let session_id = new_session_id();
        let output = Arc::new(Mutex::new(OutputGate::default()));
        let session = Arc::new(TerminalSession {
            session_id: session_id.clone(),
            cwd: cwd.to_string(),
            pid,
            shell_id: shell.id.clone(),
            shell_name: shell.name.clone(),
            shell_path: shell.path.clone(),
            output: output.clone(),
            master: Mutex::new(pair.master),
            writer: Mutex::new(writer),
            killer: Mutex::new(killer),
        });
        self.sessions
            .lock()
            .unwrap()
            .insert(session_id.clone(), session);

        // 读线程：按 UTF-8 流式解码（避免多字节字符被 chunk 边界截断）
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let read_app = app.clone();
        let read_id = session_id.clone();
        std::thread::spawn(move || {
            let mut pending: Vec<u8> = Vec::new();
            let mut buf = [0u8; 8192];
            let push_text = |text: String| {
                if text.is_empty() {
                    return;
                }
                let mut gate = output.lock().unwrap();
                if gate.streaming {
                    drop(gate);
                    let _ = read_app.emit(&format!("terminal:data:{read_id}"), text);
                } else {
                    gate.pending.push_str(&text);
                    trim_pending(&mut gate.pending);
                }
            };
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        let text = decode_utf8_stream(&mut pending, &buf[..n]);
                        push_text(text);
                    }
                    Err(_) => break,
                }
            }
            let tail = decode_utf8_stream(&mut pending, &[]);
            push_text(tail);
            let _ = done_tx.send(());
        });

        // 等待子进程退出：轮询 try_wait 之外这里直接阻塞 wait；kill 用 clone 出来的 killer。
        let sessions = self.sessions.clone();
        let exit_app = app.clone();
        let exit_id = session_id.clone();
        std::thread::spawn(move || {
            let status = child.wait();
            // 会话先摘掉：master/writer 释放后读线程能尽快 EOF
            sessions.lock().unwrap().remove(&exit_id);
            // 给读线程一点时间把尾输出刷完，再通知前端退出
            let _ = done_rx.recv_timeout(Duration::from_millis(300));
            let (exit_code, signal) = match status {
                Ok(s) => (s.exit_code(), s.signal().map(|s| s.to_string())),
                Err(_) => (1, None),
            };
            let _ = exit_app.emit(
                &format!("terminal:exit:{exit_id}"),
                json!({ "exitCode": exit_code, "signal": signal }),
            );
        });

        Ok(session_id)
    }

    pub fn list(&self) -> Vec<Value> {
        let sessions = self.sessions.lock().unwrap();
        let mut list: Vec<&Arc<TerminalSession>> = sessions.values().collect();
        // 会话 id 带时间戳，按 id 排序近似创建顺序，避免下拉顺序抖动
        list.sort_by(|a, b| a.session_id.cmp(&b.session_id));
        list.into_iter()
            .map(|s| {
                json!({
                    "sessionId": s.session_id,
                    "cwd": s.cwd,
                    "pid": s.pid,
                    "shell": s.shell_id,
                    "shellName": s.shell_name,
                    "shellPath": s.shell_path,
                })
            })
            .collect()
    }

    /// 前端挂载 xterm 完成监听后调用：返回启动阶段暂存的输出，并转为实时推送
    pub fn attach(&self, session_id: &str) -> String {
        let session = self.sessions.lock().unwrap().get(session_id).cloned();
        if let Some(session) = session {
            let mut gate = session.output.lock().unwrap();
            gate.streaming = true;
            std::mem::take(&mut gate.pending)
        } else {
            String::new()
        }
    }

    pub fn input(&self, session_id: &str, data: &str) {        let session = self.sessions.lock().unwrap().get(session_id).cloned();
        if let Some(session) = session {
            if let Ok(mut writer) = session.writer.lock() {
                let _ = writer.write_all(data.as_bytes());
                let _ = writer.flush();
            }
        }
    }

    pub fn resize(&self, session_id: &str, cols: u16, rows: u16) {
        if cols == 0 || rows == 0 {
            return;
        }
        let session = self.sessions.lock().unwrap().get(session_id).cloned();
        if let Some(session) = session {
            if let Ok(master) = session.master.lock() {
                let _ = master.resize(PtySize {
                    rows,
                    cols,
                    pixel_width: 0,
                    pixel_height: 0,
                });
            }
        }
    }

    pub fn kill(&self, session_id: &str) {
        let session = self.sessions.lock().unwrap().remove(session_id);
        if let Some(session) = session {
            // TerminateProcess 本身很快，真正可能阻塞的是随后的会话释放：
            // 释放 PTY master 会调用 ClosePseudoConsole，需要等 conhost 退出并排空输出，
            // 而读线程又会把尾部输出回推给主线程，放在调用线程上做容易互相等待。
            std::thread::spawn(move || {
                if let Ok(mut killer) = session.killer.lock() {
                    let _ = killer.kill();
                }
                drop(session);
            });
        }
    }

    /// 窗口关闭 / 应用退出时清理全部 PTY 子进程
    pub fn kill_all(&self) {
        let all: Vec<Arc<TerminalSession>> = {
            let mut sessions = self.sessions.lock().unwrap();
            sessions.drain().map(|(_, s)| s).collect()
        };
        if all.is_empty() {
            return;
        }
        // 先同步终止全部子进程（快速），PTY 资源的释放在后台线程完成，避免阻塞退出流程
        for session in &all {
            if let Ok(mut killer) = session.killer.lock() {
                let _ = killer.kill();
            }
        }
        std::thread::spawn(move || {
            drop(all);
        });
    }
}

fn resolve_cwd(cwd: Option<String>) -> String {
    if let Some(cwd) = cwd.filter(|c| !c.trim().is_empty()) {
        let path = PathBuf::from(&cwd);
        if path.is_dir() {
            return cwd;
        }
    }
    home_dir()
}

fn home_dir() -> String {
    let home = std::env::var("USERPROFILE")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("HOME").ok().filter(|s| !s.is_empty()));
    match home {
        Some(home) => home,
        None => std::env::current_dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| ".".to_string()),
    }
}

/// 检测本机可用 Shell（顺序即下拉列表顺序，首项之外的默认项由 `is_default` 标记）
pub fn available_shells() -> Vec<ShellOption> {
    shell_detect::detect_shells()
}

fn default_shell_option(shells: &[ShellOption]) -> ShellOption {
    shells
        .iter()
        .find(|s| s.is_default)
        .or_else(|| shells.first())
        .cloned()
        .unwrap_or_else(|| ShellOption {
            id: "default".to_string(),
            name: "Default Shell".to_string(),
            path: fallback_shell_path().to_string(),
            args: vec![],
            is_default: true,
        })
}

fn fallback_shell_path() -> &'static str {
    #[cfg(windows)]
    {
        "powershell.exe"
    }
    #[cfg(not(windows))]
    {
        "/bin/sh"
    }
}

/// 按前端传入的 id / 路径解析 Shell；找不到时回落到默认 Shell
fn resolve_shell(selected: Option<&str>, shells: &[ShellOption]) -> ShellOption {
    let selected = selected.map(str::trim).filter(|s| !s.is_empty());
    if let Some(sel) = selected {
        if let Some(found) = shells
            .iter()
            .find(|s| s.id == sel || s.path.eq_ignore_ascii_case(sel))
        {
            return found.clone();
        }
        let path = PathBuf::from(sel);
        if path.is_file() {
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(sel)
                .to_string();
            return ShellOption {
                id: format!("custom:{name}"),
                name,
                path: sel.to_string(),
                args: vec![],
                is_default: false,
            };
        }
    }
    default_shell_option(shells)
}

#[cfg(windows)]
mod shell_detect {
    use super::ShellOption;
    use std::path::PathBuf;

    fn env_dir(key: &str) -> Option<PathBuf> {
        std::env::var(key)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .map(|v| PathBuf::from(v.trim().trim_matches('"')))
    }

    fn find_in_path(exe: &str) -> Option<PathBuf> {
        let path = std::env::var("PATH").ok()?;
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join(exe);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        None
    }

    fn find_powershell() -> Option<PathBuf> {
        if let Some(root) = env_dir("SystemRoot") {
            let candidate = root
                .join("System32")
                .join("WindowsPowerShell")
                .join("v1.0")
                .join("powershell.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        find_in_path("powershell.exe")
    }

    fn find_pwsh() -> Option<PathBuf> {
        if let Some(p) = env_dir("PWSH") {
            if p.is_file() {
                return Some(p);
            }
        }
        if let Some(root) = env_dir("ProgramFiles") {
            let candidate = root.join("PowerShell").join("7").join("pwsh.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        if let Some(local) = env_dir("LOCALAPPDATA") {
            let candidate = local
                .join("Microsoft")
                .join("WindowsApps")
                .join("pwsh.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        find_in_path("pwsh.exe")
    }

    fn find_cmd() -> Option<PathBuf> {
        if let Some(comspec) = env_dir("ComSpec") {
            if comspec.is_file() {
                return Some(comspec);
            }
        }
        if let Some(root) = env_dir("SystemRoot") {
            let candidate = root.join("System32").join("cmd.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        find_in_path("cmd.exe")
    }

    /// Git Bash：先查标准安装目录，再从 PATH 里的 git.exe 反推安装根目录（覆盖便携版 / Scoop 等）
    fn find_git_bash() -> Option<PathBuf> {
        let mut roots: Vec<PathBuf> = Vec::new();
        if let Some(pf) = env_dir("ProgramFiles") {
            roots.push(pf.join("Git"));
        }
        if let Some(pf86) = env_dir("ProgramFiles(x86)") {
            roots.push(pf86.join("Git"));
        }
        if let Some(local) = env_dir("LOCALAPPDATA") {
            roots.push(local.join("Programs").join("Git"));
        }
        if let Some(choco) = env_dir("ChocolateyInstall") {
            roots.push(choco.join("lib").join("git").join("tools"));
        }
        if let Some(git) = find_in_path("git.exe") {
            for ancestor in git.ancestors().skip(1).take(4) {
                roots.push(ancestor.to_path_buf());
            }
        }
        for root in roots {
            for rel in [
                ["bin", "bash.exe"].as_slice(),
                ["usr", "bin", "bash.exe"].as_slice(),
            ] {
                let mut candidate = root.clone();
                for part in rel {
                    candidate.push(part);
                }
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        None
    }

    pub fn detect_shells() -> Vec<ShellOption> {
        let mut out: Vec<ShellOption> = Vec::new();
        let mut add = |id: &str, name: &str, path: Option<PathBuf>, args: Vec<String>| {
            let Some(path) = path else { return };
            let path_str = path.to_string_lossy().to_string();
            if out.iter().any(|s| s.path.eq_ignore_ascii_case(&path_str)) {
                return;
            }
            out.push(ShellOption {
                id: id.to_string(),
                name: name.to_string(),
                path: path_str,
                args,
                is_default: false,
            });
        };
        add("powershell", "Windows PowerShell", find_powershell(), vec![]);
        add("pwsh", "PowerShell 7", find_pwsh(), vec![]);
        add(
            "gitbash",
            "Git Bash",
            find_git_bash(),
            vec!["--login".to_string(), "-i".to_string()],
        );
        add("cmd", "Command Prompt", find_cmd(), vec![]);

        // 默认 Shell：与原版一致——PWSH 环境变量优先，其次 Windows PowerShell，最后第一个可用项
        let default_id = if env_dir("PWSH").is_some() && out.iter().any(|s| s.id == "pwsh") {
            Some("pwsh".to_string())
        } else {
            out.iter()
                .find(|s| s.id == "powershell")
                .or_else(|| out.first())
                .map(|s| s.id.clone())
        };
        if let Some(id) = default_id {
            if let Some(shell) = out.iter_mut().find(|s| s.id == id) {
                shell.is_default = true;
            }
        }
        out
    }
}

#[cfg(not(windows))]
mod shell_detect {
    use super::ShellOption;
    use std::collections::HashSet;
    use std::path::PathBuf;

    fn prettify_name(raw: &str) -> String {
        let mut chars = raw.chars();
        match chars.next() {
            Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
            None => raw.to_string(),
        }
    }

    pub fn detect_shells() -> Vec<ShellOption> {
        // $SHELL 存在且有效时排第一（即默认）；其余常见 Shell 去重后依次列出
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(sh) = std::env::var("SHELL") {
            let sh = sh.trim();
            if !sh.is_empty() {
                candidates.push(PathBuf::from(sh));
            }
        }
        for p in [
            "/bin/bash",
            "/bin/zsh",
            "/bin/sh",
            "/usr/bin/fish",
            "/opt/homebrew/bin/fish",
            "/opt/homebrew/bin/bash",
            "/usr/local/bin/fish",
            "/usr/local/bin/bash",
        ] {
            candidates.push(PathBuf::from(p));
        }

        let mut out: Vec<ShellOption> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut used_ids: HashSet<String> = HashSet::new();
        for path in candidates {
            if !path.is_file() {
                continue;
            }
            let path_str = path.to_string_lossy().to_string();
            if !seen.insert(path_str.clone()) {
                continue;
            }
            let raw = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("shell")
                .to_string();
            let mut id = raw.to_ascii_lowercase();
            if !used_ids.insert(id.clone()) {
                id = format!("{}-{}", id, out.len());
                used_ids.insert(id.clone());
            }
            out.push(ShellOption {
                id,
                name: prettify_name(&raw),
                path: path_str,
                args: vec![],
                is_default: false,
            });
        }
        if let Some(first) = out.first_mut() {
            first.is_default = true;
        }
        out
    }
}

fn new_session_id() -> String {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let suffix = uuid::Uuid::new_v4().simple().to_string();
    format!("terminal_{}_{}", millis, &suffix[..7])
}

/// 丢弃暂存输出开头的多余部分，只保留最近 `MAX_PENDING_OUTPUT` 字节（按字符边界裁剪）
fn trim_pending(pending: &mut String) {
    if pending.len() <= MAX_PENDING_OUTPUT {
        return;
    }
    let mut cut = pending.len() - MAX_PENDING_OUTPUT;
    while cut < pending.len() && !pending.is_char_boundary(cut) {
        cut += 1;
    }
    pending.drain(..cut);
}

/// 流式 UTF-8 解码：不完整的尾部字节留在 `pending`，等一下块数据。
fn decode_utf8_stream(pending: &mut Vec<u8>, chunk: &[u8]) -> String {
    pending.extend_from_slice(chunk);
    if pending.is_empty() {
        return String::new();
    }
    match std::str::from_utf8(pending) {
        Ok(text) => {
            let out = text.to_string();
            pending.clear();
            out
        }
        Err(err) => {
            let valid = err.valid_up_to();
            let mut out = String::from_utf8_lossy(&pending[..valid]).to_string();
            if err.error_len().is_some() {
                // 确定是非法字节：后面整体按替换字符处理，避免阻塞后续输出
                out.push_str(&String::from_utf8_lossy(&pending[valid..]));
                pending.clear();
            } else {
                // 不完整的多字节字符：保留尾部，等下一块补齐
                pending.drain(..valid);
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{decode_utf8_stream, resolve_shell, trim_pending, ShellOption, MAX_PENDING_OUTPUT};

    fn sample_shells() -> Vec<ShellOption> {
        vec![
            ShellOption {
                id: "powershell".into(),
                name: "Windows PowerShell".into(),
                path: "C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe".into(),
                args: vec![],
                is_default: true,
            },
            ShellOption {
                id: "gitbash".into(),
                name: "Git Bash".into(),
                path: "C:\\Program Files\\Git\\bin\\bash.exe".into(),
                args: vec!["--login".into(), "-i".into()],
                is_default: false,
            },
        ]
    }

    #[test]
    fn utf8_stream_keeps_split_multibyte_char() {
        let mut pending = Vec::new();
        let bytes = "中文".as_bytes();
        assert_eq!(decode_utf8_stream(&mut pending, &bytes[..2]), "");
        assert_eq!(decode_utf8_stream(&mut pending, &bytes[2..4]), "中");
        assert_eq!(decode_utf8_stream(&mut pending, &bytes[4..]), "文");
        assert!(pending.is_empty());
    }

    #[test]
    fn resolve_shell_by_id_keeps_args() {
        let shells = sample_shells();
        let picked = resolve_shell(Some("gitbash"), &shells);
        assert_eq!(picked.id, "gitbash");
        assert_eq!(picked.name, "Git Bash");
        assert_eq!(picked.args, vec!["--login".to_string(), "-i".to_string()]);
        assert!(!picked.is_default);
    }

    #[test]
    fn resolve_shell_falls_back_to_default() {
        let shells = sample_shells();
        for selected in [None, Some(""), Some("not-exists"), Some("C:\\no\\such\\shell.exe")] {
            let picked = resolve_shell(selected, &shells);
            assert_eq!(picked.id, "powershell");
            assert!(picked.is_default);
        }
    }

    #[test]
    fn trim_pending_keeps_tail_and_char_boundary() {
        let mut pending = "中".repeat(MAX_PENDING_OUTPUT); // 3 字节/字，远超上限
        pending.push_str("尾巴");
        trim_pending(&mut pending);
        assert!(pending.len() <= MAX_PENDING_OUTPUT);
        assert!(pending.ends_with("尾巴"));
        assert!(std::str::from_utf8(pending.as_bytes()).is_ok());
    }
}
