use opencode_monitor::auth::{load_password, service_config_path};
use opencode_monitor::{discover_server, MonitorClient};
use std::path::Path;
use tauri::command;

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
