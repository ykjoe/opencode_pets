//! 强制保持宠物窗口置顶。
//!
//! 仅依赖系统窗口标志（`always_on_top`）时，其他置顶窗口或全屏/抢占式窗口仍可能把宠物
//! 盖住，而且 Tauri 在已置顶状态下再次调用 `set_always_on_top(true)` 不会重新抬升层级。
//! 这里启动一个低频后台线程，在“窗口置顶”开启时周期性地把可见的宠物窗口重新放到
//! 置顶组最上层（不抢焦点）；如果右键菜单正在显示，则先抬宠物再把菜单抬到宠物之上。
//! 设置里关闭“窗口置顶”后线程不再做任何抬升。

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Manager, WebviewWindow};

/// 周期抬升间隔（毫秒）。足够低频，同时在其它窗口抢置顶后能很快恢复。
const TICK_MS: u64 = 600;

/// 是否启用“窗口置顶”强制保持（由配置的 `always_on_top` 同步）。
static ALWAYS_ON_TOP_ENABLED: AtomicBool = AtomicBool::new(true);

/// 更新是否启用置顶保持。
pub fn set_enabled(enabled: bool) {
    ALWAYS_ON_TOP_ENABLED.store(enabled, Ordering::SeqCst);
}

/// 立即把指定窗口抬到置顶最上层（不激活、不抢焦点）。
pub fn promote(window: &WebviewWindow) {
    raise_topmost(window);
}

/// 启动周期性置顶保持线程。
pub fn start(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(TICK_MS));
            if !ALWAYS_ON_TOP_ENABLED.load(Ordering::SeqCst) {
                continue;
            }
            let app_for_main = app.clone();
            let _ = app.run_on_main_thread(move || enforce(&app_for_main));
        }
    });
}

fn enforce(app: &AppHandle) {
    if let Some(main) = app.get_webview_window("main")
        && main.is_visible().unwrap_or(false)
    {
        raise_topmost(&main);
    }
    if let Some(menu) = app.get_webview_window(crate::menu::MENU_WINDOW_LABEL)
        && menu.is_visible().unwrap_or(false)
    {
        // 菜单显示在宠物窗口之上，必须在宠物之后抬升。
        raise_topmost(&menu);
    }
}

#[cfg(windows)]
fn raise_topmost(window: &WebviewWindow) {
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SetWindowPos,
    };
    let _ = window.set_always_on_top(true);
    if let Ok(hwnd) = window.hwnd() {
        // 即使窗口已是 WS_EX_TOPMOST，SetWindowPos(HWND_TOPMOST) 仍会把窗口放到置顶组顶部。
        let _ = unsafe {
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            )
        };
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn raise_topmost(window: &WebviewWindow) {
    use gtk::prelude::*;
    let _ = window.set_always_on_top(true);
    if let Ok(gtk_window) = window.gtk_window() {
        gtk_window.set_keep_above(true);
        if let Some(gdk_window) = gtk_window.window() {
            gdk_window.raise();
        }
    }
}

#[cfg(target_os = "macos")]
fn raise_topmost(window: &WebviewWindow) {
    let _ = window.set_always_on_top(true);
}
