// 发布构建必须启用 custom-protocol（即通过 npm run build:app / tauri build）。
#[cfg(all(not(debug_assertions), not(feature = "custom-protocol")))]
compile_error!(
    "release builds must enable the `custom-protocol` feature; run `npm run build:app`"
);

mod commands;
mod hubs;
// 原生菜单栏只在 macOS 挂载（Windows / Linux 由前端 AppTitleBar 自绘），
// 但模块本身保持编译：menu.rs 里未使用的常量和 use 会在该模块内 allow(dead_code)，
// 这样 macOS 专属代码在 Windows 上仍能通过类型检查，不会悄悄过期。
mod menu;
mod oauth2;
mod oauth2_store;
mod paths;
mod state;
mod terminal;
mod watcher;

use tauri::{Emitter, Manager};

/// 启动窗口尺寸：取桌面可用区域（已扣除任务栏等）的 `ratio`（默认 80%），
/// 同时不低于配置里的最小尺寸、不超出可用区域。
fn startup_window_size(available: (f64, f64), minimum: (f64, f64), ratio: f64) -> (f64, f64) {
    let (avail_w, avail_h) = available;
    let (min_w, min_h) = minimum;
    let width = (avail_w * ratio).max(min_w).min(avail_w);
    let height = (avail_h * ratio).max(min_h).min(avail_h);
    (width.floor(), height.floor())
}

/// 单实例模式下，第二个进程进入这里：把已有窗口提到前台，顺带把它的集合路径转交过去。
fn focus_existing_instance<R: tauri::Runtime>(app: &tauri::AppHandle<R>, argv: &[String]) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        // 单实例插件已替第二个进程调用 AllowSetForegroundWindow，正常情况 set_focus 就够；
        // Windows 偶尔仍把窗口压在后面，短暂置顶再撤回来强制提到最前。
        #[cfg(target_os = "windows")]
        {
            let _ = window.set_always_on_top(true);
            let _ = window.set_focus();
            let top_window = window.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(200));
                let _ = top_window.set_always_on_top(false);
            });
        }
    }

    // `bruno-rs.exe <集合路径>` 再点一次时，让已有实例打开这个集合，而不是忽略参数
    let forwarded = argv
        .iter()
        .skip(1)
        .find(|arg| !arg.starts_with('-') && std::path::Path::new(arg).exists());
    if let Some(path) = forwarded {
        let _ = app.emit("main:startup-open-collection", path.replace('\\', "/"));
    }
}

