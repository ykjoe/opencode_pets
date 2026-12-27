//! 右键菜单与系统托盘模块。
//!
//! 悬浮宠物窗口没有标题栏与常规界面，所有操作通过右键菜单触发：
//! 打开 OpenCode、查看日志、刷新状态、置顶/取消置顶、设置、隐藏宠物、退出。
//! 隐藏后通过系统托盘图标重新显示宠物或退出应用；托盘图标的右键菜单与宠物右键菜单
//! 提供完全相同的条目与动作（打开 OpenCode / 查看日志 / 刷新状态 / 置顶或取消置顶 / 设置… / 隐藏宠物 / 退出）。
//!
//! 宠物右键菜单使用独立的透明无边框小窗口（`menu`，`menu.html`）在点击位置弹出，
//! 而不使用原生弹出菜单：原生菜单在 GTK 下松开右键即被关闭且定位受缩放影响，
//! 独立窗口方案位置精确、跨平台一致且样式可控。

use crate::commands;
use crate::logging;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};

/// 托盘菜单项 ID：打开设置窗口。
pub const ID_SETTINGS: &str = "pet.action.settings";
/// 托盘菜单项 ID：查看日志。
pub const ID_LOGS: &str = "pet.action.logs";
/// 托盘菜单项 ID：刷新状态。
pub const ID_REFRESH: &str = "pet.action.refresh";
/// 托盘菜单项 ID：打开 OpenCode。
pub const ID_OPEN_OPENCODE: &str = "pet.action.open_opencode";
/// 托盘菜单项 ID：置顶 / 取消置顶。
pub const ID_TOGGLE_TOPMOST: &str = "pet.action.toggle_topmost";
/// 托盘菜单项 ID：隐藏宠物。
pub const ID_HIDE: &str = "pet.action.hide";
/// 托盘菜单项 ID：退出应用。
pub const ID_QUIT: &str = "pet.action.quit";

/// 右键菜单窗口标签（与 tauri.conf.json 中的 `menu` 窗口一致）。
pub const MENU_WINDOW_LABEL: &str = "menu";

/// 菜单窗口逻辑宽度（与 tauri.conf.json 一致）。
const MENU_WINDOW_WIDTH: f64 = 210.0;
/// 菜单窗口逻辑高度（与 tauri.conf.json 一致，刚好容纳 7 个条目与 3 条分隔线）。
const MENU_WINDOW_HEIGHT: f64 = 266.0;

fn menu_item(app: &AppHandle, id: &str, text: &str) -> tauri::Result<MenuItem<tauri::Wry>> {
    MenuItem::with_id(app, id, text, true, None::<&str>)
}

