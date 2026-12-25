//! 数据模型模块。
//!
//! 定义 OpenCode 对话 (`Conversation`)、对话状态 (`ConversationStatus`)
//! 以及聚合监控状态 (`MonitorState`)，供 Tauri 前端消费。

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tracing::warn;

/// 单个 OpenCode 会话/对话的状态。
///
/// 此模型来自 OpenCode 后台服务的 v2 API / ACP 响应，客户端只读，不修改。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Conversation {
    /// 会话唯一 ID。
    pub id: String,
    /// 会话标题。
    pub title: String,
    /// 当前对话状态。
    pub status: ConversationStatus,
    /// 最后一条消息的时间戳，可能为空。
    pub last_message_at: Option<DateTime<Utc>>,
    /// 消息总数。
    pub message_count: u64,
    /// Token 总数，可能为空。
    pub token_count: Option<u64>,
}

/// OpenCode 对话状态枚举。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConversationStatus {
    /// 空闲，无活跃任务。
    Idle,
    /// 正在运行/生成中。
    Running,
    /// 等待用户输入。
    WaitingInput,
    /// 正在调用工具。
    ToolCalling,
    /// 出现错误。
    Error,
    /// 未知状态，保存原始字符串以便兼容未来新增状态。
    Unknown(String),
}

impl std::fmt::Display for ConversationStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConversationStatus::Idle => write!(f, "idle"),
            ConversationStatus::Running => write!(f, "running"),
            ConversationStatus::WaitingInput => write!(f, "waiting_input"),
            ConversationStatus::ToolCalling => write!(f, "tool_calling"),
            ConversationStatus::Error => write!(f, "error"),
            ConversationStatus::Unknown(s) => write!(f, "unknown({s})"),
        }
    }
}

/// 聚合的监控状态，对外暴露给 Tauri 前端。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MonitorState {
    /// 是否已成功连接到 OpenCode 服务器。
    pub connected: bool,
    /// OpenCode 服务器地址。
    pub server_url: String,
    /// OpenCode 服务器版本，可能为空。
    pub server_version: Option<String>,
    /// 服务器所在设备名（悬停弹窗展示用，可能为空）。
    pub device_name: Option<String>,
    /// 当前活跃对话数（非 idle 状态）。
    pub active_conversations: u32,
    /// 对话总数。
    pub total_conversations: u32,
    /// 对话列表。
    pub conversations: Vec<Conversation>,
    /// 状态最后更新时间。
    pub updated_at: DateTime<Utc>,
}

impl MonitorState {
    /// 根据当前对话列表计算活跃对话数（排除 Idle 和 Unknown）。
    pub fn compute_active(&mut self) {
        self.active_conversations = self
            .conversations
            .iter()
            .filter(|c| {
                matches!(
                    c.status,
                    ConversationStatus::Running
                        | ConversationStatus::WaitingInput
                        | ConversationStatus::ToolCalling
                        | ConversationStatus::Error
                )
            })
            .count() as u32;
        self.total_conversations = self.conversations.len() as u32;
    }

    /// 是否存在任一错误状态的对话。
    pub fn has_error(&self) -> bool {
        self.conversations
            .iter()
            .any(|c| matches!(c.status, ConversationStatus::Error))
    }

    /// 是否存在任一等待输入的对话。
    pub fn has_waiting_input(&self) -> bool {
        self.conversations
            .iter()
            .any(|c| matches!(c.status, ConversationStatus::WaitingInput))
    }
}

impl Default for MonitorState {
    fn default() -> Self {
        Self {
            connected: false,
            server_url: String::new(),
            server_version: None,
            device_name: None,
            active_conversations: 0,
            total_conversations: 0,
            conversations: Vec::new(),
            updated_at: Utc::now(),
        }
    }
}

/// 将服务器返回的原始状态字符串解析为 `ConversationStatus`。
/// 无法识别的字符串会映射为 `Unknown` 并记录一条 tracing 警告。
pub fn parse_conversation_status(raw: &str) -> ConversationStatus {
    match raw {
        "idle" => ConversationStatus::Idle,
        "running" => ConversationStatus::Running,
        "waiting_input" => ConversationStatus::WaitingInput,
        "tool_calling" => ConversationStatus::ToolCalling,
        "error" => ConversationStatus::Error,
        other => {
            warn!(status = %other, "unknown conversation status from server");
            ConversationStatus::Unknown(other.to_string())
        }
    }
}