pub fn run() {
    let state = state::AppState::init().unwrap_or_else(|error| {
        eprintln!("[bruno-rs] 数据目录初始化失败：{error}");
        std::process::exit(1);
    });

    eprintln!(
        "[bruno-rs] data_dir={} ({} override={:?})",
        state.layout.root.display(),
        paths::DATA_DIR_ENV,
        std::env::var_os(paths::DATA_DIR_ENV)
    );

    // 只允许一个实例：第二个进程把命令行转交给第一个实例后自行退出。
    // 回归脚本需要并行跑多个隔离实例时设 BRUNO_RS_ALLOW_MULTI=1 关掉这个保护。
    let allow_multi_instance = std::env::var_os("BRUNO_RS_ALLOW_MULTI").is_some();
    let mut builder = tauri::Builder::default();
    if !allow_multi_instance {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            focus_existing_instance(app, &argv);
        }));
    }

    builder = builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(state)
        // DevTools：终端 PTY 会话与性能面板监控
        .manage(terminal::TerminalManager::new())
        .manage(commands::performance::MonitorState::default())
        // OAuth2 授权进行状态（取消 / 进度查询）
        .manage(oauth2::FlowState::default());

    // macOS 的菜单在屏幕顶部系统菜单栏，由 Rust 原生构建；Windows / Linux 仍是
    // 前端 AppTitleBar 里的自绘菜单，这里不覆盖 Tauri 的默认菜单行为。
    #[cfg(target_os = "macos")]
    {
        builder = builder
            .menu(|app| menu::build_macos_menu(app))
            .on_menu_event(|app, event| menu::handle_menu_event(app, event));
    }

    builder
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::renderer_ready,
            commands::app_ready,
            commands::get_collection_security_config,
            commands::save_collection_security_config,
            commands::browse_directory,
            commands::open_collection,
            commands::mount_collection,
            commands::get_transient_directory,
            commands::delete_transient_requests,
            commands::add_collection_watcher,
            commands::start_workspace_watcher,
            commands::get_recent_collections,
            commands::load_request,
            commands::save_request,
            commands::send_http_request,
            commands::oauth2::fetch_oauth2_credentials,
            commands::oauth2::refresh_oauth2_credentials,
            commands::oauth2::clear_oauth2_cache,
            commands::oauth2::oauth2_authorization_in_progress,
            commands::oauth2::cancel_oauth2_authorization,
            commands::load_workspace_collections,
            commands::add_collection_to_workspace,
            commands::mount_workspace_scratch,
            commands::open_multiple_collections,
            commands::cancel_http_request,
            commands::convert_postman_to_bruno,
            commands::import_collection,
            commands::app_open_external,
            // 文件系统 CRUD / 集合 / 导出
            commands::fsops::new_request,
            commands::fsops::new_folder,
            commands::fsops::delete_item,
            commands::fsops::move_item,
            commands::fsops::rename_item_name,
            commands::fsops::rename_item_filename,
            commands::fsops::resequence_items,
            commands::fsops::create_collection,
            commands::fsops::clone_collection,
            commands::fsops::clone_folder,
            commands::fsops::rename_collection,
            commands::fsops::remove_collection,
            commands::fsops::remove_collection_from_workspace,
            commands::fsops::exists_sync,
            commands::fsops::resolve_path,
            commands::fsops::save_collection_root,
            commands::fsops::update_bruno_config,
            commands::fsops::get_collection_workspaces,
            commands::fsops::set_collection_workspace,
            commands::fsops::ensure_collections_folder,
            commands::fsops::scan_collections,
            commands::fsops::load_unopenable_workspace_collections,
            commands::fsops::is_bruno_collection_zip,
            commands::fsops::import_collection_zip,
            commands::fsops::save_folder_root,
            commands::fsops::save_file,
            // 响应另存为 / 瞬时请求另存 / 文本转 JSON
            commands::files::save_response_to_file,
            commands::files::save_transient_request,
            commands::files::convert_to_json,
            commands::fsops::export_collection_zip,
            commands::fsops::export_collection_yaml,
            commands::fsops::export_collection_postman,
            commands::fsops::export_environment,
            commands::fsops::browse_directories,
            commands::fsops::browse_files,
            commands::fsops::is_directory,
            commands::fsops::show_in_folder,
            // 环境
            commands::env::create_environment,
            commands::env::save_environment,
            commands::env::delete_environment,
            commands::env::rename_environment,
            commands::env::update_environment_color,
            commands::env::save_environment_extends,
            commands::env::load_workspace_environments,
            commands::env::create_workspace_environment,
            commands::env::update_workspace_environment,
            commands::env::rename_workspace_environment,
            commands::env::delete_workspace_environment,
            commands::env::copy_workspace_environment,
            // `.env` 文件编辑（集合级 + 工作区级）
            commands::env::save_dotenv_variables,
            commands::env::save_dotenv_raw,
            commands::env::create_dotenv_file,
            commands::env::delete_dotenv_file,
            commands::env::save_workspace_dotenv_variables,
            commands::env::save_workspace_dotenv_raw,
            commands::env::create_workspace_dotenv_file,
            commands::env::delete_workspace_dotenv_file,
            commands::env::export_workspace,
            commands::env::get_global_environments,
            commands::cookie::add_cookie,
            commands::cookie::modify_cookie,
            commands::cookie::delete_cookie,
            commands::cookie::delete_cookies_for_domain,
            commands::cookie::get_parsed_cookie,
            commands::cookie::create_cookie_string,
            commands::env::create_global_environment,
            commands::env::save_global_environment,
            commands::env::delete_global_environment,
            commands::env::rename_global_environment,
            commands::env::select_global_environment,
            commands::env::save_global_environment_extends,
            commands::env::update_global_environment_color,
            // 偏好 / 快照 / 窗口
            commands::prefs::open_preferences,
            commands::prefs::get_preferences,
            commands::prefs::save_preferences,
            commands::prefs::snapshot_get,
            commands::prefs::snapshot_save,
            commands::prefs::snapshot_clear,
            commands::prefs::snapshot_get_tabs,
            commands::prefs::snapshot_get_collection,
            commands::prefs::snapshot_get_sidebar,
            commands::prefs::snapshot_update_ui_state,
            commands::prefs::theme_change,
            commands::prefs::get_system_proxy_variables,
            commands::prefs::refresh_system_proxy,
            commands::prefs::refresh_pac_cache,
            commands::prefs::clear_http_https_agent_cache,
            commands::prefs::window_minimize,
            commands::prefs::window_maximize,
            commands::prefs::window_is_maximized,
            commands::prefs::window_is_fullscreen,
            commands::prefs::window_close,
            commands::prefs::complete_quit_flow,
            commands::prefs::force_quit,
            commands::prefs::toggle_fullscreen,
            commands::prefs::toggle_devtools,
            commands::prefs::set_zoom_level,
            commands::prefs::refresh_screen_width,
            // Runner
            commands::run::run_collection_folder,
            // 工作区
            commands::workspace::create_workspace,
            commands::workspace::open_workspace,
            commands::workspace::open_workspace_dialog,
            commands::workspace::rename_workspace,
            commands::workspace::close_workspace,
            commands::workspace::save_workspace_docs,
            commands::workspace::import_workspace,
            commands::workspace::import_workspace_environment,
            commands::workspace::load_last_opened_workspaces,
            commands::workspace::find_unique_folder_name,
            // Git
            commands::git::git_version,
            commands::git::clone_git_repository,
            commands::git::list_remote_branches_for_url,
            commands::git::get_collection_git_remote_url,
            commands::git::connect_collection_to_git,
            commands::git::disconnect_collection_from_git,
            // WebSocket
            commands::ws::ws_start_connection,
            commands::ws::ws_send_message,
            commands::ws::ws_queue_message,
            commands::ws::ws_close_connection,
            commands::ws::ws_connection_status,
            commands::ws::ws_is_connection_active,
            // gRPC
            commands::grpc::grpc_start_connection,
            commands::grpc::grpc_send_message,
            commands::grpc::grpc_cancel,
            commands::grpc::grpc_end,
            commands::grpc::grpc_cancel_request,
            commands::grpc::grpc_end_request,
            commands::grpc::grpc_is_connection_active,
            commands::grpc::grpc_load_methods_proto,
            commands::grpc::grpc_load_methods_reflection,
            commands::grpc::grpc_generate_sample_message,
            commands::grpc::grpc_generate_grpcurl,
            commands::grpc::grpc_has_method,
            // DevTools：终端 / 性能
            commands::terminal::terminal_create,
            commands::terminal::terminal_list_shells,
            commands::terminal::terminal_list_sessions,
            commands::terminal::terminal_attach,
            commands::terminal::terminal_input,
            commands::terminal::terminal_resize,
            commands::terminal::terminal_kill,
            commands::performance::start_system_monitoring,
            commands::performance::stop_system_monitoring,
            commands::performance::is_system_monitoring_active,
            // 右键文本菜单：剪贴板读写
            commands::clipboard::clipboard_read_text,
            commands::clipboard::clipboard_write_text,
        ])
        .setup(|app| {
            // 主窗口配置统一写在 tauri.conf.json（create:false），这里按平台覆写窗口装饰后再创建：
            // - Windows / Linux：decorations=false，标题栏与最小化/最大化/关闭全部由前端 AppTitleBar 自绘；
            // - macOS：保留窗口装饰（系统圆角/阴影/红绿灯），但隐藏系统标题栏：
            //   Overlay + hiddenTitle 让 webview 内容铺到窗口顶部，红绿灯叠在 AppTitleBar 最左侧；
            //   标题栏底色由前端跟随应用主题，不再受系统外观影响。
            #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
            let mut window_config = app
                .config()
                .app
                .windows
                .iter()
                .find(|window| window.label == "main")
                .cloned()
                .ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        "tauri.conf.json 缺少 label 为 main 的窗口配置",
                    )
                })?;
            #[cfg(target_os = "macos")]
            {
                window_config.decorations = true;
                window_config.title_bar_style = tauri::TitleBarStyle::Overlay;
                window_config.hidden_title = true;
                // x 为红绿灯距窗口左边的距离，对齐 AppTitleBar 预留的 70px 内边距；
                // y 为标题栏容器在按钮高度之外追加的高度（值越大按钮越靠下），
                // 36px 标题栏实测取 16.5 时按钮中心约在 18.5pt，视觉居中。
                window_config.traffic_light_position = Some(tauri::utils::config::LogicalPosition {
                    x: 16.0,
                    y: 16.5,
                });
            }
            // 启动窗口取主屏可用区域（扣掉任务栏）的 80%：按缩放换算成逻辑像素写回配置；
            // tauri 的 center:true 会在 work_area 内自动居中，这里只需改尺寸。
            if let Ok(Some(monitor)) = app.primary_monitor() {
                let scale = monitor.scale_factor();
                let work_area = monitor.work_area();
                let available = (
                    work_area.size.width as f64 / scale,
                    work_area.size.height as f64 / scale,
                );
                let minimum = (
                    window_config.min_width.unwrap_or(0.0),
                    window_config.min_height.unwrap_or(0.0),
                );
                let (width, height) = startup_window_size(available, minimum, 0.8);
                window_config.width = width;
                window_config.height = height;
            }
            tauri::WebviewWindowBuilder::from_config(app.handle(), &window_config)?.build()?;

            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_title("Bruno RS");
                // macOS 的菜单快捷键只在应用处于激活态时生效；窗口是在 setup 里才创建的，
                // 晚于 tao 启动时的激活调用。这里补一次聚焦（macOS 上同时
                // makeKeyAndOrderFront 并激活应用），否则启动后按菜单快捷键没反应。
                #[cfg(target_os = "macos")]
                {
                    let _ = window.set_focus();
                }

                // 无系统标题栏后，最大化/全屏状态没有原生视觉反馈，
                // 必须把窗口事件回推给前端，自定义按钮图标才能跟着切换。
                let handle = app.handle().clone();
                let last_maximized = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                let last_fullscreen = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                window.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                        // 前端握手没完成（还在启动 / JS 挂了）→ 直接关，别把窗口锁死
                        let ready = handle
                            .try_state::<state::AppState>()
                            .map(|s| s.ui_ready.load(std::sync::atomic::Ordering::SeqCst))
                            .unwrap_or(false);
                        if !ready {
                            return;
                        }
                        // 拦下真正的关闭：让前端弹「未保存的改动」，处理完再调
                        // main:complete-quit-flow 退出。
                        // 不设「连点两次直接退出」的逃生口——那会绕过确认丢草稿，
                        // 而窗口开着确认框时前端本来也点不到自定义标题栏的关闭按钮。
                        api.prevent_close();
                        let _ = handle.emit("main:start-quit-flow", ());
                        return;
                    }
                    if !matches!(event, tauri::WindowEvent::Resized(_)) {
                        return;
                    }
                    let Some(win) = handle.get_webview_window("main") else {
                        return;
                    };
                    let maximized = win.is_maximized().unwrap_or(false);
                    if last_maximized.swap(maximized, std::sync::atomic::Ordering::SeqCst) != maximized {
                        let _ = handle.emit(
                            if maximized { "main:window-maximized" } else { "main:window-unmaximized" },
                            (),
                        );
                    }
                    let fullscreen = win.is_fullscreen().unwrap_or(false);
                    if last_fullscreen.swap(fullscreen, std::sync::atomic::Ordering::SeqCst) != fullscreen {
                        let _ = handle.emit(
                            if fullscreen { "main:enter-full-screen" } else { "main:leave-full-screen" },
                            (),
                        );
                    }
                });
            }
            // 命令行传入集合路径时保存到 state，等 renderer:ready 时回推给前端
            let args: Vec<String> = std::env::args().skip(1).collect();
            let startup = args.into_iter().find(|a| !a.starts_with('-') && std::path::Path::new(a).exists());
            if let Some(path) = startup {
                if let Some(state) = app.try_state::<state::AppState>() {
                    *state.startup_path.lock().unwrap() = Some(path);
                }
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to build bruno-rs")
        .run(|app, event| {
            // 退出时清理终端子进程，避免 PowerShell/bash 残留在后台
            if let tauri::RunEvent::Exit = event {
                if let Some(manager) = app.try_state::<terminal::TerminalManager>() {
                    manager.kill_all();
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::startup_window_size;

    #[test]
    fn startup_size_uses_eighty_percent_of_available_area() {
        assert_eq!(startup_window_size((1920.0, 1040.0), (960.0, 600.0), 0.8), (1536.0, 832.0));
        assert_eq!(startup_window_size((2560.0, 1400.0), (960.0, 600.0), 0.8), (2048.0, 1120.0));
    }

    #[test]
    fn startup_size_respects_minimum_and_available_bounds() {
        // 可用区域很小：80% 不足最小尺寸，但仍不超过可用区域
        assert_eq!(startup_window_size((1000.0, 700.0), (960.0, 600.0), 0.8), (960.0, 600.0));
        assert_eq!(startup_window_size((800.0, 500.0), (960.0, 600.0), 0.8), (800.0, 500.0));
    }
}
