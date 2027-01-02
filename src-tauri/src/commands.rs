use crate::config::{self, AppConfig, ServerProfile, ThemePreference};
use crate::logging;
use crate::skins::CustomSkin;
use opencode_monitor::auth::{load_password, service_config_path};
use opencode_monitor::{MonitorClient, ServerEvent, discover_server};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewWindow, command};

/// SSE 订阅代数：每次重新订阅递增，旧后台线程检测到代数变化后不再发送事件。
static SSE_GENERATION: AtomicU64 = AtomicU64::new(0);

/// 解析后的连接参数。
struct ResolvedConnection {
    server_id: Option<String>,
    name: String,
    url: String,
    password: String,
}

/// 在专用阻塞线程池中执行阻塞式的网络/进程/文件扫描逻辑，避免占用 Tauri 主线程。
async fn run_blocking<T, F>(task: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|e| format!("后台任务执行失败: {e}"))?
}

/// 解析指定服务器（`server_id = None` 表示自动发现模式）的连接地址与密码。
///
/// - URL：优先使用服务器配置中的 `url`，留空则走自动发现（运行时状态文件 + CLI 回退）。
/// - 密码：优先使用服务器配置中的 `password`，留空则读取 `~/.config/opencode/service.json`。
fn resolve_connection(server_id: Option<&str>) -> Result<ResolvedConnection, String> {
    let config = config::load_config();
    let profile: Option<&ServerProfile> = match server_id {
        Some(id) => match config::find_server(&config, Some(id)) {
            Some(p) => Some(p),
            None => {
                let msg = format!("未找到服务器配置: {id}");
                logging::log_once("ERROR", format!("连接解析失败: {msg}"));
                return Err(msg);
            }
        },
        None => None,
    };

    let name = profile
        .map(|p| p.name.clone())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "OpenCode（自动发现）".to_string());
    let label = profile
        .map(|p| format!("{}[{}]", p.name, p.id))
        .unwrap_or_else(|| "auto".to_string());

    let url = match profile.map(|p| p.url.trim()).filter(|u| !u.is_empty()) {
        Some(url) => {
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                let msg = format!("服务器「{name}」的地址必须以 http:// 或 https:// 开头");
                logging::log_once("ERROR", format!("连接解析失败: {msg}"));
                return Err(msg);
            }
            let url = url.trim_end_matches('/').to_string();
            logging::log_once("INFO", format!("连接解析({label}): 使用配置地址 {url}"));
            url
        }
        None => discover_server().map_err(|e| {
            let msg = e.to_string();
            logging::log_once("ERROR", format!("连接解析({label}): 服务发现失败: {msg}"));
            msg
        })?,
    };

    let password = match profile.map(|p| p.password.trim()).filter(|p| !p.is_empty()) {
        Some(pw) => {
            logging::log_once("INFO", format!("连接解析({label}): 使用配置密码"));
            pw.to_string()
        }
        None => {
            let config_path_str = service_config_path();
            let config_path = Path::new(&config_path_str);
            load_password(config_path).map_err(|e| {
                let msg = e.to_string();
                logging::log_once(
                    "ERROR",
                    format!("连接解析({label}): 读取认证配置失败 ({config_path_str}): {msg}"),
                );
                msg
            })?
        }
    };

    Ok(ResolvedConnection {
        server_id: profile.map(|p| p.id.clone()),
        name,
        url,
        password,
    })
}

/// 初始化与 OpenCode 服务器的连接，并获取当前监控状态。
///
/// `server_id = None` 时自动发现本地 OpenCode；传入配置中的服务器 ID 时使用对应配置。
/// 每一步都会写入运行日志，失败时日志中会包含具体原因。
#[command]
pub async fn monitor_init(
    server_id: Option<String>,
) -> Result<opencode_monitor::MonitorState, String> {
    run_blocking(move || monitor_init_blocking(server_id)).await
}

fn monitor_init_blocking(
    server_id: Option<String>,
) -> Result<opencode_monitor::MonitorState, String> {
    let conn = resolve_connection(server_id.as_deref())?;
    let client = MonitorClient::new(conn.url.clone(), conn.password).map_err(|e| {
        let msg = e.to_string();
        logging::log_once("ERROR", format!("monitor_init: 创建客户端失败: {msg}"));
        msg
    })?;

    match client.poll_state() {
        Ok(state) => {
            logging::log_once(
                "INFO",
                format!(
                    "monitor_init: 连接成功 server={} name={} version={} active={} total={}",
                    state.server_url,
                    conn.name,
                    state.server_version.as_deref().unwrap_or("unknown"),
                    state.active_conversations,
                    state.total_conversations
                ),
            );
            Ok(state)
        }
        Err(e) => {
            let msg = e.to_string();
            logging::log_once("ERROR", format!("monitor_init: 获取状态失败: {msg}"));
            Err(msg)
        }
    }
}

