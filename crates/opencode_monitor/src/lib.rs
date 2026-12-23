#![warn(missing_docs)]

//! `opencode_monitor` — OpenCode (2.x) 后台服务的客户端监控终端。
//!
//! 本 crate 负责发现、认证并轮询（或通过 WebSocket/ACP 订阅）已经运行的
//! OpenCode 后台服务器，读取对话列表与状态，供 Tauri 前端消费。
//! 本 crate 是 **client terminal**，不是服务器或管理器：
//! 不启动、不停止、不重启、不代理 OpenCode 进程，也不直接读取
//! `~/.local/share/opencode/opencode.db`。

/// 认证模块：从 service.json 加载 OpenCode 密码。
pub mod auth;
pub mod client;
pub mod discovery;
pub mod error;
pub mod model;

pub use client::{MonitorClient, ServerEvent};
pub use discovery::{discover_server, opencode_bin};
pub use error::MonitorError;
pub use model::{Conversation, ConversationStatus, MonitorState, parse_conversation_status};

/// opencode_monitor 库版本（等同于 `CARGO_PKG_VERSION`）。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
