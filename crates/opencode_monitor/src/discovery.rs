//! 服务发现模块。
//!
//! 负责自动发现本地 OpenCode 后台服务器地址，端口由 OpenCode 动态分配，
//! 本模块不做任何端口硬编码。
//!
//! 发现顺序：
//! 1. OpenCode 运行时状态文件 `$XDG_STATE_HOME/opencode/service.json`
//!    （默认 `~/.local/state/opencode/service.json`，由 `opencode serve --service`
//!    写入，包含 `url`、`pid`、`version` 等字段）。直接读取无需启动子进程。
//! 2. 回退到官方 CLI：执行 `opencode service status`，从 stdout 解析服务器地址。

use crate::error::MonitorError;
use serde::Deserialize;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tracing::{debug, error, info};

/// OpenCode CLI 二进制路径。优先从环境变量 `OPENCODE_BIN` 读取，
/// 否则使用默认安装路径 `~/.opencode/bin/opencode`。
pub fn opencode_bin() -> String {
    std::env::var("OPENCODE_BIN").unwrap_or_else(|_| {
        std::env::home_dir()
            .map(|h| h.join(".opencode/bin/opencode"))
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| "opencode".to_string())
    })
}

/// OpenCode 运行时状态文件路径：`$XDG_STATE_HOME/opencode/service.json`。
///
/// 默认解析为 `~/.local/state/opencode/service.json`，与 OpenCode 的
/// `opencode debug paths` 输出中的 `state` 目录一致。
pub fn state_service_file_path() -> PathBuf {
    let base = std::env::var("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            std::env::home_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".local/state")
        });
    base.join("opencode").join("service.json")
}

/// 运行时状态文件中与发现相关的字段（只反序列化需要的部分）。
#[derive(Debug, Deserialize)]
struct StateServiceFile {
    url: Option<String>,
}

/// 从运行时状态文件内容中解析服务器 URL（纯函数，便于测试）。
fn parse_state_service_url(content: &str) -> Result<String, MonitorError> {
    let parsed: StateServiceFile =
        serde_json::from_str(content).map_err(|e| MonitorError::Discovery {
            message: format!("failed to parse OpenCode state service.json: {e}"),
        })?;

    let url = parsed.url.ok_or_else(|| MonitorError::Discovery {
        message: "OpenCode state service.json has no `url` field".to_string(),
    })?;

    let trimmed = url.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err(MonitorError::Discovery {
            message: format!("invalid server url in state service.json: {trimmed}"),
        });
    }
    Ok(trimmed.trim_end_matches('/').to_string())
}

/// 尝试从 OpenCode 运行时状态文件读取服务器地址。
fn discover_from_state_file() -> Result<String, MonitorError> {
    let path = state_service_file_path();
    debug!(path = ?path, "reading OpenCode runtime state service.json");

    let content = std::fs::read_to_string(&path).map_err(|e| MonitorError::Discovery {
        message: format!("failed to read state file {path:?}: {e}"),
    })?;

    let url = parse_state_service_url(&content)?;
    debug!(url = %url, path = ?path, "discovered OpenCode server from state file");
    Ok(url)
}

/// CLI 发现的最长等待时间，避免子进程卡住导致命令调用长时间阻塞。
const CLI_DISCOVERY_TIMEOUT: Duration = Duration::from_secs(3);

