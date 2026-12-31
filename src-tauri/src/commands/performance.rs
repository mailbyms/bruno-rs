//! DevTools 性能面板（`renderer:start-system-monitoring` 等）。
//!
//! 原版跑在 Electron 主进程，用 `app.getAppMetrics()` 拿各进程 CPU / 内存并定时
//! 推送 `main:filesync-system-resources`。Rust 版是单进程 Tauri 应用，用 sysinfo
//! 读自身进程的 CPU / 内存 / 运行时长；payload 形状与前端 Performance 面板一致：
//! `{ cpu, memory, pid, uptime, timestamp, processes: [{ pid, title, memory, cpu, type, creationTime }] }`。

use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use tauri::{AppHandle, Emitter, State};

pub struct MonitorState {
    /// 每次 start/stop 自增：旧任务发现代数变化后自行退出（避免重复计时器）
    generation: Arc<AtomicU64>,
    active: Arc<AtomicBool>,
}

impl Default for MonitorState {
    fn default() -> Self {
        Self {
            generation: Arc::new(AtomicU64::new(0)),
            active: Arc::new(AtomicBool::new(false)),
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn sample(sys: &mut System) -> Value {
    let raw_pid = std::process::id();
    let pid = Pid::from_u32(raw_pid);
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        ProcessRefreshKind::new().with_cpu().with_memory(),
    );
    let (cpu, memory, uptime) = match sys.process(pid) {
        Some(process) => (
            process.cpu_usage() as f64,
            process.memory() as f64,
            process.run_time() as f64,
        ),
        None => (0.0, 0.0, 0.0),
    };
    let now = now_ms();
    let creation_time = now.saturating_sub((uptime * 1000.0) as u64);
    json!({
        "cpu": cpu,
        "memory": memory,
        "pid": raw_pid,
        "uptime": uptime,
        "timestamp": now,
        "processes": [{
            "pid": raw_pid,
            "title": "Bruno RS",
            "memory": memory,
            "cpu": cpu,
            "type": "main",
            "creationTime": creation_time,
        }],
    })
}

#[tauri::command]
pub async fn start_system_monitoring(
    app: AppHandle,
    state: State<'_, MonitorState>,
    interval_ms: Option<u64>,
) -> Result<Value, String> {
    let generation = state.generation.fetch_add(1, Ordering::SeqCst) + 1;
    state.active.store(true, Ordering::SeqCst);
    let generation_handle = state.generation.clone();
    let active = state.active.clone();
    let interval = Duration::from_millis(interval_ms.unwrap_or(2000).clamp(250, 60_000));

    tauri::async_runtime::spawn(async move {
        let mut sys = System::new();
        loop {
            if generation_handle.load(Ordering::SeqCst) != generation {
                break;
            }
            let payload = sample(&mut sys);
            let _ = app.emit("main:filesync-system-resources", payload);
            tokio::time::sleep(interval).await;
        }
        // 只有仍是当前代（即自己收到 stop）时才清 active；被新 start 顶替时保留新值
        if generation_handle.load(Ordering::SeqCst) == generation {
            active.store(false, Ordering::SeqCst);
        }
    });

    Ok(json!({ "success": true }))
}

#[tauri::command]
pub fn stop_system_monitoring(state: State<'_, MonitorState>) -> Value {
    state.generation.fetch_add(1, Ordering::SeqCst);
    state.active.store(false, Ordering::SeqCst);
    json!({ "success": true })
}

#[tauri::command]
pub fn is_system_monitoring_active(state: State<'_, MonitorState>) -> Value {
    json!({
        "success": true,
        "isActive": state.active.load(Ordering::SeqCst),
    })
}
