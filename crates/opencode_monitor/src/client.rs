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
use crate::model::{Conversation, ConversationActivity, ConversationStatus, MonitorState};
use base64::{Engine as _, engine::general_purpose};
use reqwest::blocking::Client;
use serde::de::DeserializeOwned;
use std::collections::HashMap;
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
/// SSE 长连接的空闲超时（作用在每次连接/读取操作上，而非整个流的总时长）：
/// 无任何数据时周期性返回并检查订阅代数/取消状态，避免旧订阅线程永久阻塞泄漏；
/// 服务端正常心跳或事件会持续重置该超时。
const SSE_READ_TIMEOUT_SECS: u64 = 30;
/// 失败/错误会话保留为 `Error` 状态的时间窗口（毫秒），避免历史失败让宠物永久报错。
const RECENT_ERROR_WINDOW_MS: i64 = 10 * 60 * 1000;
/// 判断活跃会话细分动作时只读取最近几条消息，避免轮询拖慢状态刷新。
const ACTIVITY_MESSAGE_LIMIT: usize = 5;

/// OpenCode 服务器返回的单个会话（原始 API 结构）。
#[derive(Debug, Clone, serde::Deserialize)]
struct Session {
    id: String,
    title: String,
    outcome: Option<String>,
    time: SessionTime,
    tokens: Option<SessionTokens>,
    model: Option<SessionModel>,
}

/// `/api/session` 中会话当前使用的模型信息。
#[derive(Debug, Clone, serde::Deserialize)]
struct SessionModel {
    id: String,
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
            .timeout(Duration::from_secs(SSE_READ_TIMEOUT_SECS))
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

    /// 测试用：自定义 SSE 读超时，便于快速验证旧连接可退出。
    #[cfg(test)]
    fn with_sse_read_timeout(mut self, timeout: Duration) -> Self {
        self.sse_client = Client::builder()
            .connect_timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
            .timeout(timeout)
            .build()
            .expect("build test SSE client");
        self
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
        // 活跃会话接口失败必须向上传播为连接错误，不能静默当成“全部空闲”。
        let active = self.fetch_active_sessions()?;

        let mut conversations: Vec<Conversation> = resp
            .data
            .into_iter()
            .map(|s| session_to_conversation(s, &active))
            .collect();
        self.enrich_activities(&mut conversations);

        debug!(count = conversations.len(), "fetched conversations");
        Ok(conversations)
    }

    /// 为活跃会话补充细分动作；消息接口失败时保留粗粒度状态，不影响监控连接。
    fn enrich_activities(&self, conversations: &mut [Conversation]) {
        for conversation in conversations {
            if !matches!(
                conversation.status,
                ConversationStatus::Running | ConversationStatus::ToolCalling
            ) {
                continue;
            }
            match self.fetch_session_activity(&conversation.id) {
                Ok(Some(ActivityHint::Activity(activity))) => {
                    conversation.activity = Some(activity);
                }
                Ok(Some(ActivityHint::ToolCalling)) => {
                    conversation.status = ConversationStatus::ToolCalling;
                    conversation.activity = None;
                }
                Ok(Some(ActivityHint::WaitingInput)) => {
                    conversation.status = ConversationStatus::WaitingInput;
                    conversation.activity = None;
                }
                Ok(None) => {}
                Err(error) => {
                    debug!(
                        session_id = %conversation.id,
                        error = %error,
                        "failed to inspect session messages; keeping coarse status"
                    );
                }
            }
        }
    }

    /// 读取活跃会话最近消息并推导细分动作。
    fn fetch_session_activity(
        &self,
        session_id: &str,
    ) -> Result<Option<ActivityHint>, MonitorError> {
        let path = format!(
            "{API_SESSIONS_PATH}/{session_id}/message?limit={ACTIVITY_MESSAGE_LIMIT}&order=desc"
        );
        let resp: serde_json::Value = self.get_json(&path)?;
        let messages = resp
            .get("data")
            .and_then(serde_json::Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        Ok(classify_activity_messages(messages))
    }

    /// 获取活跃会话及状态映射。
    ///
    /// OpenCode 2.x 目前 `/api/session/active` 的 `type` 只返回 `running`；同时兼容
    /// 未来/其他服务端可能返回的 `waiting_input` / `tool_calling` / `error` 等类型，
    /// 未知活跃类型保守地视为运行中。
    fn fetch_active_sessions(&self) -> Result<HashMap<String, ConversationStatus>, MonitorError> {
        let resp: ActiveSessionsResponse = self.get_json(API_ACTIVE_SESSIONS_PATH)?;
        Ok(resp
            .data
            .into_iter()
            .map(|(id, info)| {
                let status = match info.r#type.as_str() {
                    "running" => ConversationStatus::Running,
                    "waiting_input" | "waiting" => ConversationStatus::WaitingInput,
                    "tool_calling" | "tool" => ConversationStatus::ToolCalling,
                    "error" => ConversationStatus::Error,
                    other => {
                        warn!(session_id = %id, status = %other, "unknown active session type; treating as running");
                        ConversationStatus::Running
                    }
                };
                (id, status)
            })
            .collect())
    }