/// 重新轮询获取最新监控状态。
#[command]
pub async fn monitor_poll_state(
    server_id: Option<String>,
) -> Result<opencode_monitor::MonitorState, String> {
    monitor_init(server_id).await
}

/// 获取对话列表。
#[command]
pub async fn monitor_get_conversations(
    server_id: Option<String>,
) -> Result<Vec<opencode_monitor::Conversation>, String> {
    let state = monitor_init(server_id).await?;
    Ok(state.conversations)
}

/// 订阅 OpenCode 服务器的 SSE 实时事件流。
///
/// 在后台线程中建立与 `GET /api/event` 的长连接，收到事件后通过 Tauri event
/// `monitor-event` 推送到前端（payload 为 `{ server_id, event }`）。
/// 再次调用本命令会开启新的订阅代数，旧线程在下次检查时退出，不再发送重复事件。
#[command]
pub fn monitor_subscribe_events(app: AppHandle, server_id: Option<String>) -> Result<(), String> {
    let generation = SSE_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    logging::log(
        "INFO",
        format!(
            "monitor_subscribe_events: 启动 SSE 后台线程 (server_id={server_id:?}, gen={generation})"
        ),
    );

    std::thread::spawn(move || {
        while SSE_GENERATION.load(Ordering::SeqCst) == generation {
            let result = (|| -> Result<(), String> {
                let conn = resolve_connection(server_id.as_deref())?;
                let client = MonitorClient::new(conn.url.clone(), conn.password)
                    .map_err(|e| e.to_string())?;

                logging::log_once(
                    "INFO",
                    format!("SSE: 正在连接 {}/api/event (gen={generation})", conn.url),
                );
                let app_for_events = app.clone();
                let server_id_for_events = conn.server_id.clone();
                client
                    .subscribe_events(move |event: ServerEvent| {
                        if SSE_GENERATION.load(Ordering::SeqCst) != generation {
                            return;
                        }
                        let _ = app_for_events.emit(
                            "monitor-event",
                            serde_json::json!({
                                "server_id": server_id_for_events,
                                "event": event,
                            }),
                        );
                    })
                    .map_err(|e| e.to_string())
            })();

            if SSE_GENERATION.load(Ordering::SeqCst) != generation {
                break;
            }
            if let Err(e) = result {
                logging::log_once("ERROR", format!("SSE: 订阅失败: {e}; 5 秒后重试..."));
            } else {
                logging::log("WARN", "SSE: 事件流结束; 5 秒后重连...");
            }
            std::thread::sleep(std::time::Duration::from_secs(5));
        }
        logging::log("INFO", format!("SSE: 旧订阅线程退出 (gen={generation})"));
    });

    Ok(())
}

/// 停止 SSE 事件订阅后台线程（递增代数使旧线程退出）。
#[command]
pub fn monitor_unsubscribe_events() -> Result<(), String> {
    SSE_GENERATION.fetch_add(1, Ordering::SeqCst);
    Ok(())
}

/// 读取应用配置（服务器列表与当前监控服务器）。
#[command]
pub fn monitor_get_config() -> Result<AppConfig, String> {
    Ok(config::load_config())
}

