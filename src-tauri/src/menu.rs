//! 右键菜单与系统托盘模块。
//!
//! 悬浮宠物窗口没有标题栏与常规界面，所有操作通过原生右键菜单触发：
//! 设置、查看日志、刷新状态、打开 OpenCode、隐藏宠物、退出。
//! 隐藏后通过系统托盘图标重新显示宠物或退出应用。

use crate::commands;
use crate::logging;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

/// 菜单项 ID：打开设置窗口。
pub const ID_SETTINGS: &str = "pet.settings";
/// 菜单项 ID：打开日志窗口。
pub const ID_LOGS: &str = "pet.logs";
/// 菜单项 ID：立即刷新状态。
pub const ID_REFRESH: &str = "pet.refresh";
/// 菜单项 ID：在浏览器中打开 OpenCode。
pub const ID_OPEN_OPENCODE: &str = "pet.open_opencode";
/// 菜单项 ID：隐藏宠物。
pub const ID_HIDE: &str = "pet.hide";
/// 菜单项 ID：显示宠物。
pub const ID_SHOW: &str = "pet.show";
/// 菜单项 ID：退出应用。
pub const ID_QUIT: &str = "pet.quit";

fn menu_item(app: &AppHandle, id: &str, text: &str) -> tauri::Result<MenuItem<tauri::Wry>> {
    MenuItem::with_id(app, id, text, true, None::<&str>)
}

/// 在鼠标位置弹出宠物右键菜单。
pub fn show_context_menu(window: &WebviewWindow) -> tauri::Result<()> {
    let app = window.app_handle();
    let settings = menu_item(app, ID_SETTINGS, "设置…")?;
    let logs = menu_item(app, ID_LOGS, "查看日志")?;
    let refresh = menu_item(app, ID_REFRESH, "刷新状态")?;
    let open_opencode = menu_item(app, ID_OPEN_OPENCODE, "打开 OpenCode")?;
    let hide = menu_item(app, ID_HIDE, "隐藏宠物")?;
    let quit = menu_item(app, ID_QUIT, "退出")?;

    let menu = Menu::with_items(
        app,
        &[
            &settings,
            &logs,
            &refresh,
            &PredefinedMenuItem::separator(app)?,
            &open_opencode,
            &PredefinedMenuItem::separator(app)?,
            &hide,
            &quit,
        ],
    )?;

    window.popup_menu(&menu)
}

/// 初始化系统托盘：左键点击显示宠物，右键菜单提供显示/设置/退出。
pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let show = menu_item(app, ID_SHOW, "显示宠物")?;
    let settings = menu_item(app, ID_SETTINGS, "设置…")?;
    let quit = menu_item(app, ID_QUIT, "退出")?;
    let menu = Menu::with_items(
        app,
        &[
            &show,
            &settings,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;

    let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/icon.png"))?;
    TrayIconBuilder::with_id("pet-tray")
        .icon(icon)
        .tooltip("OpenCode Pets")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                commands::show_pet_window(tray.app_handle());
            }
        })
        .build(app)?;

    Ok(())
}

/// 处理右键菜单与托盘菜单事件。
pub fn handle_menu_event(app: &AppHandle, id: &str) {
    match id {
        ID_SETTINGS => {
            if let Err(e) = commands::open_settings_window(app) {
                logging::log("ERROR", format!("打开设置窗口失败: {e}"));
            }
        }
        ID_LOGS => {
            if let Err(e) = commands::open_logs_window(app) {
                logging::log("ERROR", format!("打开日志窗口失败: {e}"));
            }
        }
        ID_REFRESH => {
            logging::log("INFO", "菜单: 刷新状态");
            let _ = app.emit("pet-refresh", ());
        }
        ID_OPEN_OPENCODE => {
            if let Err(e) = commands::pet_open_opencode(app.clone()) {
                logging::log("ERROR", format!("打开 OpenCode 失败: {e}"));
                let _ = app.emit(
                    "pet-notice",
                    serde_json::json!({ "message": "打开 OpenCode 失败，请检查服务器配置" }),
                );
            }
        }
        ID_HIDE => {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.hide();
                logging::log("INFO", "菜单: 隐藏宠物（可通过托盘图标重新显示）");
            }
        }
        ID_SHOW => {
            commands::show_pet_window(app);
        }
        ID_QUIT => {
            logging::log("INFO", "菜单: 退出应用");
            app.exit(0);
        }
        other => {
            logging::log("WARN", format!("未处理的菜单项: {other}"));
        }
    }
}
