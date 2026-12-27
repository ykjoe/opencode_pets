//! 强制保持宠物窗口置顶。
//!
//! 仅依赖系统窗口标志（`always_on_top`）时，其他置顶窗口或全屏/抢占式窗口仍可能把宠物
//! 盖住，而且 Tauri 在已置顶状态下再次调用 `set_always_on_top(true)` 不会重新抬升层级。
//! 这里启动一个低频后台线程，在“窗口置顶”开启时周期性地把可见的宠物窗口重新放到
//! 置顶组最上层（不抢焦点）；如果右键菜单正在显示，则先抬宠物再把菜单抬到宠物之上。
//! 设置里关闭“窗口置顶”后线程不再做任何抬升。
//!
//! WSLg 特殊处理：WSLg 的 Linux 窗口是 Windows 宿主 `msrdc.exe` 的 RAIL 窗口，Weston
//! 不支持 `_NET_WM_STATE_ABOVE`，Linux 侧的 GTK 置顶与 `raise()` 都无效。此时额外通过
//! 内嵌的 PowerShell 脚本在 Windows 侧为“OpenCode Pets”/“OpenCode Pets Menu”窗口调用
//! `SetWindowPos(HWND_TOPMOST)`，关闭置顶或退出时再清除 topmost 并停止守护进程。

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Manager, WebviewWindow};

/// 周期抬升间隔（毫秒）。足够低频，同时在其它窗口抢置顶后能很快恢复。
const TICK_MS: u64 = 600;

/// 是否启用“窗口置顶”强制保持（由配置的 `always_on_top` 同步）。
static ALWAYS_ON_TOP_ENABLED: AtomicBool = AtomicBool::new(false);

/// 当前是否启用“窗口置顶”强制保持。
pub fn is_enabled() -> bool {
    ALWAYS_ON_TOP_ENABLED.load(Ordering::SeqCst)
}

/// 更新是否启用置顶保持。
pub fn set_enabled(enabled: bool) {
    let was_enabled = ALWAYS_ON_TOP_ENABLED.swap(enabled, Ordering::SeqCst);
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if enabled {
            wslg::start_watcher();
        } else if was_enabled {
            wslg::stop_watcher(true);
        }
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    let _ = was_enabled;
}

/// 立即把指定窗口抬到置顶最上层（不激活、不抢焦点）。
pub fn promote(window: &WebviewWindow) {
    raise_topmost(window);
    #[cfg(all(unix, not(target_os = "macos")))]
    if ALWAYS_ON_TOP_ENABLED.load(Ordering::SeqCst) {
        // 宠物隐藏超过守护进程自动退出时间后重新显示时，确保 WSLg 置顶守护仍在运行。
        wslg::start_watcher();
    }
}

/// 应用退出时停止 WSLg 置顶守护进程（不改变其他窗口状态）。
pub fn shutdown() {
    #[cfg(all(unix, not(target_os = "macos")))]
    wslg::stop_watcher(false);
}

/// 启动周期性置顶保持线程。
pub fn start(app: &AppHandle) {
    #[cfg(all(unix, not(target_os = "macos")))]
    if ALWAYS_ON_TOP_ENABLED.load(Ordering::SeqCst) {
        wslg::start_watcher();
    }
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
    let main_visible = app
        .get_webview_window("main")
        .is_some_and(|main| main.is_visible().unwrap_or(false));
    if main_visible {
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            // 守护进程在宠物隐藏超过约 15 秒后会自行退出；宠物重新可见时由周期线程确保其恢复，
            // 而不仅仅依赖 show_pet_window/promote。
            wslg::start_watcher();
        }
        if let Some(main) = app.get_webview_window("main") {
            raise_topmost(&main);
        }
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

/// WSLg（Windows Subsystem for Linux GUI）宿主窗口置顶桥接。
///
/// WSLg 中每个 Linux 窗口对应 Windows 侧 `msrdc.exe` 的一个 `RAIL_WINDOW`；其窗口标题
/// 为 `<标题> (<发行版名>)`，例如 `OpenCode Pets (Ubuntu-22.04)`。仅在检测到 WSLg 且
/// 能找到 Windows PowerShell 时启用，原生 Linux / Windows / macOS 不受影响。
#[cfg(all(unix, not(target_os = "macos")))]
mod wslg {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::sync::Mutex;

    /// 内嵌的置顶脚本；运行时写入状态目录再交给 Windows PowerShell 执行。
    const SCRIPT: &str = include_str!("wslg_topmost.ps1");

    static WATCHER: Mutex<Option<Child>> = Mutex::new(None);

    fn lock_watcher() -> std::sync::MutexGuard<'static, Option<Child>> {
        WATCHER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// 仅在 WSLg 且存在可用的 Windows PowerShell 时返回其路径。
    fn windows_powershell() -> Option<PathBuf> {
        if !Path::new("/mnt/wslg").is_dir() {
            return None;
        }
        for candidate in [
            "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe",
            "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/pwsh.exe",
        ] {
            if Path::new(candidate).is_file() {
                return Some(PathBuf::from(candidate));
            }
        }
        std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|dir| dir.join("powershell.exe"))
                .find(|path| path.is_file())
        })
    }

    /// 把内嵌脚本写到状态目录（内容变化时覆盖），返回可供 PowerShell 读取的路径。
    fn script_path() -> Option<PathBuf> {
        let dir = crate::logging::log_dir();
        if let Err(e) = fs::create_dir_all(&dir) {
            crate::logging::log("WARN", format!("创建 WSLg 置顶脚本目录失败: {e}"));
            return None;
        }
        let path = dir.join("wslg_topmost.ps1");
        let needs_write = match fs::read_to_string(&path) {
            Ok(existing) => existing != SCRIPT,
            Err(_) => true,
        };
        if needs_write && let Err(e) = fs::write(&path, SCRIPT) {
            crate::logging::log("WARN", format!("写入 WSLg 置顶脚本失败: {e}"));
            return None;
        }
        Some(path)
    }

    fn powershell_command(ps: &Path, script: &Path, mode: &str) -> Command {
        let mut command = Command::new(ps);
        command
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(script)
            .args(["-Mode", mode])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    /// 确保 WSLg 置顶守护进程在运行。
    pub fn start_watcher() {
        let Some(ps) = windows_powershell() else {
            return;
        };
        let Some(script) = script_path() else {
            return;
        };
        let mut slot = lock_watcher();
        if let Some(child) = slot.as_mut() {
            if matches!(child.try_wait(), Ok(None)) {
                return;
            }
            *slot = None;
        }
        match powershell_command(&ps, &script, "watch").spawn() {
            Ok(child) => {
                *slot = Some(child);
                crate::logging::log("INFO", "已启用 WSLg 宿主窗口置顶守护");
            }
            Err(e) => {
                crate::logging::log("WARN", format!("启动 WSLg 置顶守护失败: {e}"));
            }
        }
    }

    /// 停止 WSLg 置顶守护；`clear_topmost` 为真时在 Windows 侧清除宠物窗口的 topmost。
    pub fn stop_watcher(clear_topmost: bool) {
        if let Some(mut child) = lock_watcher().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if !clear_topmost {
            return;
        }
        let Some(ps) = windows_powershell() else {
            return;
        };
        let Some(script) = script_path() else {
            return;
        };
        if let Err(e) = powershell_command(&ps, &script, "clear").spawn() {
            crate::logging::log("WARN", format!("清除 WSLg 窗口置顶失败: {e}"));
        }
    }
}