/// 在点击位置弹出右键菜单窗口（自动调整以避免超出当前显示器边缘）。
///
/// `client_x` / `client_y` / `dpr` 来自宠物前端 `contextmenu` 事件，用来把菜单左上角
/// 精确对齐到实际点击点（主窗口物理位置 + 点击点 CSS 坐标 × 缩放）；未提供时回退到
/// 系统光标位置。
pub fn show_context_menu(
    app: &AppHandle,
    client_x: Option<f64>,
    client_y: Option<f64>,
    dpr: Option<f64>,
) -> Result<(), String> {
    let menu_window = app
        .get_webview_window(MENU_WINDOW_LABEL)
        .ok_or_else(|| "菜单窗口未创建".to_string())?;

    let mut x;
    let mut y;
    if let (Some(cx), Some(cy)) = (client_x, client_y)
        && cx.is_finite()
        && cy.is_finite()
        && let Some(main) = app.get_webview_window("main")
        && let Ok(origin) = main.inner_position().or_else(|_| main.outer_position())
    {
        let scale = dpr
            .filter(|s| s.is_finite() && *s > 0.0)
            .or_else(|| main.scale_factor().ok())
            .unwrap_or(1.0);
        x = origin.x as f64 + cx * scale;
        y = origin.y as f64 + cy * scale;
    } else {
        // 兜底：使用系统光标位置（物理像素）
        let cursor = app.cursor_position().map_err(|e| e.to_string())?;
        x = cursor.x;
        y = cursor.y;
    }

    // 以点击点所在显示器的工作区为边界（避开任务栏），靠近右/下边缘时向内收。
    let monitor = app.monitor_from_point(x, y).ok().flatten().or_else(|| {
        app.get_webview_window("main")
            .and_then(|main| main.current_monitor().ok().flatten())
    });
    if let Some(monitor) = monitor {
        let scale = monitor.scale_factor();
        let menu_w = MENU_WINDOW_WIDTH * scale;
        let menu_h = MENU_WINDOW_HEIGHT * scale;
        let pad = 4.0 * scale;
        let area = monitor.work_area();
        let min_x = area.position.x as f64 + pad;
        let min_y = area.position.y as f64 + pad;
        let max_right = area.position.x as f64 + area.size.width as f64 - pad;
        let max_bottom = area.position.y as f64 + area.size.height as f64 - pad;

        if x + menu_w > max_right {
            x = (max_right - menu_w).max(min_x);
        }
        if y + menu_h > max_bottom {
            y = (max_bottom - menu_h).max(min_y);
        }
        x = x.max(min_x);
        y = y.max(min_y);
    }

    let _ = menu_window.set_skip_taskbar(true);
    let _ = menu_window.set_always_on_top(true);
    menu_window
        .set_position(tauri::PhysicalPosition::new(x, y))
        .map_err(|e| e.to_string())?;
    menu_window.show().map_err(|e| e.to_string())?;
    let _ = menu_window.set_focus();
    // 菜单显示后再次确认位置并抬到置顶最上层（避免部分窗口管理器忽略隐藏窗口的移动）
    let _ = menu_window.set_position(tauri::PhysicalPosition::new(x, y));
    crate::always_on_top::promote(&menu_window);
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
        "toggle_topmost" => match commands::toggle_always_on_top(app) {
            Ok(pinned) => logging::log(
                "INFO",
                format!("菜单: 窗口置顶已{}", if pinned { "开启" } else { "关闭" }),
            ),
            Err(e) => {
                logging::log("ERROR", format!("切换窗口置顶失败: {e}"));
                let _ = app.emit(
                    "pet-notice",
                    serde_json::json!({ "message": "切换窗口置顶失败，请查看日志" }),
                );
            }
        },
        "open_opencode" => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = commands::pet_open_opencode().await {
                    logging::log("ERROR", format!("打开 OpenCode 失败: {e}"));
                    let _ = app.emit(
                        "pet-notice",
                        serde_json::json!({ "message": "打开 OpenCode 失败，请检查 Desktop / CLI 地址设置" }),
                    );
                }
            });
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

/// 按当前配置构建托盘右键菜单；置顶项文案随 `always_on_top` 在「置顶 / 取消置顶」间切换。
fn build_tray_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let pinned = crate::config::load_config().always_on_top;
    let settings = menu_item(app, ID_SETTINGS, "设置…")?;
    let logs = menu_item(app, ID_LOGS, "查看日志")?;
    let refresh = menu_item(app, ID_REFRESH, "刷新状态")?;
    let open_opencode = menu_item(app, ID_OPEN_OPENCODE, "打开 OpenCode")?;
    let toggle_topmost = menu_item(
        app,
        ID_TOGGLE_TOPMOST,
        if pinned { "取消置顶" } else { "置顶" },
    )?;
    let hide = menu_item(app, ID_HIDE, "隐藏宠物")?;
    let quit = menu_item(app, ID_QUIT, "退出")?;
    Menu::with_items(
        app,
        &[
            &open_opencode,
            &logs,
            &refresh,
            &toggle_topmost,
            &PredefinedMenuItem::separator(app)?,
            &settings,
            &PredefinedMenuItem::separator(app)?,
            &hide,
            &quit,
        ],
    )
}

/// 重建并替换托盘菜单（配置中的置顶状态变化后调用，保证菜单文案同步）。
pub fn refresh_tray_menu(app: &AppHandle) {
    let Some(tray) = app.tray_by_id("pet-tray") else {
        return;
    };
    match build_tray_menu(app) {
        Ok(menu) => {
            if let Err(e) = tray.set_menu(Some(menu)) {
                logging::log("WARN", format!("更新托盘菜单失败: {e}"));
            }
        }
        Err(e) => logging::log("WARN", format!("构建托盘菜单失败: {e}")),
    }
}

/// 初始化系统托盘：左键点击显示宠物，右键菜单与宠物右键菜单条目一致。
pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let menu = build_tray_menu(app)?;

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

/// 处理托盘菜单事件：与宠物右键菜单执行相同动作。
pub fn handle_menu_event(app: &AppHandle, id: &str) {
    let action = match id {
        ID_SETTINGS => "settings",
        ID_LOGS => "logs",
        ID_REFRESH => "refresh",
        ID_OPEN_OPENCODE => "open_opencode",
        ID_TOGGLE_TOPMOST => "toggle_topmost",
        ID_HIDE => "hide",
        ID_QUIT => "quit",
        other => {
            logging::log("WARN", format!("未处理的菜单项: {other}"));
            return;
        }
    };
    perform_action(app, action);
}
