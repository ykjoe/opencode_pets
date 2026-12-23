//! 服务发现模块。
//!
//! 负责通过 `opencode service status` 发现本地 OpenCode 后台服务器地址，
//! 端口由 OpenCode 动态分配，本模块不做任何端口硬编码。

use crate::error::MonitorError;
use std::process::Command;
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

/// 执行 `opencode service status`，从 stdout 解析 OpenCode 后台服务器地址。
///
/// 返回形如 `http://127.0.0.1:49374` 的字符串。端口由 OpenCode 动态分配，
/// 本函数不做任何端口硬编码。
pub fn discover_server() -> Result<String, MonitorError> {
    let bin = opencode_bin();
    debug!(bin = %bin, "discovering OpenCode server");

    let output = Command::new(&bin)
        .args(["service", "status"])
        .output()
        .map_err(|e| MonitorError::Discovery {
            message: format!("failed to execute `{bin} service status`: {e}"),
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

    info!(url = %trimmed, "discovered OpenCode server");
    Ok(trimmed.to_string())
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
}