/// 保存应用配置并通知宠物窗口重新连接。
///
/// 保存前先把开机自启动同步到目标状态：若系统注册失败，直接返回错误且不覆盖已保存配置；
/// 若随后写配置文件失败，则尽力把系统自启动状态回滚到保存前的值。
#[command]
pub fn monitor_save_config(app: AppHandle, config: AppConfig) -> Result<AppConfig, String> {
    let previous = config::load_config();
    let candidate = config::normalize_config(config)?;
    let autostart_changed = candidate.autostart != previous.autostart;
    if autostart_changed {
        crate::autostart::sync(candidate.autostart)?;
    }
    let saved = match config::save_config(candidate) {
        Ok(saved) => saved,
        Err(e) => {
            if autostart_changed
                && let Err(rollback_err) = crate::autostart::sync(previous.autostart)
            {
                logging::log(
                    "ERROR",
                    format!("保存配置失败后回滚开机自启动失败: {rollback_err}"),
                );
            }
            return Err(e);
        }
    };
    if autostart_changed {
        logging::log(
            "INFO",
            format!(
                "开机自启动已{}",
                if saved.autostart { "启用" } else { "禁用" }
            ),
        );
    }
    apply_window_settings(&app, &saved);
    crate::menu::refresh_tray_menu(&app);
    logging::log(
        "INFO",
        format!(
            "配置已保存: servers={} active_server_id={:?} pet_scale={} autostart={}",
            saved.servers.len(),
            saved.active_server_id,
            saved.pet_scale,
            saved.autostart
        ),
    );
    let _ = app.emit("config-changed", serde_json::json!({ "ok": true }));
    Ok(saved)
}

/// 切换宠物窗口置顶并持久化到配置；返回切换后的置顶状态。
///
/// 由右键菜单/托盘的「置顶 / 取消置顶」调用：立即应用窗口置顶与顶部强制保持线程，
/// 刷新托盘菜单文案，并发出 `topmost-changed` 让已打开的设置页同步复选框。
pub fn toggle_always_on_top(app: &AppHandle) -> Result<bool, String> {
    let mut cfg = config::load_config();
    cfg.always_on_top = !cfg.always_on_top;
    let saved = config::save_config(cfg)?;
    apply_window_settings(app, &saved);
    crate::menu::refresh_tray_menu(app);
    let _ = app.emit(
        "topmost-changed",
        serde_json::json!({ "always_on_top": saved.always_on_top }),
    );
    Ok(saved.always_on_top)
}

/// 服务器探测结果（用于设置页表格展示地址、版本与连接状态）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ServerProbe {
    /// 实际使用的服务器地址（自动发现失败时为空）。
    pub server_url: String,
    /// 服务器版本，未知时为空。
    pub server_version: Option<String>,
    /// 是否成功连接并读取到状态。
    pub connected: bool,
    /// 失败原因，成功时为空。
    pub error: Option<String>,
}

/// 探测指定服务器（`server_id = None` 为自动发现的本地 OpenCode）。
///
/// 与 `monitor_init` 不同，探测失败不返回 `Err`，而是把错误放进 `ServerProbe::error`，
/// 供设置页在服务器表格中展示状态。
#[command]
pub async fn monitor_probe_server(server_id: Option<String>) -> Result<ServerProbe, String> {
    run_blocking(move || {
        let url_hint = config::load_config()
            .servers
            .iter()
            .find(|s| server_id.as_deref() == Some(s.id.as_str()))
            .map(|s| s.url.clone())
            .filter(|u| !u.is_empty())
            .unwrap_or_default();

        match resolve_connection(server_id.as_deref()) {
            Ok(conn) => {
                match MonitorClient::new(conn.url.clone(), conn.password)
                    .and_then(|c| c.poll_state())
                {
                    Ok(state) => Ok(ServerProbe {
                        server_url: state.server_url,
                        server_version: state.server_version,
                        connected: true,
                        error: None,
                    }),
                    Err(e) => Ok(ServerProbe {
                        server_url: conn.url,
                        server_version: None,
                        connected: false,
                        error: Some(e.to_string()),
                    }),
                }
            }
            Err(e) => {
                // 解析失败时尽量补充地址信息（自动发现模式下单独尝试发现）
                let url = if url_hint.is_empty() && server_id.is_none() {
                    discover_server().unwrap_or_default()
                } else {
                    url_hint
                };
                Ok(ServerProbe {
                    server_url: url,
                    server_version: None,
                    connected: false,
                    error: Some(e),
                })
            }
        }
    })
    .await
}

/// 把配置中的窗口相关设置应用到当前所有窗口。
pub fn apply_window_settings(app: &AppHandle, cfg: &AppConfig) {
    crate::always_on_top::set_enabled(cfg.always_on_top);
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.set_always_on_top(cfg.always_on_top);
        // 宠物只保留托盘标识，不出现在任务栏；设置/日志窗口仍正常显示任务栏图标。
        let _ = main.set_skip_taskbar(true);
    }
    crate::pet_layout::apply_pet_window_layout(app, cfg);
    if let Some(menu) = app.get_webview_window(crate::menu::MENU_WINDOW_LABEL) {
        let _ = menu.set_skip_taskbar(true);
    }
    let theme = theme_to_tauri(cfg.theme);
    for label in ["main", "menu", "settings", "logs"] {
        if let Some(window) = app.get_webview_window(label) {
            let _ = window.set_theme(theme);
        }
    }
}

