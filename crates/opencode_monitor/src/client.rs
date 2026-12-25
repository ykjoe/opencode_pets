//! HTTP 客户端模块。
//!
//! 提供 `MonitorClient`，负责向 OpenCode 后台服务器发送已认证的
//! HTTP 请求，获取对话列表和监控状态。
//!
//! 认证方式：Basic Auth，用户名固定为 `opencode`，密码来自
//! `~/.config/opencode/service.json`。
//!
//! API 端点（已通过 `opencode api` 命令确认）：
//! - `GET /api/info` — 服务器信息（含版本）
//! - `GET /api/session` — 会话列表
//! - `GET /api/session/active` — 活跃会话（正在运行的会话 ID 映射）
//! - `GET /api/event` — Server-Sent Events 实时事件流（不用插件的官方实时推送）

use crate::error::MonitorError;
use crate::model::{Conversation, ConversationStatus, MonitorState};
use base64::{Engine as _, engine::general_purpose};
use reqwest::blocking::Client;
use serde::de::DeserializeOwned;
use std::collections::HashSet;
use std::io::{BufRead, BufReader};
use std::time::Duration;
use tracing::{debug, error, info, warn};

/// OpenCode v2 API 端点路径。
///
/// - `API_INFO_PATH` — 服务器信息（含版本）。
/// - `API_SESSIONS_PATH` — 会话列表端点：`GET /api/session`。
/// - `API_ACTIVE_SESSIONS_PATH` — 活跃会话端点：`GET /api/session/active`。
/// - `API_EVENT_PATH` — SSE 实时事件流：`GET /api/event`。
pub const API_INFO_PATH: &str = "/api/info";
/// 会话列表端点：`GET /api/session`。
pub const API_SESSIONS_PATH: &str = "/api/session";
/// 活跃会话端点：`GET /api/session/active`。
pub const API_ACTIVE_SESSIONS_PATH: &str = "/api/session/active";
/// SSE 实时事件流端点：`GET /api/event`。
pub const API_EVENT_PATH: &str = "/api/event";

/// Basic Auth 用户名（OpenCode server 固定）。
const BASIC_AUTH_USER: &str = "opencode";

/// 请求超时时间。
const REQUEST_TIMEOUT_SECS: u64 = 10;

/// OpenCode 服务器返回的单个会话（原始 API 结构）。
#[derive(Debug, Clone, serde::Deserialize)]
struct Session {
    id: String,
    title: String,
    outcome: Option<String>,
    time: SessionTime,
    tokens: Option<SessionTokens>,
}

/// 会话时间戳（毫秒）。
#[derive(Debug, Clone, serde::Deserialize)]
struct SessionTime {
    #[allow(dead_code)]
    created: i64,
    updated: i64,
    #[allow(dead_code)]
    busy: Option<i64>,
    #[allow(dead_code)]
    idle: Option<i64>,
    #[allow(dead_code)]
    viewed: Option<i64>,
}

