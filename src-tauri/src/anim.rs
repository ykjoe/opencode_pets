//! 宠物动画时钟：在内置 WebM 动画播放期间向后端主窗口发送 `pet-anim-tick` 事件。
//!
//! 部分 Linux WebKitGTK/WSLg 环境会挂起页面的 `requestAnimationFrame`、`setTimeout`
//! 与 `setInterval`，只保留事件回调。因此动画不能靠页面定时器驱动：前端在需要播放
//! 内置动画时调用 [`pet_anim_set_active`] 打开时钟，Rust 线程以约 30Hz 发送 tick，
//! 前端收到事件后按时间戳选帧并绘制；切到自定义形象或降级 GIF 时关闭时钟，线程进入
//! 等待，不产生空转事件。

use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter};

/// tick 间隔（约 30Hz，介于 24fps 视频帧率与 33Hz 上限之间，保证每帧都能被调度到）。
const TICK_INTERVAL: Duration = Duration::from_millis(30);
/// 前端监听的动画时钟事件名。
const TICK_EVENT: &str = "pet-anim-tick";
/// 只有悬浮宠物所在的主窗口需要动画时钟。
const PET_WINDOW_LABEL: &str = "main";

/// 是否正在播放内置动画，以及用于唤醒/挂起线程的条件变量。
fn state() -> &'static (Mutex<bool>, Condvar) {
    static STATE: OnceLock<(Mutex<bool>, Condvar)> = OnceLock::new();
    STATE.get_or_init(|| (Mutex::new(false), Condvar::new()))
}

/// 更新动画时钟的激活状态。由前端 `pet_anim_set_active` 调用。
pub fn set_active(active: bool) {
    let (lock, ready) = state();
    let mut enabled = match lock.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if *enabled == active {
        return;
    }
    *enabled = active;
    if active {
        ready.notify_all();
    }
}

/// 启动后台动画时钟线程。非激活期间阻塞在条件变量上，不发送事件。
pub fn start(app: &AppHandle) {
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("pet-anim-tick".into())
        .spawn(move || {
            let (lock, ready) = state();
            loop {
                let mut active = match lock.lock() {
                    Ok(guard) => guard,
                    Err(poisoned) => poisoned.into_inner(),
                };
                while !*active {
                    active = match ready.wait(active) {
                        Ok(guard) => guard,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                }
                drop(active);

                let _ = app.emit_to(PET_WINDOW_LABEL, TICK_EVENT, ());
                std::thread::sleep(TICK_INTERVAL);
            }
        });
    if let Err(e) = spawned {
        crate::logging::log("WARN", format!("启动宠物动画时钟线程失败: {e}"));
    }
}

/// 由前端调用：开始/停止向宠物窗口发送动画 tick。
#[tauri::command]
pub fn pet_anim_set_active(active: bool) {
    set_active(active);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_flag_follows_command_state() {
        set_active(true);
        assert!(*state().0.lock().unwrap_or_else(|e| e.into_inner()));
        set_active(false);
        assert!(!*state().0.lock().unwrap_or_else(|e| e.into_inner()));
    }
}
