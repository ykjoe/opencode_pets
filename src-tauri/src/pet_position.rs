//! 宠物窗口启动位置与上次退出位置的持久化。
//!
//! 位置保存在状态目录的 `window.json`（`$XDG_STATE_HOME/opencode-pets/window.json`，
//! Windows 为 `%LOCALAPPDATA%\opencode-pets\window.json`），只在窗口实际发生移动
//! （拖拽结束、布局夹紧、退出）时写入，不进入设置界面与 `config.json`。
//!
//! Placement strategy:
//! - 优先恢复到上次退出时的窗口左上角（如果对应显示器仍在线则夹进其工作区）；
//! - 没有历史位置时放在主显示器右下角（留出 24×缩放 的边距）；
//! - WSLg/Wayland 下客户端无法通过 `set_position` 定位顶层窗口，因此借助内嵌的
//!   ASCII-only PowerShell 脚本在 Windows 侧查询/移动 `RAIL_WINDOW`；
//! - 其它原生 Wayland 环境（非 WSLg）受协议限制无法由客户端定位，跳过并按合成器默认位置显示。

use crate::config;
use crate::logging;
use crate::pet_layout;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use tauri::{AppHandle, Manager, PhysicalPosition, WebviewWindow};

/// 状态目录中保存窗口位置的文件名。
const POSITION_FILE: &str = "window.json";
/// 右下角默认边距（逻辑像素，乘以窗口缩放系数）。
const DEFAULT_MARGIN: f64 = 24.0;
/// WSLg 下启动后等待 RAIL 窗口出现的最大重试次数与间隔。
const WSLG_PLACE_RETRIES: usize = 6;
const WSLG_RETRY_MS: u64 = 250;

/// Windows 更新助手脚本（纯 ASCII：Windows PowerShell 5.1 会按 ANSI 读取无 BOM 脚本）。
#[cfg(all(unix, not(target_os = "macos")))]
const WSLG_POSITION_SCRIPT: &str = include_str!("wslg_position.ps1");

/// 最近一次已写入磁盘的位置，避免悬停等不改变位置的布局操作重复写盘。
static LAST_SAVED: LazyLock<Mutex<Option<(i32, i32)>>> = LazyLock::new(|| Mutex::new(None));

fn lock_last_saved() -> std::sync::MutexGuard<'static, Option<(i32, i32)>> {
    LAST_SAVED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// 持久化的窗口左上角物理坐标。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
struct SavedPosition {
    x: i32,
    y: i32,
}

fn position_file_path() -> PathBuf {
    logging::log_dir().join(POSITION_FILE)
}

/// 解析位置文件内容；格式异常时返回 None（不覆盖旧逻辑，按右下角处理）。
fn parse_position(content: &str) -> Option<(i32, i32)> {
    let parsed: SavedPosition = serde_json::from_str(content).ok()?;
    (!parsed.x.is_negative() && !parsed.y.is_negative()).then_some((parsed.x, parsed.y))
}

fn serialize_position(x: i32, y: i32) -> String {
    serde_json::to_string_pretty(&SavedPosition { x, y })
        .unwrap_or_else(|_| format!("{{\"x\":{x},\"y\":{y}}}"))
}

/// 把窗口左上角坐标夹进工作区 `(left, top, right, bottom)`；窗口比工作区大时贴左上角。
fn clamp_to_bounds(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    bounds: (i32, i32, i32, i32),
) -> (i32, i32) {
    let (left, top, right, bottom) = bounds;
    let cx = if width >= right - left {
        left
    } else {
        x.clamp(left, right - width)
    };
    let cy = if height >= bottom - top {
        top
    } else {
        y.clamp(top, bottom - height)
    };
    (cx, cy)
}

/// 读取上次保存的位置，并初始化内存中的「最近写入位置」缓存。
///
/// 必须在启动布局之前调用：这样第一次布局不会用系统默认位置覆盖历史位置。
pub fn load_saved_position() -> Option<(i32, i32)> {
    let position = fs::read_to_string(position_file_path())
        .ok()
        .and_then(|content| parse_position(&content));
    *lock_last_saved() = position;
    position
}

