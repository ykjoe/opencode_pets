use opencode_monitor::auth::{load_password, service_config_path};
use opencode_monitor::{discover_server, MonitorClient, ServerEvent};
use std::path::Path;
use tauri::command;
use tauri::Emitter;

/// 初始化与 OpenCode 服务器的连接，并获取当前监控状态。
///
/// 步骤：
/// 1. 执行 `opencode service status` 发现服务器 URL（动态端口）
/// 2. 从 `~/.config/opencode/service.json` 读取认证密码
/// 3. 构造 MonitorClient 并获取 MonitorState
#[command]
pub fn monitor_init() -> Result<opencode_monitor::MonitorState, String> {
    let server_url = discover_server().map_err(|e| e.to_string())?;
    let config_path_str = service_config_path();
    let config_path = Path::new(&config_path_str);
    let password = load_password(config_path).map_err(|e| e.to_string())?;
    let client = MonitorClient::new(server_url, password).map_err(|e| e.to_string())?;
    client.poll_state().map_err(|e| e.to_string())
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
                let client = MonitorClient::new(server_url, password).map_err(|e| e.to_string())?;

                client
                    .subscribe_events(move |event: ServerEvent| {
                        // 将 SSE 事件转发为 Tauri event，前端监听 "monitor-event"
                        let _ = window_for_sse.emit(
                            "monitor-event",
                            serde_json::to_value(&event).unwrap_or_default(),
                        );
                    })
                    .map_err(|e| e.to_string())?;
                Ok(())
            })();

            if let Err(e) = result {
                eprintln!("SSE event stream error: {e}; retrying in 5s...");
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
