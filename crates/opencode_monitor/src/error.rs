//! 错误类型模块。
//!
//! 定义 `opencode_monitor` 专属的 `MonitorError` 枚举，涵盖服务发现、
//! 认证、HTTP、JSON、服务器响应和模型内部错误。

use thiserror::Error;

/// opencode_monitor 专属错误类型。
#[derive(Debug, Error)]
pub enum MonitorError {
    /// 服务发现失败（`opencode service status` 执行或解析错误）。
    #[error("service discovery failed: {message}")]
    Discovery {
        /// 详细错误描述。
        message: String,
    },

    /// 认证失败（读取或解析 service.json 失败）。
    #[error("authentication failed: {message}")]
    Auth {
        /// 详细错误描述。
        message: String,
    },

    /// HTTP 客户端错误。
    #[error("HTTP client error: {message}")]
    Http {
        /// 详细错误描述。
        message: String,
    },

    /// JSON 序列化/反序列化错误。
    #[error("JSON error: {message}")]
    Json {
        /// 详细错误描述。
        message: String,
    },

    /// 服务器返回非成功状态码或非法响应。
    #[error("server error: status={status}, body={body}")]
    Server {
        /// HTTP 状态码。
        status: u16,
        /// 响应体文本。
        body: String,
    },

    /// 监控数据模型内部错误。
    #[error("model error: {message}")]
    Model {
        /// 详细错误描述。
        message: String,
    },
}

impl From<reqwest::Error> for MonitorError {
    fn from(e: reqwest::Error) -> Self {
        MonitorError::Http {
            message: e.to_string(),
        }
    }
}

impl From<serde_json::Error> for MonitorError {
    fn from(e: serde_json::Error) -> Self {
        MonitorError::Json {
            message: e.to_string(),
        }
    }
}
