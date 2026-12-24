//! 宠物悬浮窗口的布局计算与缩放应用。
//!
//! 窗口内从上到下依次是：正上方的单行任务状态气泡（固定高度）、宠物本体、正下方的悬停
//! 信息弹窗（固定高度）。前端用同一套 `--pet-scale` 缩放宠物盒，后端按这里的常量计算窗口
//! 逻辑尺寸；缩放变化时以「宠物本体中心」为锚点调整窗口位置与大小，避免宠物在屏幕上跳动。
//! 宠物窗口始终 `skip_taskbar`，不在任务栏留下窗口条目，只保留托盘图标。

use crate::logging;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition};

/// 缩放为 1.0 时宠物盒的边长（逻辑像素，与 `style.css` 中的基准尺寸一致）。
pub const PET_BASE_SIZE: f64 = 152.0;
/// 宠物正上方单行状态气泡占用的高度（逻辑像素，与 `style.css` 的 `.status-slot` 一致）。
pub const BUBBLE_AREA_HEIGHT: f64 = 34.0;
/// 宠物正下方悬停弹窗占用的高度（逻辑像素，与 `style.css` 的 `.hover-slot` 一致）。
pub const HOVER_AREA_HEIGHT: f64 = 88.0;
/// 宠物缩放下限（50%）。
pub const MIN_PET_SCALE: f64 = 0.5;
/// 宠物缩放上限（200%）。
pub const MAX_PET_SCALE: f64 = 2.0;
/// 窗口最小宽度（逻辑像素），保证缩小时状态气泡与悬停弹窗仍有足够宽度。
pub const MIN_WINDOW_WIDTH: f64 = 260.0;
/// 宠物盒两侧的额外宽度（逻辑像素），用于容纳悬停弹窗与状态气泡。
pub const WINDOW_SIDE_EXTRA: f64 = 72.0;

/// 最近一次已应用的缩放；0 表示尚未应用（首次启动时按默认 1.0 的布局计算旧中心）。
static APPLIED_SCALE_BITS: AtomicU64 = AtomicU64::new(0);

/// 把缩放夹到允许范围并保留两位小数；非有限值回退为 1.0。
pub fn normalize_pet_scale(scale: f64) -> f64 {
    if !scale.is_finite() {
        return 1.0;
    }
    (scale.clamp(MIN_PET_SCALE, MAX_PET_SCALE) * 100.0).round() / 100.0
}

/// 指定缩放下的窗口逻辑尺寸与宠物本体中心。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PetLayout {
    /// 规范化后的缩放。
    pub scale: f64,
    /// 窗口逻辑宽度。
    pub width: f64,
    /// 窗口逻辑高度。
    pub height: f64,
    /// 宠物盒逻辑边长。
    pub body_size: f64,
    /// 宠物本体中心相对窗口左上角的 X 坐标。
    pub body_center_x: f64,
    /// 宠物本体中心相对窗口左上角的 Y 坐标。
    pub body_center_y: f64,
}

/// 按缩放计算窗口布局；宽度至少为 [`MIN_WINDOW_WIDTH`]，高度包含上下两个功能区域。
pub fn layout_for_scale(scale: f64) -> PetLayout {
    let scale = normalize_pet_scale(scale);
    let body_size = (PET_BASE_SIZE * scale).round();
    let width = (body_size + WINDOW_SIDE_EXTRA)
        .max(MIN_WINDOW_WIDTH)
        .round();
    let height = (body_size + BUBBLE_AREA_HEIGHT + HOVER_AREA_HEIGHT).round();
    PetLayout {
        scale,
        width,
        height,
        body_size,
        body_center_x: width / 2.0,
        body_center_y: BUBBLE_AREA_HEIGHT + body_size / 2.0,
    }
}

/// 应用宠物缩放到主窗口：调整窗口大小并保持宠物本体在屏幕上的中心位置不变。
///
/// 结果会夹到窗口所在显示器的工作区内，避免放大后窗口跑出屏幕；不抢焦点、不改变
/// `skip_taskbar`（任务栏始终不显示宠物窗口）。
pub fn apply_pet_window_layout(app: &AppHandle, scale: f64) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let layout = layout_for_scale(scale);
    let factor = window.scale_factor().unwrap_or(1.0);

    // 首次应用前，配置文件中的窗口尺寸就是 1.0 缩放的布局，因此旧中心按默认布局计算。
    let applied = f64::from_bits(APPLIED_SCALE_BITS.load(Ordering::SeqCst));
    let old = if applied > 0.0 {
        layout_for_scale(applied)
    } else {
        layout_for_scale(1.0)
    };

    let origin = window.outer_position().ok();
    let mut x = origin.map(|p| p.x as f64).unwrap_or(0.0);
    let mut y = origin.map(|p| p.y as f64).unwrap_or(0.0);
    if origin.is_some() {
        x += (old.body_center_x - layout.body_center_x) * factor;
        y += (old.body_center_y - layout.body_center_y) * factor;
    }

    // 以新窗口中心所在显示器为边界，把整个窗口夹进工作区。
    let win_w = layout.width * factor;
    let win_h = layout.height * factor;
    let monitor = app
        .monitor_from_point(x + win_w / 2.0, y + win_h / 2.0)
        .ok()
        .flatten()
        .or_else(|| window.current_monitor().ok().flatten());
    if let Some(monitor) = monitor {
        let area = monitor.work_area();
        let min_x = area.position.x as f64;
        let min_y = area.position.y as f64;
        let max_x = (area.position.x as f64 + area.size.width as f64 - win_w).max(min_x);
        let max_y = (area.position.y as f64 + area.size.height as f64 - win_h).max(min_y);
        x = x.clamp(min_x, max_x);
        y = y.clamp(min_y, max_y);
    }

    if let Err(e) = window.set_size(LogicalSize::new(layout.width, layout.height)) {
        logging::log("WARN", format!("调整宠物窗口大小失败: {e}"));
    }
    if origin.is_some()
        && let Err(e) =
            window.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32))
    {
        logging::log("WARN", format!("调整宠物窗口位置失败: {e}"));
    }
    APPLIED_SCALE_BITS.store(layout.scale.to_bits(), Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_is_clamped_and_rounded() {
        assert_eq!(normalize_pet_scale(0.1), MIN_PET_SCALE);
        assert_eq!(normalize_pet_scale(9.0), MAX_PET_SCALE);
        assert_eq!(normalize_pet_scale(1.234), 1.23);
        assert_eq!(normalize_pet_scale(f64::NAN), 1.0);
        assert_eq!(normalize_pet_scale(f64::INFINITY), 1.0);
    }

    #[test]
    fn layout_contains_bubble_pet_and_hover_areas() {
        let layout = layout_for_scale(1.0);
        assert_eq!(layout.width, 260.0);
        assert_eq!(layout.height, 274.0);
        assert_eq!(layout.body_size, 152.0);
        assert_eq!(layout.body_center_y, BUBBLE_AREA_HEIGHT + 76.0);

        let large = layout_for_scale(2.0);
        assert_eq!(large.body_size, 304.0);
        assert_eq!(large.width, 376.0);
        assert_eq!(large.height, 426.0);

        let small = layout_for_scale(0.5);
        assert_eq!(small.body_size, 76.0);
        assert_eq!(small.width, MIN_WINDOW_WIDTH);
        assert_eq!(small.height, 198.0);
    }
}