    /// 订阅 SSE 实时事件流。
    ///
    /// 连接到 `GET /api/event`，逐行读取事件，对每个事件调用 `callback`。
    /// 连接断开时返回。调用方应在单独线程中调用此方法。
    pub fn subscribe_events<F>(&self, mut callback: F) -> Result<(), MonitorError>
    where
        F: FnMut(ServerEvent) + Send,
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

        let mut parser = SseDataBuffer::default();
        let reader = BufReader::new(resp);
        for line in reader.lines() {
            let line = line.map_err(|e| MonitorError::Http {
                message: format!("failed to read SSE line: {e}"),
            })?;
            if let Some(data) = parser.feed_line(&line) {
                dispatch_sse_event(&data, &mut callback);
            }
        }
        if let Some(data) = parser.finish() {
            dispatch_sse_event(&data, &mut callback);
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

/// SSE 数据行累积器：支持 `data:`（带或不带空格）、多行 `data:` 以换行拼接，
/// 以空行分隔一条消息；`:` 注释与 `event:`/`id:`/`retry:` 字段被忽略。
#[derive(Default)]
struct SseDataBuffer {
    lines: Vec<String>,
}

impl SseDataBuffer {
    fn feed_line(&mut self, line: &str) -> Option<String> {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            return self.finish();
        }
        if line.starts_with(':') {
            return None;
        }
        if let Some(rest) = line.strip_prefix("data:") {
            let data = rest.strip_prefix(' ').unwrap_or(rest);
            self.lines.push(data.to_string());
        }
        None
    }

    fn finish(&mut self) -> Option<String> {
        if self.lines.is_empty() {
            return None;
        }
        let data = self.lines.join("\n");
        self.lines.clear();
        if data.trim().is_empty() {
            None
        } else {
            Some(data)
        }
    }
}

fn dispatch_sse_event<F>(data: &str, callback: &mut F)
where
    F: FnMut(ServerEvent),
{
    match serde_json::from_str::<ServerEvent>(data) {
        Ok(event) => {
            debug!(event_id = %event.id, event_type = %event.event_type, "received SSE event");
            callback(event);
        }
        Err(e) => warn!(error = %e, "failed to parse SSE event JSON; ignoring event"),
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
fn session_to_conversation(
    session: Session,
    active: &HashMap<String, ConversationStatus>,
) -> Conversation {
    let status = if let Some(status) = active.get(&session.id) {
        status.clone()
    } else {
        let now_ms = chrono::Utc::now().timestamp_millis();
        let recent = now_ms.saturating_sub(session.time.updated) <= RECENT_ERROR_WINDOW_MS;
        match session.outcome.as_deref() {
            Some("succeeded") | Some("interrupted") | Some("") | None => ConversationStatus::Idle,
            Some("error") | Some("failed") if recent => ConversationStatus::Error,
            Some("error") | Some("failed") => ConversationStatus::Idle,
            _ => ConversationStatus::Idle,
        }
    };

    let last_message_at = chrono::DateTime::from_timestamp_millis(session.time.updated);

    let token_count = session.tokens.as_ref().map(|t| t.input + t.output);
    let model = session
        .model
        .as_ref()
        .map(|m| m.id.trim())
        .filter(|id| !id.is_empty())
        .map(str::to_string);

    Conversation {
        id: session.id,
        title: session.title,
        status,
        last_message_at,
        message_count: 0,
        token_count,
        activity: None,
        model,
    }
}

/// 从活跃会话最近消息推导出的动作提示。
#[derive(Debug, Clone, PartialEq, Eq)]
enum ActivityHint {
    Activity(ConversationActivity),
    ToolCalling,
    WaitingInput,
}

/// 工具名 → 细分动作；未知工具回退到通用工具调用状态。
fn classify_tool_name(name: &str) -> ActivityHint {
    let lower = name.to_ascii_lowercase();
    let base = lower.rsplit(['.', ':']).next().unwrap_or(lower.as_str());
    match base {
        "shell" | "bash" | "terminal" | "run_command" | "execute" => {
            ActivityHint::Activity(ConversationActivity::Terminal)
        }
        "edit" | "write" | "patch" | "apply_patch" | "multiedit" | "create_file" => {
            ActivityHint::Activity(ConversationActivity::Coding)
        }
        "read" | "grep" | "glob" | "webfetch" | "websearch" | "find" | "list" | "search" => {
            ActivityHint::Activity(ConversationActivity::Researching)
        }
        "question" | "ask_user_question" => ActivityHint::WaitingInput,
        _ => ActivityHint::ToolCalling,
    }
}

/// 根据 `order=desc` 的最近消息判断当前动作。
///
/// 优先识别仍在 running/streaming 的工具调用；没有执行中工具时，再根据最新
/// assistant 消息是否尚未完成、是否仍在 reasoning 阶段推断“思考中”。已结束
/// 的 assistant 消息（等待下一步工具/回复）返回 `None`，交给粗粒度 Running。
fn classify_activity_messages(messages: &[serde_json::Value]) -> Option<ActivityHint> {
    for message in messages {
        let message_type = message
            .get("type")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        if message_type == "shell" {
            if message.get("status").and_then(serde_json::Value::as_str) == Some("running") {
                return Some(ActivityHint::Activity(ConversationActivity::Terminal));
            }
            continue;
        }
        if message_type != "assistant" {
            continue;
        }

        let content = message.get("content").and_then(serde_json::Value::as_array);
        if let Some(parts) = content {
            for part in parts.iter().rev() {
                if part.get("type").and_then(serde_json::Value::as_str) != Some("tool") {
                    continue;
                }
                let status = part
                    .pointer("/state/status")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                if status == "running" || status == "streaming" {
                    let name = part
                        .get("name")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("");
                    return Some(classify_tool_name(name));
                }
            }
        }

        let completed = message
            .pointer("/time/completed")
            .and_then(serde_json::Value::as_f64)
            .is_some();
        if !completed {
            let first_token = message
                .pointer("/time/firstToken")
                .and_then(serde_json::Value::as_f64)
                .is_some();
            let empty = content.is_none_or(|parts| parts.is_empty());
            let last_type = content
                .and_then(|parts| parts.last())
                .and_then(|part| part.get("type"))
                .and_then(serde_json::Value::as_str);
            if empty || !first_token || last_type == Some("reasoning") {
                return Some(ActivityHint::Activity(ConversationActivity::Thinking));
            }
        }
        // 最新 assistant 消息已决定阶段，不回看更早消息避免陈旧状态。
        return None;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;
    use std::time::{Duration, Instant};

    fn make_session(id: &str, outcome: Option<&str>, updated: i64) -> Session {
        Session {
            id: id.to_string(),
            title: format!("Chat {id}"),
            outcome: outcome.map(str::to_string),
            time: SessionTime {
                created: updated,
                updated,
                busy: None,
                idle: None,
                viewed: None,
            },
            tokens: None,
            model: None,
        }
    }

    /// 依次返回预设 HTTP 响应的最小回环服务器（每个请求一个连接）。
    fn spawn_http_mock(responses: Vec<(u16, String)>) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            for (status, body) in responses {
                let (mut stream, _) = listener.accept().expect("accept request");
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let reason = if status == 200 { "OK" } else { "Error" };
                let resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });
        (format!("http://{addr}"), handle)
    }

    #[test]
    fn client_new_builds() {
        let client = MonitorClient::new(
            "http://127.0.0.1:49374".to_string(),
            "test-pass".to_string(),
        );
        assert!(client.is_ok());
    }

    #[test]
    fn session_to_conversation_active_status_overrides_outcome() {
        let mut active = HashMap::new();
        active.insert("ses_active".to_string(), ConversationStatus::Running);
        active.insert("ses_tool".to_string(), ConversationStatus::ToolCalling);
        active.insert("ses_wait".to_string(), ConversationStatus::WaitingInput);
        active.insert("ses_err".to_string(), ConversationStatus::Error);

        let now = chrono::Utc::now().timestamp_millis();
        let conv = session_to_conversation(make_session("ses_active", None, now), &active);
        assert_eq!(conv.id, "ses_active");
        assert!(matches!(conv.status, ConversationStatus::Running));
        assert_eq!(conv.token_count, None);

        let conv = session_to_conversation(make_session("ses_tool", Some("failed"), now), &active);
        assert!(matches!(conv.status, ConversationStatus::ToolCalling));
        let conv = session_to_conversation(make_session("ses_wait", None, now), &active);
        assert!(matches!(conv.status, ConversationStatus::WaitingInput));
        let conv =
            session_to_conversation(make_session("ses_err", Some("succeeded"), now), &active);
        assert!(matches!(conv.status, ConversationStatus::Error));
    }

    #[test]
    fn session_to_conversation_outcomes() {
        let active = HashMap::new();
        let now = chrono::Utc::now().timestamp_millis();
        let stale = now - RECENT_ERROR_WINDOW_MS - 60_000;

        let idle =
            session_to_conversation(make_session("ses_done", Some("succeeded"), now), &active);
        assert!(matches!(idle.status, ConversationStatus::Idle));

        let interrupted =
            session_to_conversation(make_session("ses_int", Some("interrupted"), now), &active);
        assert!(matches!(interrupted.status, ConversationStatus::Idle));

        let unknown =
            session_to_conversation(make_session("ses_unknown", Some("weird"), now), &active);
        assert!(matches!(unknown.status, ConversationStatus::Idle));

        let recent_failed =
            session_to_conversation(make_session("ses_failed", Some("failed"), now), &active);
        assert!(matches!(recent_failed.status, ConversationStatus::Error));

        // 历史失败会话不应让宠物永久停留在 error 状态。
        let old_failed = session_to_conversation(
            make_session("ses_old_failed", Some("failed"), stale),
            &active,
        );
        assert!(matches!(old_failed.status, ConversationStatus::Idle));
    }

    #[test]
    fn fetch_conversations_propagates_active_endpoint_failure() {
        let session_body = r#"{"data":[{"id":"ses_1","title":"One","outcome":null,"time":{"created":1,"updated":1}}]}"#.to_string();
        let (url, handle) = spawn_http_mock(vec![
            (200, session_body),
            (500, r#"{"error":"boom"}"#.to_string()),
        ]);
        let client = MonitorClient::new(url, "pw".to_string()).unwrap();
        let err = client.fetch_conversations().unwrap_err();
        assert!(matches!(err, MonitorError::Server { status: 500, .. }));
        handle.join().unwrap();
    }

    #[test]
    fn fetch_conversations_maps_active_sessions() {
        let session_body = r#"{"data":[
            {"id":"ses_run","title":"Run","outcome":null,"time":{"created":1,"updated":1},"model":{"id":"anthropic/claude-sonnet","providerID":"anthropic"}},
            {"id":"ses_wait","title":"Wait","outcome":null,"time":{"created":1,"updated":1}}
        ]}"#
        .to_string();
        let active_body =
            r#"{"data":{"ses_run":{"type":"running"},"ses_wait":{"type":"waiting_input"}}}"#
                .to_string();
        let message_body = r#"{"data":[{"type":"assistant","time":{"created":1},"content":[{"type":"tool","name":"shell","state":{"status":"running"}}]}]}"#
            .to_string();
        let (url, handle) = spawn_http_mock(vec![
            (200, session_body),
            (200, active_body),
            (200, message_body),
        ]);
        let client = MonitorClient::new(url, "pw".to_string()).unwrap();
        let convs = client.fetch_conversations().unwrap();
        assert_eq!(convs.len(), 2);
        let run = convs.iter().find(|c| c.id == "ses_run").unwrap();
        assert!(matches!(run.status, ConversationStatus::Running));
        assert_eq!(run.activity, Some(ConversationActivity::Terminal));
        assert_eq!(run.model.as_deref(), Some("anthropic/claude-sonnet"));
        let wait = convs.iter().find(|c| c.id == "ses_wait").unwrap();
        assert!(matches!(wait.status, ConversationStatus::WaitingInput));
        assert_eq!(wait.activity, None);
        assert_eq!(wait.model, None);
        handle.join().unwrap();
    }

    #[test]
    fn classifies_running_tool_names_and_question() {
        assert_eq!(
            classify_tool_name("shell"),
            ActivityHint::Activity(ConversationActivity::Terminal)
        );
        assert_eq!(
            classify_tool_name("functions.edit"),
            ActivityHint::Activity(ConversationActivity::Coding)
        );
        assert_eq!(
            classify_tool_name("read"),
            ActivityHint::Activity(ConversationActivity::Researching)
        );
        assert_eq!(
            classify_tool_name("mystery_tool"),
            ActivityHint::ToolCalling
        );
        assert_eq!(classify_tool_name("question"), ActivityHint::WaitingInput);
    }

    #[test]
    fn classifies_thinking_and_generic_working_phases() {
        let thinking = serde_json::json!({
            "type": "assistant",
            "time": {"created": 1},
            "content": [{"type": "reasoning", "text": "..."}]
        });
        assert_eq!(
            classify_activity_messages(&[thinking]),
            Some(ActivityHint::Activity(ConversationActivity::Thinking))
        );

        let before_first_token = serde_json::json!({
            "type": "assistant",
            "time": {"created": 1},
            "content": []
        });
        assert_eq!(
            classify_activity_messages(&[before_first_token]),
            Some(ActivityHint::Activity(ConversationActivity::Thinking))
        );

        let completed = serde_json::json!({
            "type": "assistant",
            "time": {"created": 1, "completed": 2},
            "content": [{"type": "text", "text": "done"}]
        });
        assert_eq!(classify_activity_messages(&[completed]), None);

        let streaming_text = serde_json::json!({
            "type": "assistant",
            "time": {"created": 1, "firstToken": 2},
            "content": [{"type": "text", "text": "hello"}]
        });
        assert_eq!(classify_activity_messages(&[streaming_text]), None);

        let running_edit = serde_json::json!({
            "type": "assistant",
            "time": {"created": 1},
            "content": [{
                "type": "tool",
                "name": "edit",
                "state": {"status": "running"}
            }]
        });
        assert_eq!(
            classify_activity_messages(&[running_edit]),
            Some(ActivityHint::Activity(ConversationActivity::Coding))
        );

        let running_shell_message = serde_json::json!({
            "type": "shell",
            "status": "running"
        });
        assert_eq!(
            classify_activity_messages(&[running_shell_message]),
            Some(ActivityHint::Activity(ConversationActivity::Terminal))
        );
    }

    #[test]
    fn poll_state_stays_connected_when_info_fails() {
        let (url, handle) = spawn_http_mock(vec![
            (500, r#"{"error":"info down"}"#.to_string()),
            (200, r#"{"data":[]}"#.to_string()),
            (200, r#"{"data":{}}"#.to_string()),
        ]);
        let client = MonitorClient::new(url, "pw".to_string()).unwrap();
        let state = client.poll_state().unwrap();
        assert!(state.connected);
        assert_eq!(state.server_version, None);
        assert_eq!(state.total_conversations, 0);
        handle.join().unwrap();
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
    fn sse_parser_accepts_no_space_and_multiline_data() {
        let mut parser = SseDataBuffer::default();
        assert_eq!(parser.feed_line(": heartbeat"), None);
        assert_eq!(parser.feed_line("event: message"), None);
        assert_eq!(
            parser.feed_line(r#"data:{"id":"e1","type":"a","data":{}}"#),
            None
        );
        assert_eq!(
            parser.feed_line(""),
            Some(r#"{"id":"e1","type":"a","data":{}}"#.to_string())
        );

        assert_eq!(parser.feed_line("data: {\"id\":\"e2\","), None);
        assert_eq!(parser.feed_line("data: \"type\":\"b\",\"data\":{}}"), None);
        assert_eq!(
            parser.feed_line(""),
            Some("{\"id\":\"e2\",\n\"type\":\"b\",\"data\":{}}".to_string())
        );

        // EOF 前未出现空行时也要输出最后一条消息
        assert_eq!(parser.feed_line(r#"data:{"id":"e3"}"#), None);
        assert_eq!(parser.finish(), Some(r#"{"id":"e3"}"#.to_string()));
        assert_eq!(parser.finish(), None);
    }

    #[test]
    fn sse_subscription_delivers_events_and_respects_read_timeout() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind sse mock");
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept sse");
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let body = "data:{\"id\":\"evt_1\",\"type\":\"server.connected\",\"data\":{}}\n\n";
            let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n{body}");
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
            // 保持连接打开且不再发送数据，触发客户端读超时退出
            thread::sleep(Duration::from_millis(600));
        });

        let client = MonitorClient::new(format!("http://{addr}"), "pw".to_string())
            .unwrap()
            .with_sse_read_timeout(Duration::from_millis(150));
        let mut events = Vec::new();
        let start = Instant::now();
        let result = client.subscribe_events(|event| events.push(event));
        assert!(result.is_err(), "idle SSE stream should hit read timeout");
        assert!(start.elapsed() < Duration::from_secs(2));
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event_type, "server.connected");
        handle.join().unwrap();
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
