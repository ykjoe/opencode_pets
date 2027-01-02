//! 宠物悬浮窗口的布局计算与缩放应用。
//!
//! 窗口内自上而下依次是：正上方的单行任务状态气泡（高度随气泡字号变化）、宠物本体、
//! 正下方的悬停信息弹窗（高度随弹窗字号变化，只在弹窗实际显示时占用空间）。前端用同一套
//! CSS 变量（`--pet-scale`、`--bubble-font-size`、`--hover-font-size`）与后端常量保持
//! 一致；窗口尺寸或悬停状态变化时以「宠物本体中心」为锚点调整窗口位置与大小，避免宠物
//! 在屏幕上跳动。宠物窗口始终 `skip_taskbar`，不在任务栏留下窗口条目，只保留托盘图标。

use crate::config::AppConfig;
use crate::logging;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition, WebviewWindow};

/// 缩放为 1.0 时宠物盒的边长（逻辑像素，与 `style.css` 中的基准尺寸一致）。
pub const PET_BASE_SIZE: f64 = 152.0;
/// 字号下限（逻辑像素）。
pub const MIN_PET_FONT_SIZE: f64 = 8.0;
/// 字号上限（逻辑像素）。
pub const MAX_PET_FONT_SIZE: f64 = 28.0;
/// 默认字号（逻辑像素）。
pub const DEFAULT_PET_FONT_SIZE: f64 = 12.0;
/// 宠物缩放下限（50%）。
pub const MIN_PET_SCALE: f64 = 0.5;
/// 宠物缩放上限（200%）。
pub const MAX_PET_SCALE: f64 = 2.0;
/// 空闲玩耍动画间隔下限（秒）。
pub const MIN_IDLE_PLAY_SECS: f64 = 10.0;
/// 空闲玩耍动画间隔上限（秒）。
pub const MAX_IDLE_PLAY_SECS: f64 = 3600.0;
/// 空闲玩耍动画间隔默认值（300 秒 = 5 分钟）。
pub const DEFAULT_IDLE_PLAY_SECS: f64 = 300.0;
/// 窗口最小宽度（逻辑像素），保证缩小时状态气泡与悬停弹窗仍有足够宽度。
pub const MIN_WINDOW_WIDTH: f64 = 260.0;
/// 宠物盒两侧的额外宽度（逻辑像素），用于容纳悬停弹窗与状态气泡。
pub const WINDOW_SIDE_EXTRA: f64 = 72.0;

/// 顶部气泡区域高度公式：`ceil(font * 1.5 + 14)`（行高 1.5、上下内边距与边框）。
const BUBBLE_AREA_FACTOR: f64 = 1.5;
const BUBBLE_AREA_EXTRA: f64 = 14.0;
/// 悬停弹窗区域高度公式：`ceil(font * 4.35 + 26)`（三行文字、行高 1.45、内边距与边框）。
const HOVER_AREA_FACTOR: f64 = 4.35;
const HOVER_AREA_EXTRA: f64 = 26.0;

/// 当前悬停弹窗是否可见（由前端鼠标移入/移出宠物时切换）。
static HOVER_VISIBLE: AtomicBool = AtomicBool::new(false);

/// 最近一次已应用的布局；用于计算宠物本体中心在窗口内偏移的变化。
fn last_layout() -> &'static Mutex<Option<PetLayout>> {
    static LAST: OnceLock<Mutex<Option<PetLayout>>> = OnceLock::new();
    LAST.get_or_init(|| Mutex::new(None))
}

/// 把缩放夹到允许范围并保留两位小数；非有限值回退为 1.0。
pub fn normalize_pet_scale(scale: f64) -> f64 {
    if !scale.is_finite() {
        return 1.0;
    }
    (scale.clamp(MIN_PET_SCALE, MAX_PET_SCALE) * 100.0).round() / 100.0
}

/// 把字号夹到允许范围并保留整数像素；非有限值回退为默认字号。
pub fn normalize_pet_font_size(size: f64) -> f64 {
    if !size.is_finite() {
        return DEFAULT_PET_FONT_SIZE;
    }
    size.clamp(MIN_PET_FONT_SIZE, MAX_PET_FONT_SIZE).round()
}

/// 把空闲玩耍间隔夹到允许范围；非有限值回退为默认间隔。
pub fn normalize_idle_play_secs(secs: f64) -> f64 {
    if !secs.is_finite() {
        return DEFAULT_IDLE_PLAY_SECS;
    }
    secs.clamp(MIN_IDLE_PLAY_SECS, MAX_IDLE_PLAY_SECS)
}

/// 顶部状态气泡区域高度（逻辑像素）。
pub fn bubble_area_height(font_size: f64) -> f64 {
    (normalize_pet_font_size(font_size) * BUBBLE_AREA_FACTOR + BUBBLE_AREA_EXTRA).ceil()
}