fn theme_to_tauri(theme: ThemePreference) -> Option<tauri::Theme> {
    match theme {
        ThemePreference::System => None,
        ThemePreference::Light => Some(tauri::Theme::Light),
        ThemePreference::Dark => Some(tauri::Theme::Dark),
    }
}

/// 由前端追加一条日志。
#[command]
pub fn monitor_log(level: String, message: String) -> Result<(), String> {
    logging::log(&level.to_uppercase(), format!("[ui] {message}"));
    Ok(())
}

/// 获取当前会话的内存日志行。
#[command]
pub fn monitor_get_logs() -> Result<Vec<String>, String> {
    Ok(logging::get_logs())
}

/// 获取磁盘日志文件路径。
#[command]
pub fn monitor_get_log_path() -> Result<String, String> {
    Ok(logging::log_file_path().to_string_lossy().to_string())
}

// ---------- 悬浮宠物窗口操作 ----------

/// 在鼠标位置弹出右键菜单窗口。
#[command]
pub fn pet_show_context_menu(
    app: AppHandle,
    client_x: Option<f64>,
    client_y: Option<f64>,
    dpr: Option<f64>,
) -> Result<(), String> {
    crate::menu::show_context_menu(&app, client_x, client_y, dpr)
}

/// 隐藏右键菜单窗口（点击外部、按 Esc 或失焦时由菜单页面调用）。
#[command]
pub fn pet_hide_menu(app: AppHandle) -> Result<(), String> {
    crate::menu::hide_menu_window(&app);
    Ok(())
}

/// 执行右键菜单动作：`settings` / `logs` / `refresh` / `open_opencode` / `hide` / `quit`。
#[command]
pub fn pet_menu_action(app: AppHandle, action: String) -> Result<(), String> {
    crate::menu::hide_menu_window(&app);
    crate::menu::perform_action(&app, &action);
    Ok(())
}

/// 拖拽起点（窗口物理坐标）：由 `pet_drag_begin` 记录、`pet_drag_end` 清除。
///
/// X11/Windows/macOS 上前端用 Pointer Events + `set_position` 跟随光标移动窗口，而不是
/// OS 原生拖拽循环，这样 webview 始终能收到 `pointerup`，宠物可以在拖拽结束后准确退出
/// “悬空反馈”状态；Wayland（含 WSLg）不允许客户端 `set_position` 定位顶层窗口，改由
/// `pet_drag_begin` 调用合成器原生拖拽。
fn drag_origin() -> &'static Mutex<Option<(i32, i32)>> {
    static ORIGIN: std::sync::OnceLock<Mutex<Option<(i32, i32)>>> = std::sync::OnceLock::new();
    ORIGIN.get_or_init(|| Mutex::new(None))
}

/// 判断窗口是否运行在 Wayland 后端：Wayland 不允许客户端用 `set_position` 定位顶层窗口，
/// 自定义拖拽无效，必须交给合成器的交互式移动（`start_dragging`）。
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) fn is_wayland_window(window: &WebviewWindow) -> bool {
    use gtk::prelude::*;
    window
        .gtk_window()
        .ok()
        .is_some_and(|gtk_window| gtk_window.display().type_().name() == "GdkWaylandDisplay")
}

/// 记录拖拽起点：宠物前端在指针移动达到阈值后调用，后续 `pet_drag_move` 以此为基准。
///
/// 返回 `true` 表示窗口正在 Wayland 后端运行，已改用 OS 合成器原生拖拽（无需再调用
/// `pet_drag_move`）；返回 `false` 表示继续使用 `set_position` 手动跟随。
#[command]
pub fn pet_drag_begin(window: WebviewWindow) -> Result<bool, String> {
    #[cfg(all(unix, not(target_os = "macos")))]
    if is_wayland_window(&window) {
        window.start_dragging().map_err(|e| e.to_string())?;
        return Ok(true);
    }
    let pos = window.outer_position().map_err(|e| e.to_string())?;
    *drag_origin()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some((pos.x, pos.y));
    Ok(false)
}