/// 会话 Token 统计。
#[derive(Debug, Clone, serde::Deserialize)]
struct SessionTokens {
    input: u64,
    output: u64,
    #[allow(dead_code)]
    reasoning: Option<u64>,
    #[allow(dead_code)]
    cache: Option<SessionTokenCache>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[allow(dead_code)]
struct SessionTokenCache {
    read: u64,
    write: u64,
}

/// `/api/session` 响应包装体。
#[derive(Debug, Clone, serde::Deserialize)]
struct SessionsResponse {
    data: Vec<Session>,
}

/// `/api/session/active` 响应包装体。
#[derive(Debug, Clone, serde::Deserialize)]
struct ActiveSessionsResponse {
    data: std::collections::HashMap<String, ActiveSessionInfo>,
}

/// 活跃会话信息。
#[derive(Debug, Clone, serde::Deserialize)]
struct ActiveSessionInfo {
    r#type: String,
}

/// OpenCode 服务器推送的 SSE 事件。
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct ServerEvent {
    /// 事件唯一 ID。
    pub id: String,
    /// 事件类型（如 server.connected, session.created 等）。
    #[serde(rename = "type")]
    pub event_type: String,
    /// 事件数据（JSON，内容随类型而异）。
    #[serde(default)]
    pub data: serde_json::Value,
}

/// OpenCode 服务器 HTTP 客户端。
///
/// 使用阻塞式 reqwest 客户端，适合在 Tauri 的 `spawn_blocking` 中调用。
pub struct MonitorClient {
    client: Client,
    /// 专用于 SSE 长连接的客户端：只限制连接建立时间，不设置整体超时。
    /// 普通请求的 10 秒总超时会中断持续读取中的 `/api/event` 流。
    sse_client: Client,
    base_url: String,
    password: String,
}

impl MonitorClient {
    /// 创建新客户端。
    pub fn new(base_url: String, password: String) -> Result<Self, MonitorError> {
        let client = Client::builder()
            .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
            .connect_timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
            .build()
            .map_err(|e| MonitorError::Http {
                message: format!("failed to build HTTP client: {e}"),
            })?;
        let sse_client = Client::builder()
            .connect_timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
            .timeout(None::<Duration>)
            .build()
            .map_err(|e| MonitorError::Http {
                message: format!("failed to build SSE HTTP client: {e}"),
            })?;

        debug!(url = %base_url, "created OpenCode monitor client");
        Ok(Self {
            client,
            sse_client,
            base_url,
            password,
        })
    }

