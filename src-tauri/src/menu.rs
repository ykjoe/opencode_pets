//! 右键菜单与系统托盘模块。
//!
//! 悬浮宠物窗口没有标题栏与常规界面，所有操作通过右键菜单触发：
//! 设置、查看日志、刷新状态、打开 OpenCode、隐藏宠物、退出。
//! 隐藏后通过系统托盘图标重新显示宠物或退出应用。
//!
//! 右键菜单使用独立的透明无边框小窗口（`menu`，`menu.html`）在光标位置弹出，
//! 而不使用原生弹出菜单：原生菜单在 GTK 下松开右键即被关闭且定位受缩放影响，
//! 独立窗口方案位置精确、跨平台一致且样式可控。

use crate::commands;
use crate::logging;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};

/// 托盘/菜单项 ID：打开设置窗口。
pub const ID_SETTINGS: &str = "pet.settings";
/// 托盘/菜单项 ID：显示宠物。
pub const ID_SHOW: &str = "pet.show";
/// 托盘/菜单项 ID：退出应用。
pub const ID_QUIT: &str = "pet.quit";

/// 右键菜单窗口标签（与 tauri.conf.json 中的 `menu` 窗口一致）。
pub const MENU_WINDOW_LABEL: &str = "menu";

/// 菜单窗口逻辑宽度（与 tauri.conf.json 一致）。
const MENU_WINDOW_WIDTH: f64 = 210.0;
/// 菜单窗口逻辑高度（与 tauri.conf.json 一致）。
const MENU_WINDOW_HEIGHT: f64 = 276.0;

fn menu_item(app: &AppHandle, id: &str, text: &str) -> tauri::Result<MenuItem<tauri::Wry>> {
    MenuItem::with_id(app, id, text, true, None::<&str>)
}

/// 在鼠标位置弹出右键菜单窗口（自动调整以避免超出当前显示器边缘）。
pub fn show_context_menu(app: &AppHandle) -> Result<(), String> {
    let menu_window = app
        .get_webview_window(MENU_WINDOW_LABEL)
        .ok_or_else(|| "菜单窗口未创建".to_string())?;

    let cursor = app.cursor_position().map_err(|e| e.to_string())?;
    let mut x = cursor.x;
    let mut y = cursor.y;

    // 以宠物窗口所在显示器为边界，避免菜单超出屏幕右侧或底部
    if let Some(main) = app.get_webview_window("main")
        && let Ok(Some(monitor)) = main.current_monitor()
    {
        let scale = monitor.scale_factor();
        let menu_w = MENU_WINDOW_WIDTH * scale;
        let menu_h = MENU_WINDOW_HEIGHT * scale;
        let pad = 4.0 * scale;
        let min_x = monitor.position().x as f64 + pad;
        let min_y = monitor.position().y as f64 + pad;
        let max_right = monitor.position().x as f64 + monitor.size().width as f64 - pad;
        let max_bottom = monitor.position().y as f64 + monitor.size().height as f64 - pad;

        if x + menu_w > max_right {
            x = (max_right - menu_w).max(min_x);
        }
        if y + menu_h > max_bottom {
            y = (max_bottom - menu_h).max(min_y);
        }
        x = x.max(min_x);
        y = y.max(min_y);
    }

    menu_window
        .set_position(tauri::PhysicalPosition::new(x, y))
        .map_err(|e| e.to_string())?;
    menu_window.show().map_err(|e| e.to_string())?;
    let _ = menu_window.set_focus();
    // 通知菜单页面“已显示”，用于忽略显示初期的偶发 blur
    let _ = menu_window.emit("menu-shown", ());
    Ok(())
}

/// 隐藏右键菜单窗口。
pub fn hide_menu_window(app: &AppHandle) {
    if let Some(menu_window) = app.get_webview_window(MENU_WINDOW_LABEL) {
        let _ = menu_window.hide();
    }
}

/// 执行菜单动作（由菜单窗口点击条目、托盘菜单或历史菜单事件触发）。
pub fn perform_action(app: &AppHandle, action: &str) {
    match action {
        "settings" => {
            if let Err(e) = commands::open_settings_window(app) {
                logging::log("ERROR", format!("打开设置窗口失败: {e}"));
            }
        }
        "logs" => {
            if let Err(e) = commands::open_logs_window(app) {
                logging::log("ERROR", format!("打开日志窗口失败: {e}"));
            }
        }
        "refresh" => {
            logging::log("INFO", "菜单: 刷新状态");
            let _ = app.emit("pet-refresh", ());
        }
        "open_opencode" => {
            if let Err(e) = commands::pet_open_opencode() {
                logging::log("ERROR", format!("打开 OpenCode 失败: {e}"));
                let _ = app.emit(
                    "pet-notice",
                    serde_json::json!({ "message": "打开 OpenCode 失败，请检查 Desktop / CLI 地址设置" }),
                );
            }
        }
        "hide" => {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.hide();
                logging::log("INFO", "菜单: 隐藏宠物（可通过托盘图标重新显示）");
            }
        }
        "quit" => {
            logging::log("INFO", "菜单: 退出应用");
            app.exit(0);
        }
        other => {
            logging::log("WARN", format!("未处理的菜单动作: {other}"));
        }
    }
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

/// 处理托盘菜单事件。
pub fn handle_menu_event(app: &AppHandle, id: &str) {
    match id {
        ID_SHOW => commands::show_pet_window(app),
        ID_SETTINGS => perform_action(app, "settings"),
        ID_QUIT => perform_action(app, "quit"),
        other => {
            logging::log("WARN", format!("未处理的菜单项: {other}"));
        }
    }
}