/// 按前端累计位移移动宠物窗口（CSS 像素 × 缩放 = 物理像素），并夹进目标显示器工作区。
///
/// 目标位置 = 起点 + 累计位移（绝对定位而非增量），乱序或重发的 IPC 调用也能收敛到一致状态；
/// 同一时刻前端只允许一个 `pet_drag_move` 在途，多余的位移会在完成后补发。
#[command]
pub fn pet_drag_move(
    window: WebviewWindow,
    dx: Option<f64>,
    dy: Option<f64>,
    dpr: Option<f64>,
) -> Result<(), String> {
    let origin = drag_origin()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .ok_or_else(|| "拖拽尚未开始".to_string())?;
    let scale = dpr
        .filter(|s| s.is_finite() && *s > 0.0)
        .or_else(|| window.scale_factor().ok())
        .unwrap_or(1.0);
    let dx = dx.unwrap_or(0.0);
    let dy = dy.unwrap_or(0.0);
    let (x, y) = crate::pet_layout::clamp_window_position(
        &window,
        origin.0 as f64 + dx * scale,
        origin.1 as f64 + dy * scale,
    );
    window
        .set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32))
        .map_err(|e| e.to_string())
}

/// 结束拖拽、清理起点记录并保存当前窗口位置（供下次启动恢复）。
#[command]
pub fn pet_drag_end(window: WebviewWindow) -> Result<(), String> {
    *drag_origin()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    crate::pet_position::save_after_move(&window);
    Ok(())
}

/// 隐藏宠物窗口（可通过系统托盘重新显示）。
#[command]
pub fn pet_hide(window: WebviewWindow) -> Result<(), String> {
    window.hide().map_err(|e| e.to_string())
}

/// 退出应用。
#[command]
pub fn pet_quit(app: AppHandle) -> Result<(), String> {
    logging::log("INFO", "用户退出应用");
    app.exit(0);
    Ok(())
}

/// 打开设置窗口（已存在则显示并聚焦）。
#[command]
pub fn pet_open_settings(app: AppHandle) -> Result<(), String> {
    open_settings_window(&app)
}

/// 打开日志窗口（已存在则显示并聚焦）。
#[command]
pub fn pet_open_logs(app: AppHandle) -> Result<(), String> {
    open_logs_window(&app)
}

