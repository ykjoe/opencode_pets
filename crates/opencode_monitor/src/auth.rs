use crate::error::MonitorError;
use serde::Deserialize;
use std::path::Path;
use tracing::{debug, error, info};

/// OpenCode service.json 配置结构，只取 password 字段。
#[derive(Debug, Deserialize)]
pub struct ServiceConfig {
    /// OpenCode 后台服务器认证密码。
    pub password: String,
}

/// service.json 默认路径：`~/.config/opencode/service.json`。
pub fn service_config_path() -> String {
    std::env::home_dir()
        .map(|h| h.join(".config/opencode/service.json"))
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| "~/.config/opencode/service.json".to_string())
}

/// 从 service.json 文件中加载 OpenCode 认证密码。
pub fn load_password(path: &Path) -> Result<String, MonitorError> {
    debug!(path = ?path, "loading OpenCode service password");

    let content = std::fs::read_to_string(path)
        .map_err(|e| MonitorError::Auth {
            message: format!("failed to read {path:?}: {e}"),
        })?;

    let config: ServiceConfig = serde_json::from_str(&content)
        .map_err(|e| MonitorError::Auth {
            message: format!("failed to parse {path:?}: {e}"),
        })?;

    if config.password.is_empty() {
        error!(path = ?path, "password field is empty");
        return Err(MonitorError::Auth {
            message: format!("password field in {path:?} is empty"),
        });
    }

    info!(path = ?path, "loaded OpenCode service password");
    Ok(config.password)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn load_password_from_valid_json() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("service.json");
        fs::write(&path, r#"{"password":"abc123"}"#).unwrap();

        let pw = load_password(&path).unwrap();
        assert_eq!(pw, "abc123");
    }

    #[test]
    fn load_password_from_empty_json_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("service.json");
        fs::write(&path, r#"{}"#).unwrap();

        let err = load_password(&path).unwrap_err();
        assert!(matches!(err, crate::error::MonitorError::Auth { .. }));
    }
}