/// 底部悬停弹窗区域高度（逻辑像素）。
pub fn hover_area_height(font_size: f64) -> f64 {
    (normalize_pet_font_size(font_size) * HOVER_AREA_FACTOR + HOVER_AREA_EXTRA).ceil()
}

/// 布局计算参数。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutOptions {
    /// 宠物缩放（0.5–2.0）。
    pub scale: f64,
    /// 顶部气泡字号（逻辑像素）。
    pub bubble_font_size: f64,
    /// 底部悬停弹窗字号（逻辑像素）。
    pub hover_font_size: f64,
    /// 是否显示顶部状态气泡。
    pub show_bubble: bool,
    /// 是否启用底部悬停弹窗。
    pub show_hover: bool,
    /// 悬停弹窗当前是否可见（可见时才为它预留窗口高度）。
    pub hover_visible: bool,
}

impl LayoutOptions {
    /// 从配置与悬停可见状态构造布局参数。
    pub fn from_config(cfg: &AppConfig, hover_visible: bool) -> Self {
        Self {
            scale: cfg.pet_scale,
            bubble_font_size: cfg.pet_bubble_font_size,
            hover_font_size: cfg.pet_hover_font_size,
            show_bubble: cfg.pet_show_bubble,
            show_hover: cfg.pet_show_hover,
            hover_visible,
        }
    }
}

impl Default for LayoutOptions {
    fn default() -> Self {
        Self {
            scale: 1.0,
            bubble_font_size: DEFAULT_PET_FONT_SIZE,
            hover_font_size: DEFAULT_PET_FONT_SIZE,
            show_bubble: true,
            show_hover: true,
            hover_visible: false,
        }
    }
}

/// 指定布局参数下的窗口逻辑尺寸与宠物本体中心。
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

/// 按布局参数计算窗口尺寸：高度 = 顶部气泡区（显示时）+ 宠物本体 + 悬停弹窗区（启用且可见时）。
pub fn layout_for_options(options: &LayoutOptions) -> PetLayout {
    let scale = normalize_pet_scale(options.scale);
    let body_size = (PET_BASE_SIZE * scale).round();
    let width = (body_size + WINDOW_SIDE_EXTRA)
        .max(MIN_WINDOW_WIDTH)
        .round();
    let bubble_height = if options.show_bubble {
        bubble_area_height(options.bubble_font_size)
    } else {
        0.0
    };
    let hover_height = if options.show_hover && options.hover_visible {
        hover_area_height(options.hover_font_size)
    } else {
        0.0
    };
    let height = (bubble_height + body_size + hover_height).round();
    PetLayout {
        scale,
        width,
        height,
        body_size,
        body_center_x: width / 2.0,
        body_center_y: bubble_height + body_size / 2.0,
    }
}

/// 应用宠物窗口布局：调整窗口大小并保持宠物本体在屏幕上的中心位置不变。
///
/// 结果会夹到窗口所在显示器的工作区内，避免放大后窗口跑出屏幕；不抢焦点、不改变
/// `skip_taskbar`（任务栏始终不显示宠物窗口）。
pub fn apply_pet_window_layout(app: &AppHandle, cfg: &AppConfig) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let hover_visible = HOVER_VISIBLE.load(Ordering::SeqCst) && cfg.pet_show_hover;
    let options = LayoutOptions::from_config(cfg, hover_visible);
    let layout = layout_for_options(&options);
    let factor = window.scale_factor().unwrap_or(1.0);

    let old = {
        let mut slot = last_layout()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let previous = *slot;
        *slot = Some(layout);
        previous
    };

    let origin = window.outer_position().ok();
    let mut x = origin.map(|p| p.x as f64).unwrap_or(0.0);
    let mut y = origin.map(|p| p.y as f64).unwrap_or(0.0);
    // 首次布局没有历史锚点：保留系统定位，不做位置补偿（避免非默认缩放启动时窗口跳动）。
    if origin.is_some()
        && let Some(old) = old
    {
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
    // 布局夹紧或本体中心补偿可能改变窗口左上角；原生平台据此更新保存的位置。
    crate::pet_position::save_on_layout_change(app);
}