/// 保存窗口左上角物理坐标（与缓存相同时跳过写盘）。
fn save_position_if_changed(x: i32, y: i32) {
    if x < 0 || y < 0 {
        return;
    }
    {
        let mut cached = lock_last_saved();
        if *cached == Some((x, y)) {
            return;
        }
        *cached = Some((x, y));
    }
    let path = position_file_path();
    if let Err(e) = fs::write(&path, serialize_position(x, y)) {
        logging::log(
            "WARN",
            format!("保存宠物窗口位置失败 ({}): {e}", path.display()),
        );
    }
}

/// 是否运行在 WSLg 宿主环境（存在 `/mnt/wslg` 且能找到 Windows PowerShell）。
#[cfg(all(unix, not(target_os = "macos")))]
fn is_wslg() -> bool {
    std::path::Path::new("/mnt/wslg").is_dir() && windows_powershell().is_some()
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
fn is_wslg() -> bool {
    false
}

/// 查找 Windows PowerShell 可执行文件（仅 WSLg 下使用）。
#[cfg(all(unix, not(target_os = "macos")))]
fn windows_powershell() -> Option<PathBuf> {
    for candidate in [
        "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe",
        "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/pwsh.exe",
    ] {
        if std::path::Path::new(candidate).is_file() {
            return Some(PathBuf::from(candidate));
        }
    }
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join("powershell.exe"))
            .find(|path| path.is_file())
    })
}

/// 将内嵌的 WSLg 定位脚本写到状态目录（内容变化时才覆盖）。
#[cfg(all(unix, not(target_os = "macos")))]
fn script_path() -> Option<PathBuf> {
    let dir = logging::log_dir();
    if let Err(e) = fs::create_dir_all(&dir) {
        logging::log("WARN", format!("创建 WSLg 定位脚本目录失败: {e}"));
        return None;
    }
    let path = dir.join("wslg_position.ps1");
    let needs_write = fs::read_to_string(&path)
        .map(|existing| existing != WSLG_POSITION_SCRIPT)
        .unwrap_or(true);
    if needs_write && let Err(e) = fs::write(&path, WSLG_POSITION_SCRIPT) {
        logging::log("WARN", format!("写入 WSLg 定位脚本失败: {e}"));
        return None;
    }
    Some(path)
}