/// 执行 `opencode service status`，从 stdout 解析 OpenCode 后台服务器地址。
fn discover_from_cli() -> Result<String, MonitorError> {
    let bin = opencode_bin();
    debug!(bin = %bin, "discovering OpenCode server via CLI");

    let mut child = Command::new(&bin)
        .args(["service", "status"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| MonitorError::Discovery {
            message: format!("failed to execute `{bin} service status`: {e}"),
        })?;

    let deadline = Instant::now() + CLI_DISCOVERY_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(MonitorError::Discovery {
                        message: format!(
                            "`{bin} service status` timed out after {}s",
                            CLI_DISCOVERY_TIMEOUT.as_secs()
                        ),
                    });
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(MonitorError::Discovery {
                    message: format!("failed to wait for `{bin} service status`: {e}"),
                });
            }
        }
    }

    let output = child
        .wait_with_output()
        .map_err(|e| MonitorError::Discovery {
            message: format!("failed to collect `{bin} service status` output: {e}"),
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        error!(stderr = %stderr, "opencode service status failed");
        return Err(MonitorError::Discovery {
            message: format!(
                "`{bin} service status` exited with code {:?}: {stderr}",
                output.status.code()
            ),
        });
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let trimmed = stdout.trim();

    if trimmed.is_empty() {
        return Err(MonitorError::Discovery {
            message: format!("`{bin} service status` returned empty output"),
        });
    }

    Ok(trimmed.trim_end_matches('/').to_string())
}

/// 自动发现 OpenCode 后台服务器地址。
///
/// 优先读取 OpenCode 运行时状态文件（快、无需启动子进程）；
/// 若状态文件不可用（不存在、字段缺失或格式错误），回退到
/// `opencode service status` CLI。返回形如 `http://127.0.0.1:49374` 的字符串。
pub fn discover_server() -> Result<String, MonitorError> {
    match discover_from_state_file() {
        Ok(url) => {
            info!(url = %url, source = "state_file", "discovered OpenCode server");
            Ok(url)
        }
        Err(state_err) => {
            debug!(error = %state_err, "state file discovery failed, falling back to CLI");
            match discover_from_cli() {
                Ok(url) => {
                    info!(url = %url, source = "cli", "discovered OpenCode server");
                    Ok(url)
                }
                Err(cli_err) => Err(MonitorError::Discovery {
                    message: format!(
                        "state file discovery failed ({state_err}); CLI discovery failed ({cli_err})"
                    ),
                }),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opencode_bin_uses_env_var_when_set() {
        // OPENCODE_BIN 环境变量优先级最高
        unsafe {
            std::env::set_var("OPENCODE_BIN", "/custom/path/opencode");
        }
        let bin = opencode_bin();
        assert_eq!(bin, "/custom/path/opencode");
        unsafe {
            std::env::remove_var("OPENCODE_BIN");
        }
    }

    #[test]
    fn opencode_bin_defaults_to_home_path() {
        // 未设置 OPENCODE_BIN 时回退到 ~/.opencode/bin/opencode
        unsafe {
            std::env::remove_var("OPENCODE_BIN");
        }
        let bin = opencode_bin();
        let expected = std::env::home_dir()
            .map(|h| h.join(".opencode/bin/opencode"))
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| "opencode".to_string());
        assert_eq!(bin, expected);
    }

    #[test]
    fn parse_state_service_url_reads_url_field() {
        let content = r#"{
            "id": "abc",
            "version": "2.4.5",
            "url": "http://127.0.0.1:49374",
            "pid": 123
        }"#;
        let url = parse_state_service_url(content).unwrap();
        assert_eq!(url, "http://127.0.0.1:49374");
    }

    #[test]
    fn parse_state_service_url_strips_trailing_slash() {
        let content = r#"{"url":"http://127.0.0.1:49374/"}"#;
        let url = parse_state_service_url(content).unwrap();
        assert_eq!(url, "http://127.0.0.1:49374");
    }

    #[test]
    fn parse_state_service_url_rejects_missing_url() {
        let err = parse_state_service_url(r#"{"pid": 123}"#).unwrap_err();
        assert!(matches!(err, MonitorError::Discovery { .. }));
    }

    #[test]
    fn parse_state_service_url_rejects_invalid_scheme() {
        let err = parse_state_service_url(r#"{"url":"ws://127.0.0.1:1"}"#).unwrap_err();
        assert!(matches!(err, MonitorError::Discovery { .. }));
    }
}
