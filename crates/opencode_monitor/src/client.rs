//! HTTP 客户端模块。
//!
//! 提供 `MonitorClient`，负责向 OpenCode 后台服务器发送已认证的
//! HTTP 请求，获取对话列表和监控状态。API 端点路径目前为占位，
//! 实现阶段需确认真实路径。

use crate::error::MonitorError;
use crate::model::{Conversation, MonitorState};
use reqwest::blocking::Client;
use serde::de::DeserializeOwned;
use std::time::Duration;
use tracing::{debug, error, info, warn};

/// OpenCode v2 API 端点路径占位。
///
/// TODO: 这些路径在实现阶段需通过 `opencode api` / 抓包确认，见 ARCHITECTURE.md TBD。
/// 当前使用占位值，实际请求前必须替换为真实端点。
pub const API_CONVERSATIONS_PATH: &str = "/api/v1/conversations"; // TBD

/// OpenCode v2 API 监控状态端点路径占位。
///
/// TODO: 同上，实现阶段确认后替换。
pub const API_STATE_PATH: &str = "/api/v1/monitor/state"; // TBD

/// 请求超时时间。
const REQUEST_TIMEOUT_SECS: u64 = 10;

/// OpenCode 服务器 HTTP 客户端。
///
/// 使用阻塞式 reqwest 客户端，适合在 Tauri 的 `spawn_blocking` 中调用。
pub struct MonitorClient {
    client: Client,
    base_url: String,
    password: String,
}

impl MonitorClient {
    /// 创建新客户端。
    pub fn new(base_url: String, password: String) -> Result<Self, MonitorError> {
        let client = Client::builder()
            .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
            .build()
            .map_err(|e| MonitorError::Http {
                message: format!("failed to build HTTP client: {e}"),
            })?;

        debug!(url = %base_url, "created OpenCode monitor client");
        Ok(Self {
            client,
            base_url,
            password,
        })
    }

    /// 构造带认证的完整请求 URL。
    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url.trim_end_matches('/'), path)
    }

    /// 构造认证请求构建器。
    ///
    /// TODO: 认证 Header 格式（Bearer / Basic / 自定义）在实现阶段确认，
    /// 见 ARCHITECTURE.md §10 TBD。当前使用 `Authorization: Bearer <password>` 作为占位。
    fn authenticated_request(&self, method: reqwest::Method, url: &str) -> reqwest::blocking::RequestBuilder {
        debug!(url, method = ?method, "building authenticated request");
        self.client
            .request(method, url)
            .header("Authorization", format!("Bearer {}", self.password))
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
            return Err(MonitorError::Server { status: status_code, body: text });
        }

        debug!(url, status = %status, "successful GET response");
        let value: T = serde_json::from_str(&text)
            .map_err(|e| MonitorError::Json {
                message: format!("failed to parse response from {url}: {e}"),
            })?;
        Ok(value)
    }

    /// 获取对话列表。
    ///
    /// TODO: 实际端点路径 TBD，当前使用 `API_CONVERSATIONS_PATH` 占位。
    pub fn fetch_conversations(&self) -> Result<Vec<Conversation>, MonitorError> {
        info!("fetching conversation list");
        let convs: Vec<Conversation> = self.get_json(API_CONVERSATIONS_PATH)?;
        debug!(count = convs.len(), "fetched conversations");
        Ok(convs)
    }

    /// 获取聚合监控状态。
    ///
    /// TODO: 实际端点路径 TBD，当前使用 `API_STATE_PATH` 占位。
    pub fn fetch_state(&self) -> Result<MonitorState, MonitorError> {
        info!("fetching monitor state");
        let state: MonitorState = self.get_json(API_STATE_PATH)?;
        debug!(connected = state.connected, active = state.active_conversations, "fetched monitor state");
        Ok(state)
    }

    /// 轮询获取完整监控状态（对话列表 + 聚合状态）。
    ///
    /// 若服务器没有聚合状态端点，则通过对话列表端点自行聚合。
    pub fn poll_state(&self) -> Result<MonitorState, MonitorError> {
        // 优先尝试聚合状态端点（若存在）。
        match self.fetch_state() {
            Ok(state) => return Ok(state),
            Err(e) => {
                warn!(error = %e, "aggregate state endpoint failed, falling back to conversation list");
            }
        }

        // 降级：通过对话列表自行聚合。
        let conversations = self.fetch_conversations()?;
        let mut state = MonitorState {
            connected: true,
            server_url: self.base_url.clone(),
            server_version: None,
            active_conversations: 0,
            total_conversations: 0,
            conversations,
            updated_at: chrono::Utc::now(),
        };
        state.compute_active();
        Ok(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_new_builds() {
        let client = MonitorClient::new("http://127.0.0.1:49374".to_string(), "test-pass".to_string());
        assert!(client.is_ok());
    }
}