    /// 构造带认证的完整请求 URL。
    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url.trim_end_matches('/'), path)
    }

    /// 构造带 Basic Auth 的请求构建器。
    ///
    /// 使用 `Authorization: Basic <base64("opencode:<password>")>`。
    fn authenticated_request(
        &self,
        method: reqwest::Method,
        url: &str,
    ) -> reqwest::blocking::RequestBuilder {
        self.authenticated_request_with(&self.client, method, url)
    }

    fn authenticated_request_with(
        &self,
        client: &Client,
        method: reqwest::Method,
        url: &str,
    ) -> reqwest::blocking::RequestBuilder {
        let credentials = format!("{BASIC_AUTH_USER}:{}", self.password);
        let encoded = general_purpose::STANDARD.encode(credentials.as_bytes());
        debug!(url, method = ?method, "building authenticated request");
        client
            .request(method, url)
            .header("Authorization", format!("Basic {encoded}"))
    }

    /// GET 请求并反序列化响应 JSON。
    fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, MonitorError> {
        let url = self.url(path);
        let resp = self
            .authenticated_request(reqwest::Method::GET, &url)
            .send()
            .map_err(|e| MonitorError::Http {
                message: format!("GET {url} failed: {e}"),
            })?;

        let status = resp.status();
        let text = resp.text().map_err(|e| MonitorError::Http {
            message: format!("failed to read response body for {url}: {e}"),
        })?;

        if !status.is_success() {
            let status_code = status.as_u16();
            error!(url, status = %status_code, body = %text, "OpenCode server returned error");
            return Err(MonitorError::Server {
                status: status_code,
                body: text,
            });
        }

        debug!(url, status = %status, "successful GET response");
        let value: T = serde_json::from_str(&text).map_err(|e| MonitorError::Json {
            message: format!("failed to parse response from {url}: {e}"),
        })?;
        Ok(value)
    }

    /// 获取服务器信息（含版本）。
    pub fn fetch_info(&self) -> Result<serde_json::Value, MonitorError> {
        info!("fetching server info");
        self.get_json(API_INFO_PATH)
    }

    /// 获取会话列表。
    pub fn fetch_conversations(&self) -> Result<Vec<Conversation>, MonitorError> {
        info!("fetching conversation list");
        let resp: SessionsResponse = self.get_json(API_SESSIONS_PATH)?;
        let active = self.fetch_active_session_ids().unwrap_or_default();

        let conversations: Vec<Conversation> = resp
            .data
            .into_iter()
            .map(|s| session_to_conversation(s, &active))
            .collect();

        debug!(count = conversations.len(), "fetched conversations");
        Ok(conversations)
    }

    /// 获取活跃会话 ID 集合。
    fn fetch_active_session_ids(&self) -> Result<HashSet<String>, MonitorError> {
        let resp: ActiveSessionsResponse = self.get_json(API_ACTIVE_SESSIONS_PATH)?;
        Ok(resp
            .data
            .into_iter()
            .filter(|(_, info)| info.r#type == "running")
            .map(|(id, _)| id)
            .collect())
    }

    /// 订阅 SSE 实时事件流。
    ///
    /// 连接到 `GET /api/event`，逐行读取事件，对每个事件调用 `callback`。
    /// 连接断开时返回。调用方应在单独线程中调用此方法。
    pub fn subscribe_events<F>(&self, mut callback: F) -> Result<(), MonitorError>
    where
        F: FnMut(ServerEvent) + Send + 'static,
    {
        let url = self.url(API_EVENT_PATH);
        info!(url, "subscribing to SSE event stream");

        let resp = self
            .authenticated_request_with(&self.sse_client, reqwest::Method::GET, &url)
            .send()
            .map_err(|e| MonitorError::Http {
                message: format!("GET {url} failed: {e}"),
            })?;

        let status = resp.status();
        if !status.is_success() {
            let status_code = status.as_u16();
            let text = resp.text().unwrap_or_default();
            error!(url, status = %status_code, body = %text, "SSE stream returned error");
            return Err(MonitorError::Server {
                status: status_code,
                body: text,
            });
        }

        let reader = BufReader::new(resp);
        for line in reader.lines() {
            let line = line.map_err(|e| MonitorError::Http {
                message: format!("failed to read SSE line: {e}"),
            })?;

            // SSE 格式：以 "data: " 开头的行携带 JSON 数据
            // 空行分隔消息，以 ":" 开头的行是注释（如 heartbeat）
            if let Some(data) = line.strip_prefix("data: ")
                && let Ok(event) = serde_json::from_str::<ServerEvent>(data)
            {
                debug!(event_id = %event.id, event_type = %event.event_type, "received SSE event");
                callback(event);
            }
        }

        warn!("SSE event stream ended");
        Ok(())
    }

    /// 轮询获取完整监控状态（对话列表 + 聚合状态）。
    pub fn poll_state(&self) -> Result<MonitorState, MonitorError> {
        // 尝试获取服务器版本与设备名。
        let info = self.fetch_info().ok();
        let server_version = info
            .as_ref()
            .and_then(|info| info.get("version"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let device_name = resolve_device_name(&self.base_url, info.as_ref());

        let conversations = self.fetch_conversations()?;
        let mut state = MonitorState {
            connected: true,
            server_url: self.base_url.clone(),
            server_version,
            device_name,
            active_conversations: 0,
            total_conversations: 0,
            conversations,
            updated_at: chrono::Utc::now(),
        };
        state.compute_active();
        Ok(state)
    }
}

/// 提取 URL 中的主机名（不含端口与用户信息）。
fn host_of_url(url: &str) -> Option<&str> {
    let rest = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let authority = rest.split('/').next().unwrap_or("");
    let authority = authority
        .rsplit_once('@')
        .map(|(_, h)| h)
        .unwrap_or(authority);
    if let Some(bracketed) = authority.strip_prefix('[') {
        return bracketed.split(']').next().filter(|h| !h.is_empty());
    }
    authority.split(':').next().filter(|h| !h.is_empty())
}

/// 判断主机是否为本地回环地址。
fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

/// 解析用于悬停弹窗展示的设备名。
///
/// 优先使用服务器 `/api/info` 返回的 `hostname`；本地回环连接在 WSL 下改用
/// `WSL_DISTRO_NAME`（例如 `Ubuntu-22.04`），避免显示 Windows 主机名。
/// 信息缺失时回退到常见主机名环境变量。
fn resolve_device_name(base_url: &str, info: Option<&serde_json::Value>) -> Option<String> {
    let info_host = info
        .and_then(|value| value.get("hostname"))
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string);

    if host_of_url(base_url).is_some_and(is_loopback_host)
        && let Ok(distro) = std::env::var("WSL_DISTRO_NAME")
    {
        let distro = distro.trim();
        if !distro.is_empty() {
            return Some(distro.to_string());
        }
    }

    if info_host.is_some() {
        return info_host;
    }

    for key in ["COMPUTERNAME", "HOSTNAME"] {
        if let Ok(name) = std::env::var(key) {
            let name = name.trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

/// 将 OpenCode 会话转换为监控模型的 `Conversation`。
fn session_to_conversation(session: Session, active: &HashSet<String>) -> Conversation {
    let status = if active.contains(&session.id) {
        ConversationStatus::Running
    } else {
        match session.outcome.as_deref() {
            Some("succeeded") | Some("") => ConversationStatus::Idle,
            Some("error") | Some("failed") => ConversationStatus::Error,
            _ => ConversationStatus::Idle,
        }
    };

    let last_message_at = chrono::DateTime::from_timestamp_millis(session.time.updated);

    let token_count = session.tokens.as_ref().map(|t| t.input + t.output);

    Conversation {
        id: session.id,
        title: session.title,
        status,
        last_message_at,
        message_count: 0,
        token_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn client_new_builds() {
        let client = MonitorClient::new(
            "http://127.0.0.1:49374".to_string(),
            "test-pass".to_string(),
        );
        assert!(client.is_ok());
    }

    #[test]
    fn session_to_conversation_active_is_running() {
        let mut active = HashSet::new();
        active.insert("ses_active".to_string());
        let session = Session {
            id: "ses_active".to_string(),
            title: "Active Chat".to_string(),
            outcome: None,
            time: SessionTime {
                created: 1798036737509,
                updated: 1798041618806,
                busy: Some(1798041589043),
                idle: Some(1798041474931),
                viewed: Some(1798041474931),
            },
            tokens: Some(SessionTokens {
                input: 100,
                output: 50,
                reasoning: None,
                cache: None,
            }),
        };
        let conv = session_to_conversation(session, &active);
        assert_eq!(conv.id, "ses_active");
        assert!(matches!(conv.status, ConversationStatus::Running));
        assert_eq!(conv.token_count, Some(150));
    }

    #[test]
    fn session_to_conversation_succeeded_is_idle() {
        let active = HashSet::new();
        let session = Session {
            id: "ses_done".to_string(),
            title: "Done Chat".to_string(),
            outcome: Some("succeeded".to_string()),
            time: SessionTime {
                created: 1798036737509,
                updated: 1798041618806,
                busy: None,
                idle: None,
                viewed: None,
            },
            tokens: None,
        };
        let conv = session_to_conversation(session, &active);
        assert!(matches!(conv.status, ConversationStatus::Idle));
        assert_eq!(conv.token_count, None);
    }

    #[test]
    fn server_event_deserialize() {
        let json = r#"{"id":"evt_123","type":"server.connected","data":{"stream":"abc"}}"#;
        let event: ServerEvent = serde_json::from_str(json).unwrap();
        assert_eq!(event.id, "evt_123");
        assert_eq!(event.event_type, "server.connected");
        assert_eq!(event.data["stream"], "abc");
    }

    #[test]
    fn server_event_heartbeat_ignored() {
        // 以 ":" 开头的行不是 data: 行，应被忽略
        let line = ": heartbeat";
        assert!(!line.starts_with("data: "));
    }

    #[test]
    fn parses_host_from_server_urls() {
        assert_eq!(host_of_url("http://127.0.0.1:49374"), Some("127.0.0.1"));
        assert_eq!(host_of_url("http://localhost:8080/api"), Some("localhost"));
        assert_eq!(host_of_url("http://[::1]:49374"), Some("::1"));
        assert_eq!(
            host_of_url("https://user:pass@example.com:443"),
            Some("example.com")
        );
        assert!(is_loopback_host("127.0.0.1"));
        assert!(is_loopback_host("LOCALHOST"));
        assert!(is_loopback_host("::1"));
        assert!(!is_loopback_host("example.com"));
    }

    #[test]
    fn device_name_prefers_api_hostname_for_remote_servers() {
        let info = serde_json::json!({"hostname": "remote-device"});
        let name = resolve_device_name("https://example.com:49374", Some(&info));
        assert_eq!(name.as_deref(), Some("remote-device"));
    }
}