/// 执行一次 Windows 侧定位脚本并返回标准输出（`L,T,W,H`）。
#[cfg(all(unix, not(target_os = "macos")))]
fn run_wslg_script(args: &[&str]) -> Result<String, String> {
    use std::process::{Command, Stdio};

    let ps = windows_powershell().ok_or_else(|| "未找到 Windows PowerShell".to_string())?;
    let script = script_path().ok_or_else(|| "无法写入 WSLg 定位脚本".to_string())?;
    let mut command = Command::new(ps);
    command
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&script);
    for arg in args {
        command.arg(arg);
    }
    let output = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("调用 Windows 定位脚本失败: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "Windows 定位脚本退出码 {}",
            output
                .status
                .code()
                .map(|code| code.to_string())
                .unwrap_or_else(|| "unknown".to_string())
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
fn run_wslg_script(_args: &[&str]) -> Result<String, String> {
    Err("当前平台不支持 WSLg 定位脚本".to_string())
}

/// 解析 `L,T,W,H` 输出。
fn parse_rect(output: &str) -> Option<(i32, i32, i32, i32)> {
    let parts: Vec<i32> = output
        .split(',')
        .map(|item| item.trim().parse::<i32>().ok())
        .collect::<Option<Vec<_>>>()?;
    (parts.len() == 4).then(|| (parts[0], parts[1], parts[2], parts[3]))
}

/// 查询 Windows 侧宠物窗口的位置与尺寸。
fn wslg_get_rect() -> Option<(i32, i32, i32, i32)> {
    run_wslg_script(&["-Mode", "get"])
        .ok()
        .and_then(|out| parse_rect(&out))
}

/// 在 Windows 侧移动宠物窗口（脚本会夹进工作区）。
fn wslg_move(x: i32, y: i32) -> Result<(i32, i32), String> {
    let x = x.to_string();
    let y = y.to_string();
    let out = run_wslg_script(&["-Mode", "move", "-X", &x, "-Y", &y])?;
    parse_rect(&out)
        .map(|(px, py, _, _)| (px, py))
        .ok_or_else(|| format!("无法解析定位脚本输出: {out}"))
}

/// 在 Windows 侧把宠物窗口放到主显示器右下角。
fn wslg_corner(margin: i32) -> Result<(i32, i32), String> {
    let margin = margin.to_string();
    let out = run_wslg_script(&["-Mode", "corner", "-Margin", &margin])?;
    parse_rect(&out)
        .map(|(px, py, _, _)| (px, py))
        .ok_or_else(|| format!("无法解析定位脚本输出: {out}"))
}

/// 当前窗口是否为 Wayland 后端（WSLg 之外的 Wayland 不能由客户端定位）。
#[cfg(all(unix, not(target_os = "macos")))]
fn is_wayland_display(window: &WebviewWindow) -> bool {
    crate::commands::is_wayland_window(window)
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
fn is_wayland_display(_window: &WebviewWindow) -> bool {
    false
}

/// 计算宠物窗口的物理尺寸；窗口尚未映射时回退到布局计算值。
fn physical_window_size(window: &WebviewWindow, scale_factor: f64) -> (i32, i32) {
    if let Ok(size) = window.outer_size()
        && size.width > 0
        && size.height > 0
    {
        return (size.width as i32, size.height as i32);
    }
    let cfg = config::load_config();
    let layout =
        pet_layout::layout_for_options(&pet_layout::LayoutOptions::from_config(&cfg, false));
    (
        (layout.width * scale_factor).round() as i32,
        (layout.height * scale_factor).round() as i32,
    )
}

/// 计算主显示器右下角的默认位置；找不到显示器信息时返回 None。
fn default_corner_position(
    app: &AppHandle,
    window: &WebviewWindow,
    width: i32,
    height: i32,
    scale_factor: f64,
) -> Option<(i32, i32)> {
    let monitor = window
        .primary_monitor()
        .ok()
        .flatten()
        .or_else(|| app.primary_monitor().ok().flatten())
        .or_else(|| window.current_monitor().ok().flatten())?;
    let area = monitor.work_area();
    let margin = (DEFAULT_MARGIN * scale_factor).round() as i32;
    let left = area.position.x;
    let top = area.position.y;
    let right = left + area.size.width as i32;
    let bottom = top + area.size.height as i32;
    Some(clamp_to_bounds(
        right - width - margin,
        bottom - height - margin,
        width,
        height,
        (left, top, right, bottom),
    ))
}

/// 启动时按「上次位置 → 右下角」放置宠物窗口。
///
/// 在 `apply_window_settings`（完成尺寸布局）之后调用；`saved` 是启动布局前读取的历史位置。
/// 不抢焦点、不改变 `always_on_top` 或 `skip_taskbar`。
pub fn restore_or_default(app: &AppHandle, saved: Option<(i32, i32)>) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };

    if is_wslg() {
        let scale_factor = window.scale_factor().unwrap_or(1.0);
        let margin = (DEFAULT_MARGIN * scale_factor).round() as i32;
        std::thread::spawn(move || {
            // 等待 GTK/Weston 完成 RAIL 窗口映射后再向 Windows 侧发送移动请求。
            for attempt in 0..WSLG_PLACE_RETRIES {
                std::thread::sleep(std::time::Duration::from_millis(WSLG_RETRY_MS));
                let result = match saved {
                    Some((x, y)) => wslg_move(x, y),
                    None => wslg_corner(margin),
                };
                match result {
                    Ok((x, y)) => {
                        logging::log(
                            "INFO",
                            format!(
                                "宠物启动位置: {} (WSLg {}, {x},{y})",
                                if saved.is_some() {
                                    "恢复上次位置"
                                } else {
                                    "默认右下角"
                                },
                                if saved.is_some() { "move" } else { "corner" }
                            ),
                        );
                        save_position_if_changed(x, y);
                        return;
                    }
                    Err(e) if attempt + 1 == WSLG_PLACE_RETRIES => {
                        logging::log("WARN", format!("设置 WSLg 宠物启动位置失败: {e}"));
                    }
                    Err(_) => {}
                }
            }
        });
        return;
    }

    if is_wayland_display(&window) {
        logging::log(
            "DEBUG",
            "原生 Wayland 环境不允许客户端定位窗口，使用合成器默认位置",
        );
        return;
    }

    let scale_factor = window.scale_factor().unwrap_or(1.0);
    let (width, height) = physical_window_size(&window, scale_factor);

    let target = saved.and_then(|(x, y)| {
        let monitor = app
            .monitor_from_point(
                x as f64 + width as f64 / 2.0,
                y as f64 + height as f64 / 2.0,
            )
            .ok()
            .flatten();
        monitor.map(|monitor| {
            let area = monitor.work_area();
            let left = area.position.x;
            let top = area.position.y;
            let right = left + area.size.width as i32;
            let bottom = top + area.size.height as i32;
            clamp_to_bounds(x, y, width, height, (left, top, right, bottom))
        })
    });

    let (x, y) = match target {
        Some(pos) => pos,
        None => match default_corner_position(app, &window, width, height, scale_factor) {
            Some(pos) => pos,
            None => return,
        },
    };
    if let Err(e) = window.set_position(PhysicalPosition::new(x, y)) {
        logging::log("WARN", format!("应用宠物启动位置失败 ({x},{y}): {e}"));
        return;
    }
    logging::log(
        "INFO",
        format!(
            "宠物启动位置: {} ({x},{y})",
            if target.is_some() {
                "恢复上次位置"
            } else {
                "默认右下角"
            }
        ),
    );
    save_position_if_changed(x, y);
}

