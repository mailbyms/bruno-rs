//! macOS 原生菜单栏。
//!
//! Windows / Linux 的菜单由前端 `AppTitleBar/AppMenu` 在窗口内自绘；macOS 的
//! 平台惯例是菜单放在屏幕顶部的系统菜单栏，窗口内不放菜单条。因此这里用 Tauri
//! 原生菜单构建一份对等的菜单（文件 / 编辑 / 视图 / 帮助 + 应用子菜单），
//! 自定义项通过事件回推给前端执行，系统级项（撤销、粘贴、全屏等）交给
//! `PredefinedMenuItem`，由 AppKit 直接处理。
//!
//! 本模块在非 macOS 平台也会编译（保证 macOS 代码不被 Windows 开发机遗漏），
//! 只是没有调用点：`build_macos_menu` / `handle_menu_event` 只在 macOS 挂载，
//! 因此统一在这些项上报 dead_code，而不是让它们变成一片 warning。

#![cfg_attr(not(target_os = "macos"), allow(dead_code, unused_imports))]

use std::sync::atomic::Ordering;
use tauri::menu::{AboutMetadata, MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::{AppHandle, Emitter, Manager, Runtime};

/// 需要前端执行的菜单动作。原生菜单项的 id 与前端 `AppMenu` 的 item id 保持一致。
pub const ACTION_OPEN_COLLECTION: &str = "open-collection";
pub const ACTION_PREFERENCES: &str = "preferences";
pub const ACTION_TOGGLE_DEVTOOLS: &str = "toggle-devtools";
pub const ACTION_TOGGLE_ALL_COLLECTIONS: &str = "toggle-all-collections";
pub const ACTION_RESET_ZOOM: &str = "reset-zoom";
pub const ACTION_ZOOM_IN: &str = "zoom-in";
pub const ACTION_ZOOM_OUT: &str = "zoom-out";
pub const ACTION_REPOSITORY: &str = "repository";
pub const ACTION_QUIT: &str = "quit";

const REPOSITORY_URL: &str = "https://github.com/mailbyms/bruno-rs";

/// 构建 macOS 菜单。只有 macOS 会调用它（其他平台由前端自绘），
/// 但函数本身在所有平台都编译，以便 Windows 开发机也能发现 API 变更。
pub fn build_macos_menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<tauri::menu::Menu<R>> {
    let version = app.package_info().version.to_string();
    let about = AboutMetadata {
        name: Some("Bruno RS".to_string()),
        version: Some(version),
        copyright: Some("MIT".to_string()),
        ..Default::default()
    };

    let open_collection = MenuItemBuilder::with_id(ACTION_OPEN_COLLECTION, "打开集合")
        .accelerator("Cmd+O")
        .build(app)?;
    let preferences = MenuItemBuilder::with_id(ACTION_PREFERENCES, "偏好设置")
        .accelerator("Cmd+,")
        .build(app)?;
    let toggle_all_collections =
        MenuItemBuilder::with_id(ACTION_TOGGLE_ALL_COLLECTIONS, "全部展开/全部折叠").build(app)?;
    let devtools = MenuItemBuilder::with_id(ACTION_TOGGLE_DEVTOOLS, "开发者工具")
        .accelerator("Alt+Cmd+I")
        .build(app)?;
    let reset_zoom = MenuItemBuilder::with_id(ACTION_RESET_ZOOM, "重置缩放")
        .accelerator("Cmd+0")
        .build(app)?;
    let zoom_in = MenuItemBuilder::with_id(ACTION_ZOOM_IN, "放大")
        .accelerator("Cmd+=")
        .build(app)?;
    let zoom_out = MenuItemBuilder::with_id(ACTION_ZOOM_OUT, "缩小")
        .accelerator("Cmd+-")
        .build(app)?;
    let repository = MenuItemBuilder::with_id(ACTION_REPOSITORY, "GitHub 仓库").build(app)?;
    // 退出不放给预定义的 quit 项：它直接走 AppKit 的 terminate:，会绕过前端的
    // 「未保存的改动」确认；改用普通菜单项显式绑定 Cmd+Q，菜单点击与快捷键
    // 统一回推给前端的退出流程（与 Windows 关闭窗口 / Alt+F4 一致）。
    let quit = MenuItemBuilder::with_id(ACTION_QUIT, "退出 Bruno RS")
        .accelerator("Cmd+Q")
        .build(app)?;

    // 预定义项默认是英文，这里显式给中文文案，和 Windows 自绘菜单保持一致
    let app_menu = SubmenuBuilder::new(app, "Bruno RS")
        .about_with_text("关于 Bruno RS", Some(about))
        .separator()
        .services_with_text("服务")
        .separator()
        .hide_with_text("隐藏 Bruno RS")
        .hide_others_with_text("隐藏其他")
        .show_all_with_text("显示全部")
        .separator()
        .item(&quit)
        .build()?;

    let file_menu = SubmenuBuilder::new(app, "文件")
        .item(&open_collection)
        .item(&preferences)
        .build()?;

    // 编辑菜单全部用系统预定义项：撤销 / 复制 / 粘贴等依赖 AppKit 的响应链，
    // 自绘回调在这里既拿不到焦点控件，也无法正确作用于输入框。
    let edit_menu = SubmenuBuilder::new(app, "编辑")
        .undo_with_text("撤销")
        .redo_with_text("重做")
        .separator()
        .cut_with_text("剪切")
        .copy_with_text("复制")
        .paste_with_text("粘贴")
        .select_all_with_text("全选")
        .build()?;

    let view_menu = SubmenuBuilder::new(app, "视图")
        .item(&toggle_all_collections)
        .separator()
        .item(&devtools)
        .separator()
        .item(&reset_zoom)
        .item(&zoom_in)
        .item(&zoom_out)
        .separator()
        .fullscreen_with_text("全屏")
        .build()?;

    let help_menu = SubmenuBuilder::new(app, "帮助").item(&repository).build()?;

    MenuBuilder::new(app)
        .item(&app_menu)
        .item(&file_menu)
        .item(&edit_menu)
        .item(&view_menu)
        .item(&help_menu)
        .build()
}

/// 处理菜单点击：能交给系统处理的项不会走到这里；这里只负责把应用自己的动作
/// 转成前端事件，或在 Rust 侧直接打开外链。
pub fn handle_menu_event<R: Runtime>(app: &AppHandle<R>, event: tauri::menu::MenuEvent) {
    let id = event.id().0.as_str();
    match id {
        ACTION_OPEN_COLLECTION => {
            let _ = app.emit("main:open-collection", ());
        }
        ACTION_PREFERENCES => {
            let _ = app.emit("main:open-preferences", ());
        }
        // 缩放与开发者工具交给前端：缩放要同步 `display.zoomPercentage` 偏好，
        // 只改 webview 不改偏好会让设置页与菜单状态对不上。
        ACTION_TOGGLE_DEVTOOLS
        | ACTION_TOGGLE_ALL_COLLECTIONS
        | ACTION_RESET_ZOOM
        | ACTION_ZOOM_IN
        | ACTION_ZOOM_OUT => {
            let _ = app.emit("main:menu-command", id);
        }
        ACTION_REPOSITORY => {
            let _ = tauri_plugin_opener::open_url(REPOSITORY_URL, None::<&str>);
        }
        ACTION_QUIT => emit_quit_request(app),
        _ => {}
    }
}

/// Cmd+Q / 菜单「退出 Bruno RS」：与窗口关闭走同一条「先确认草稿再退出」的流程。
/// 前端还没就绪（启动中、JS 挂了）时事件没人接，直接退出，避免应用退不掉。
fn emit_quit_request<R: Runtime>(app: &AppHandle<R>) {
    let ui_ready = app
        .try_state::<crate::state::AppState>()
        .map(|state| state.ui_ready.load(Ordering::SeqCst))
        .unwrap_or(false);
    if ui_ready {
        let _ = app.emit("main:start-quit-flow", ());
    } else {
        app.exit(0);
    }
}