/// 在系统默认浏览器中打开 https 链接（目前仅用于设置页的素材鸣谢链接）。
///
/// 只接受合法的 https URL（字符白名单 + 长度限制），避免把任意内容交给 shell。
#[command]
pub fn pet_open_url(url: String) -> Result<(), String> {
    let url = url.trim().to_string();
    let is_allowed = url.len() <= 2048
        && url.starts_with("https://")
        && url
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-._~:/?#[]@!$&'()*+,;=%".contains(c));
    if !is_allowed {
        return Err("仅支持打开合法的 https 链接".to_string());
    }
    #[cfg(target_os = "windows")]
    let spawned = std::process::Command::new("cmd")
        .args(["/C", "start", "", &url])
        .spawn();
    #[cfg(target_os = "macos")]
    let spawned = std::process::Command::new("open").arg(&url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let spawned = std::process::Command::new("xdg-open").arg(&url).spawn();
    spawned
        .map(|_| ())
        .map_err(|e| format!("打开链接失败: {e}"))
}

/// 打开 OpenCode：优先启动 OpenCode Desktop，失败时打开终端窗口运行 OpenCode CLI。
#[command]
pub async fn pet_open_opencode() -> Result<(), String> {
    run_blocking(|| {
        let config = config::load_config();
        crate::launcher::open_opencode(&config).map(|_| ())
    })
    .await
}

/// 自动猜测的 Desktop / CLI 路径，供设置页在输入框为空时作为占位提示。
#[derive(Debug, Clone, serde::Serialize)]
pub struct LaunchPathHints {
    /// 猜到的 OpenCode Desktop 路径；未找到时为空。
    pub desktop: Option<String>,
    /// 猜到的 OpenCode CLI 路径；未找到时为空。
    pub cli: Option<String>,
}

/// 获取设置页占位提示用的自动猜测路径（只查找，不启动任何进程）。
#[command]
pub async fn pet_get_launch_hints() -> LaunchPathHints {
    run_blocking(|| {
        Ok(LaunchPathHints {
            desktop: crate::launcher::guessed_desktop_path()
                .map(|path| path.to_string_lossy().to_string()),
            cli: crate::launcher::guessed_cli_path().map(|path| path.to_string_lossy().to_string()),
        })
    })
    .await
    .unwrap_or(LaunchPathHints {
        desktop: None,
        cli: None,
    })
}

/// 获取用户保存的自定义宠物形象列表（不含内置 DeepSeek 形象）。
#[command]
pub fn pet_get_custom_skins() -> Result<Vec<CustomSkin>, String> {
    Ok(crate::skins::load_custom_skins())
}

/// 新增或更新一套自定义宠物形象；返回更新后的自定义形象列表。
#[command]
pub fn pet_save_custom_skin(app: AppHandle, skin: CustomSkin) -> Result<Vec<CustomSkin>, String> {
    let skins = crate::skins::upsert_custom_skin(skin)?;
    logging::log(
        "INFO",
        format!("自定义宠物形象已保存: 共 {} 套", skins.len()),
    );
    let _ = app.emit("skins-changed", ());
    Ok(skins)
}

/// 删除一套自定义宠物形象；若它正在使用中则回退到内置 DeepSeek 形象。
#[command]
pub fn pet_delete_custom_skin(app: AppHandle, id: String) -> Result<Vec<CustomSkin>, String> {
    let skins = crate::skins::delete_custom_skin(&id)?;
    let mut cfg = config::load_config();
    if cfg.pet_skin_id.trim() == id {
        cfg.pet_skin_id = crate::skins::BUILTIN_SKIN_ID.to_string();
        let _ = config::save_config(cfg)?;
    }
    logging::log("INFO", format!("自定义宠物形象已删除: {id}"));
    let _ = app.emit("skins-changed", ());
    Ok(skins)
}

// ---------- 窗口与系统操作辅助函数 ----------

/// 设置窗口标签。
pub const SETTINGS_WINDOW_LABEL: &str = "settings";
/// 日志窗口标签。
pub const LOGS_WINDOW_LABEL: &str = "logs";

/// 打开设置窗口；标签相同的窗口已存在时直接显示并聚焦。
pub fn open_settings_window(app: &AppHandle) -> Result<(), String> {
    open_sub_window(
        app,
        SETTINGS_WINDOW_LABEL,
        "OpenCode Pets 设置",
        "settings.html",
        760.0,
        640.0,
    )
}

/// 打开日志窗口；标签相同的窗口已存在时直接显示并聚焦。
pub fn open_logs_window(app: &AppHandle) -> Result<(), String> {
    open_sub_window(
        app,
        LOGS_WINDOW_LABEL,
        "OpenCode Pets 日志",
        "logs.html",
        760.0,
        540.0,
    )
}

/// 显示主宠物窗口。
pub fn show_pet_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_skip_taskbar(true);
        let _ = window.show();
        let _ = window.set_focus();
        // 仅当配置里“窗口置顶”开启时才抬升，避免关闭置顶后重新显示宠物又把它强制置顶。
        if crate::always_on_top::is_enabled() {
            crate::always_on_top::promote(&window);
        }
    }
}

fn open_sub_window(
    app: &AppHandle,
    label: &str,
    title: &str,
    page: &str,
    width: f64,
    height: f64,
) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(label) {
        let _ = window.set_skip_taskbar(false);
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(());
    }

    // 在独立线程中创建窗口，避免在同步命令/菜单事件中触发 Windows WebView2 死锁。
    let app = app.clone();
    let label = label.to_string();
    let title = title.to_string();
    let page = page.to_string();
    std::thread::spawn(move || {
        let result =
            tauri::WebviewWindowBuilder::new(&app, &label, tauri::WebviewUrl::App(page.into()))
                .title(title)
                .inner_size(width, height)
                .min_inner_size(420.0, 360.0)
                .resizable(true)
                .center()
                .build();

        match result {
            Ok(window) => {
                let cfg = config::load_config();
                let _ = window.set_skip_taskbar(false);
                let _ = window.set_theme(theme_to_tauri(cfg.theme));
                let _ = window.set_focus();
                logging::log("INFO", format!("已打开窗口: {label}"));
            }
            Err(e) => {
                // 并发打开时可能因标签重复而失败；窗口已存在则直接显示。
                if let Some(existing) = app.get_webview_window(&label) {
                    let _ = existing.show();
                    let _ = existing.set_focus();
                } else {
                    logging::log("ERROR", format!("打开窗口 {label} 失败: {e}"));
                }
            }
        }
    });
    Ok(())
}