/// 拖拽结束后保存当前位置；WSLg 在后台线程查询 Windows 侧窗口矩形，不阻塞前端。
pub fn save_after_move(window: &WebviewWindow) {
    if is_wslg() {
        std::thread::spawn(|| {
            if let Some((x, y, _, _)) = wslg_get_rect() {
                save_position_if_changed(x, y);
            } else {
                logging::log("WARN", "读取 WSLg 宠物窗口位置失败，未更新保存的位置");
            }
        });
        return;
    }
    if is_wayland_display(window) {
        return;
    }
    if let Ok(pos) = window.outer_position() {
        save_position_if_changed(pos.x, pos.y);
    }
}

/// 布局调整后（原生平台）保存夹紧/补偿后的实际位置。
pub fn save_on_layout_change(app: &AppHandle) {
    if is_wslg() {
        return;
    }
    if let Some(window) = app.get_webview_window("main")
        && !is_wayland_display(&window)
        && let Ok(pos) = window.outer_position()
    {
        save_position_if_changed(pos.x, pos.y);
    }
}

/// 应用退出前保存位置（WSLg 从 Windows 侧查询最新位置）。
pub fn save_on_exit(app: &AppHandle) {
    if is_wslg() {
        match wslg_get_rect() {
            Some((x, y, _, _)) => save_position_if_changed(x, y),
            None => logging::log(
                "WARN",
                "退出时读取 WSLg 宠物窗口位置失败，保留上次保存的位置",
            ),
        }
        return;
    }
    if let Some(window) = app.get_webview_window("main")
        && !is_wayland_display(&window)
        && let Ok(pos) = window.outer_position()
    {
        save_position_if_changed(pos.x, pos.y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_serialized_position_roundtrip() {
        let text = serialize_position(1234, 567);
        assert_eq!(parse_position(&text), Some((1234, 567)));
        assert_eq!(parse_position("{}"), None);
        assert_eq!(parse_position("not json"), None);
        assert_eq!(parse_position(r#"{"x":-1,"y":10}"#), None);
        assert_eq!(parse_position(r#"{"x":1.5,"y":10}"#), None);
    }

    #[test]
    fn parse_rect_reads_wslg_output() {
        assert_eq!(parse_rect("100,200,260,184"), Some((100, 200, 260, 184)));
        assert_eq!(parse_rect(" 1 , 2 , 3 , 4 \r\n"), Some((1, 2, 3, 4)));
        assert_eq!(parse_rect(""), None);
        assert_eq!(parse_rect("1,2,3"), None);
        assert_eq!(parse_rect("1,x,3,4"), None);
    }

    #[test]
    fn clamp_keeps_window_inside_work_area() {
        let bounds = (0, 0, 1920, 1040);
        assert_eq!(clamp_to_bounds(1800, 900, 260, 184, bounds), (1660, 856));
        assert_eq!(clamp_to_bounds(-50, -50, 260, 184, bounds), (0, 0));
        // 窗口比工作区更大时贴左上角
        assert_eq!(clamp_to_bounds(500, 500, 3000, 2000, bounds), (0, 0));
        assert_eq!(
            clamp_to_bounds(1000, 500, 260, 184, (0, 0, 1920, 1040)),
            (1000, 500)
        );
    }

    #[test]
    fn wslg_script_is_ascii_only() {
        #[cfg(all(unix, not(target_os = "macos")))]
        assert!(WSLG_POSITION_SCRIPT.is_ascii());
    }
}
