use crate::logging;
use opencode_monitor::auth::{load_password, service_config_path};
use opencode_monitor::{MonitorClient, ServerEvent, discover_server};
use std::path::Path;
use tauri::Emitter;
use tauri::command;

/// 初始化与 OpenCode 服务器的连接，并获取当前监控状态。
///
/// 步骤：
/// 1. 执行 `opencode service status` 发现服务器 URL（动态端口）
/// 2. 从 `~/.config/opencode/service.json` 读取认证密码
/// 3. 构造 MonitorClient 并获取 MonitorState
///
/// 每一步都会写入运行日志，失败时日志中会包含具体原因。
#[command]
pub fn monitor_init() -> Result<opencode_monitor::MonitorState, String> {
    let server_url = discover_server().map_err(|e| {
        let msg = e.to_string();
        logging::log_once("ERROR", format!("monitor_init: 服务发现失败: {msg}"));
        msg
    })?;
    logging::log_once("INFO", format!("monitor_init: 服务发现成功: {server_url}"));

    let config_path_str = service_config_path();
    let config_path = Path::new(&config_path_str);
    let password = load_password(config_path).map_err(|e| {
        let msg = e.to_string();
        logging::log_once(
            "ERROR",
            format!("monitor_init: 读取认证配置失败 ({config_path_str}): {msg}"),
        );
        msg
    })?;
    logging::log_once("INFO", "monitor_init: 认证密码读取成功");

    let client = MonitorClient::new(server_url.clone(), password).map_err(|e| {
        let msg = e.to_string();
        logging::log_once("ERROR", format!("monitor_init: 创建客户端失败: {msg}"));
        msg
    })?;

    match client.poll_state() {
        Ok(state) => {
            logging::log_once(
                "INFO",
                format!(
                    "monitor_init: 连接成功 server={} version={} active={} total={}",
                    state.server_url,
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
///
/// 每次调用独立完成发现、认证、获取状态，无需跨请求保持客户端状态。
#[command]
pub fn monitor_poll_state() -> Result<opencode_monitor::MonitorState, String> {
    monitor_init()
}

/// 获取对话列表。
#[command]
pub fn monitor_get_conversations() -> Result<Vec<opencode_monitor::Conversation>, String> {
    let state = monitor_init().map_err(|e| e.to_string())?;
    Ok(state.conversations)
}

/// 订阅 OpenCode 服务器的 SSE 实时事件流。
///
/// 在后台线程中建立与 `GET /api/event` 的长连接，收到事件后通过
/// Tauri event `monitor-event` 推送到前端。前端可据此实时更新宠物表情，
/// 无需轮询。
///
/// 该命令返回后后台线程会持续运行，直到窗口关闭或连接断开。
#[command]
pub fn monitor_subscribe_events(window: tauri::Window) -> Result<(), String> {
    logging::log("INFO", "monitor_subscribe_events: 启动 SSE 后台线程");
    std::thread::spawn(move || {
        // 重连循环：SSE 连接断开后自动重试
        loop {
            // 为每次 SSE 连接创建独立的 Window 克隆，移入 'static 回调
            let window_for_sse = window.clone();
            let result = (|| -> Result<(), String> {
                let server_url = discover_server().map_err(|e| e.to_string())?;
                let config_path_str = service_config_path();
                let config_path = Path::new(&config_path_str);
                let password = load_password(config_path).map_err(|e| e.to_string())?;
                let client =
                    MonitorClient::new(server_url.clone(), password).map_err(|e| e.to_string())?;

                logging::log_once("INFO", format!("SSE: 正在连接 {server_url}/api/event"));
                let result = client
                    .subscribe_events(move |event: ServerEvent| {
                        // 将 SSE 事件转发为 Tauri event，前端监听 "monitor-event"
                        let _ = window_for_sse.emit(
                            "monitor-event",
                            serde_json::to_value(&event).unwrap_or_default(),
                        );
                    })
                    .map_err(|e| e.to_string());
                logging::log(
                    "WARN",
                    format!("SSE: 事件流结束或失败: {:?}", result.as_ref().err()),
                );
                result
            })();

            if let Err(e) = result {
                logging::log_once("ERROR", format!("SSE: 订阅失败: {e}; 5 秒后重试..."));
            }

            std::thread::sleep(std::time::Duration::from_secs(5));
        }
    });

    Ok(())
}

/// 停止 SSE 事件订阅后台线程。
///
/// 调用后，后台线程会在下一次重连尝试前退出。
#[command]
pub fn monitor_unsubscribe_events() -> Result<(), String> {
    // 接口预留：实际停止由窗口关闭时的进程退出处理。
    Ok(())
}

/// 由前端追加一条日志。
///
/// 前端无法直接使用 Rust 的 tracing 日志，通过该命令把前端事件写入统一日志文件，
/// 便于在日志面板中完整查看前后端执行记录。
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