/// 把目标窗口位置（物理像素）夹进其中心所在显示器的工作区，避免拖拽把宠物移出屏幕。
///
/// 返回夹紧后的物理坐标；找不到显示器信息时原样返回。供 `pet_drag_move` 使用。
pub fn clamp_window_position(window: &WebviewWindow, x: f64, y: f64) -> (f64, f64) {
    let size = window
        .outer_size()
        .map(|s| (s.width as f64, s.height as f64))
        .unwrap_or((0.0, 0.0));
    let monitor = window
        .app_handle()
        .monitor_from_point(x + size.0 / 2.0, y + size.1 / 2.0)
        .ok()
        .flatten()
        .or_else(|| window.current_monitor().ok().flatten());
    let Some(monitor) = monitor else {
        return (x, y);
    };
    let area = monitor.work_area();
    let min_x = area.position.x as f64;
    let min_y = area.position.y as f64;
    let max_x = (area.position.x as f64 + area.size.width as f64 - size.0).max(min_x);
    let max_y = (area.position.y as f64 + area.size.height as f64 - size.1).max(min_y);
    (x.clamp(min_x, max_x), y.clamp(min_y, max_y))
}

/// 更新悬停弹窗可见状态并重新计算窗口高度（可见时变高，隐藏时缩回）。
pub fn set_hover_visible(app: &AppHandle, visible: bool) {
    let previous = HOVER_VISIBLE.swap(visible, Ordering::SeqCst);
    if previous == visible {
        return;
    }
    let cfg = crate::config::load_config();
    apply_pet_window_layout(app, &cfg);
}

/// 由前端调用：鼠标移入/移出宠物时通知后端悬停弹窗是否可见。
#[tauri::command]
pub fn pet_hover_set_visible(app: AppHandle, visible: bool) {
    set_hover_visible(&app, visible);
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
    fn idle_play_secs_is_clamped_and_defaulted() {
        assert_eq!(normalize_idle_play_secs(1.0), MIN_IDLE_PLAY_SECS);
        assert_eq!(normalize_idle_play_secs(99_999.0), MAX_IDLE_PLAY_SECS);
        assert_eq!(normalize_idle_play_secs(300.0), 300.0);
        assert_eq!(normalize_idle_play_secs(f64::NAN), DEFAULT_IDLE_PLAY_SECS);
        assert_eq!(
            normalize_idle_play_secs(f64::INFINITY),
            DEFAULT_IDLE_PLAY_SECS
        );
    }

    #[test]
    fn font_size_is_clamped_rounded_and_defaulted() {
        assert_eq!(normalize_pet_font_size(1.0), MIN_PET_FONT_SIZE);
        assert_eq!(normalize_pet_font_size(99.0), MAX_PET_FONT_SIZE);
        assert_eq!(normalize_pet_font_size(14.6), 15.0);
        assert_eq!(normalize_pet_font_size(f64::NAN), DEFAULT_PET_FONT_SIZE);
        assert_eq!(bubble_area_height(12.0), 32.0);
        assert_eq!(hover_area_height(12.0), 79.0);
    }

    #[test]
    fn layout_contains_visible_bubble_pet_and_hover_areas() {
        let hidden_hover = LayoutOptions::default();
        let layout = layout_for_options(&hidden_hover);
        assert_eq!(layout.width, 260.0);
        assert_eq!(layout.height, 184.0);
        assert_eq!(layout.body_size, 152.0);
        assert_eq!(layout.body_center_y, 32.0 + 76.0);

        let with_hover = LayoutOptions {
            hover_visible: true,
            ..LayoutOptions::default()
        };
        let hover_layout = layout_for_options(&with_hover);
        assert_eq!(hover_layout.height, 32.0 + 152.0 + 79.0);
        assert_eq!(hover_layout.body_center_y, layout.body_center_y);

        let large = layout_for_options(&LayoutOptions {
            scale: 2.0,
            hover_visible: true,
            ..LayoutOptions::default()
        });
        assert_eq!(large.body_size, 304.0);
        assert_eq!(large.width, 376.0);
        assert_eq!(large.height, 32.0 + 304.0 + 79.0);

        let small = layout_for_options(&LayoutOptions {
            scale: 0.5,
            ..LayoutOptions::default()
        });
        assert_eq!(small.body_size, 76.0);
        assert_eq!(small.width, MIN_WINDOW_WIDTH);
        assert_eq!(small.height, 32.0 + 76.0);
    }

    #[test]
    fn font_size_changes_bubble_and_hover_heights_independently() {
        let options = LayoutOptions {
            bubble_font_size: 20.0,
            hover_font_size: 16.0,
            hover_visible: true,
            ..LayoutOptions::default()
        };
        let layout = layout_for_options(&options);
        assert_eq!(bubble_area_height(20.0), 44.0);
        assert_eq!(hover_area_height(16.0), 96.0);
        assert_eq!(layout.height, 44.0 + 152.0 + 96.0);

        let no_bubble = LayoutOptions {
            show_bubble: false,
            ..options
        };
        let layout = layout_for_options(&no_bubble);
        assert_eq!(layout.height, 152.0 + 96.0);
        assert_eq!(layout.body_center_y, 76.0);
    }
}
