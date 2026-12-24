use crate::config::{self, AppConfig, ServerProfile, ThemePreference};
use crate::logging;
use opencode_monitor::auth::{load_password, service_config_path};
use opencode_monitor::{MonitorClient, ServerEvent, discover_server};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow, command};

/// SSE 订阅代数：每次重新订阅递增，旧后台线程检测到代数变化后不再发送事件。
static SSE_GENERATION: AtomicU64 = AtomicU64::new(0);

/// 解析后的连接参数。
struct ResolvedConnection {
    server_id: Option<String>,
    name: String,
    url: String,
    password: String,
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
pub fn monitor_init(server_id: Option<String>) -> Result<opencode_monitor::MonitorState, String> {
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
pub fn monitor_poll_state(
    server_id: Option<String>,
) -> Result<opencode_monitor::MonitorState, String> {
    monitor_init(server_id)
}

/// 获取对话列表。
#[command]
pub fn monitor_get_conversations(
    server_id: Option<String>,
) -> Result<Vec<opencode_monitor::Conversation>, String> {
    let state = monitor_init(server_id)?;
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
#[command]
pub fn monitor_save_config(app: AppHandle, config: AppConfig) -> Result<AppConfig, String> {
    let saved = config::save_config(config)?;
    apply_window_settings(&app, &saved);
    logging::log(
        "INFO",
        format!(
            "配置已保存: servers={} active_server_id={:?}",
            saved.servers.len(),
            saved.active_server_id
        ),
    );
    let _ = app.emit("config-changed", serde_json::json!({ "ok": true }));
    Ok(saved)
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
pub fn monitor_probe_server(server_id: Option<String>) -> Result<ServerProbe, String> {
    let url_hint = config::load_config()
        .servers
        .iter()
        .find(|s| server_id.as_deref() == Some(s.id.as_str()))
        .map(|s| s.url.clone())
        .filter(|u| !u.is_empty())
        .unwrap_or_default();

    match resolve_connection(server_id.as_deref()) {
        Ok(conn) => {
            match MonitorClient::new(conn.url.clone(), conn.password).and_then(|c| c.poll_state()) {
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
}

/// 把配置中的窗口相关设置应用到当前所有窗口。
pub fn apply_window_settings(app: &AppHandle, cfg: &AppConfig) {
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.set_always_on_top(cfg.always_on_top);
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
pub fn pet_show_context_menu(app: AppHandle) -> Result<(), String> {
    crate::menu::show_context_menu(&app)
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

/// 开始拖拽宠物窗口。
#[command]
pub fn pet_start_dragging(window: WebviewWindow) -> Result<(), String> {
    window.start_dragging().map_err(|e| e.to_string())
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

/// 用系统默认浏览器打开当前监控的 OpenCode Web 界面。
#[command]
pub fn pet_open_opencode(app: AppHandle) -> Result<(), String> {
    open_opencode_in_browser(&app)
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
        let _ = window.show();
        let _ = window.set_focus();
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

/// 解析当前服务器并把凭证嵌入 URL，交由系统默认浏览器打开 OpenCode Web 界面。
fn open_opencode_in_browser(app: &AppHandle) -> Result<(), String> {
    let config = config::load_config();
    let active_id = config::effective_active_server_id(&config);
    let conn = resolve_connection(active_id.as_deref())?;

    let base = conn.url.trim_end_matches('/');
    let target = if let Some(rest) = base.strip_prefix("http://") {
        format!(
            "http://opencode:{}@{rest}/",
            encode_userinfo(&conn.password)
        )
    } else if let Some(rest) = base.strip_prefix("https://") {
        format!(
            "https://opencode:{}@{rest}/",
            encode_userinfo(&conn.password)
        )
    } else {
        format!("{base}/")
    };

    logging::log("INFO", format!("打开 OpenCode 页面: {base}/"));
    spawn_system_opener(&target).map_err(|e| {
        let msg = format!("打开浏览器失败: {e}");
        logging::log("ERROR", msg.clone());
        let _ = app.emit(
            "pet-notice",
            serde_json::json!({ "message": "打开 OpenCode 失败" }),
        );
        msg
    })
}

/// 对 URL userinfo 中的密码做百分号编码，避免特殊字符破坏 URL。
fn encode_userinfo(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        let c = byte as char;
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '~') {
            out.push(c);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn spawn_system_opener(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut cmd = std::process::Command::new("cmd");
        cmd.args(["/C", "start", "", url]);
        cmd
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut cmd = std::process::Command::new("open");
        cmd.arg(url);
        cmd
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut cmd = std::process::Command::new("xdg-open");
        cmd.arg(url);
        cmd
    };

    command.spawn().map(|_| ()).map_err(|e| e.to_string())
}
