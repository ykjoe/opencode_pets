//! 应用配置模块。
//!
//! 负责读写 OpenCode Pets 的本地配置（`~/.config/opencode-pets/config.json`），
//! 保存用户配置的 OpenCode 服务器列表以及当前宠物正在监控的服务器。
//!
//! 多服务器设计说明：
//! - `servers` 是服务器配置列表，每个条目有稳定 `id`，可单独指定 URL 与密码；
//! - `active_server_id = None` 表示“自动发现模式”（读取 OpenCode 运行时状态文件 /
//!   CLI，密码读取 `~/.config/opencode/service.json`）；
//! - 监控命令均接受可选 `server_id`，为后续“单悬浮窗多宠物轮询显示”预留扩展点。

use crate::logging;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// 单个 OpenCode 服务器配置。
///
/// `url` 与 `password` 都允许留空：
/// - `url` 留空时通过 `opencode_monitor` 的自动发现机制获取地址；
/// - `password` 留空时读取 `~/.config/opencode/service.json` 中的密码。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServerProfile {
    /// 稳定唯一标识，供监控命令按服务器区分。
    #[serde(default)]
    pub id: String,
    /// 显示名称。
    #[serde(default)]
    pub name: String,
    /// 服务器地址（如 `http://127.0.0.1:49374`），留空表示自动发现。
    #[serde(default)]
    pub url: String,
    /// 认证密码，留空表示读取 `~/.config/opencode/service.json`。
    #[serde(default)]
    pub password: String,
}

/// 界面主题偏好。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreference {
    /// 跟随系统亮色/暗色设置。
    #[default]
    System,
    /// 强制亮色。
    Light,
    /// 强制暗色。
    Dark,
}

fn default_true() -> bool {
    true
}

/// 应用持久化配置。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AppConfig {
    /// 用户配置的服务器列表（自动发现的本地 OpenCode 不在此列表中，由 `active_server_id = None` 表示）。
    #[serde(default)]
    pub servers: Vec<ServerProfile>,
    /// 当前宠物监控的服务器 ID；`None` 表示自动发现的本地 OpenCode。
    #[serde(default)]
    pub active_server_id: Option<String>,
    /// 宠物窗口是否始终置顶。
    #[serde(default = "default_true")]
    pub always_on_top: bool,
    /// 菜单、设置、日志等界面窗口的主题偏好。
    #[serde(default)]
    pub theme: ThemePreference,
    /// OpenCode Desktop 可执行文件路径（可填安装目录）；留空时自动查找常见安装位置。
    #[serde(default)]
    pub opencode_desktop_path: String,
    /// OpenCode CLI 可执行文件路径（可填命令名或完整路径）；留空时自动查找。
    #[serde(default)]
    pub opencode_cli_path: String,
    /// 当前宠物形象 ID：`deepseek` 为内置形象，其余为用户自定义形象。
    #[serde(default = "default_skin_id")]
    pub pet_skin_id: String,
    /// 宠物显示缩放（0.5–2.0，默认 1.0）；宠物窗口尺寸与前端形象会同步缩放。
    #[serde(default = "default_pet_scale")]
    pub pet_scale: f64,
    /// 是否在宠物正上方显示单行任务状态气泡。
    #[serde(default = "default_true")]
    pub pet_show_bubble: bool,
    /// 是否在宠物正下方显示悬停信息弹窗。
    #[serde(default = "default_true")]
    pub pet_show_hover: bool,
    /// 顶部状态气泡字号（逻辑像素，8–28，默认 12）；不随宠物缩放变化。
    #[serde(default = "default_pet_bubble_font_size")]
    pub pet_bubble_font_size: f64,
    /// 底部悬停弹窗字号（逻辑像素，8–28，默认 12）；不随宠物缩放变化。
    #[serde(default = "default_pet_hover_font_size")]
    pub pet_hover_font_size: f64,
}

fn default_skin_id() -> String {
    crate::skins::BUILTIN_SKIN_ID.to_string()
}

fn default_pet_scale() -> f64 {
    1.0
}

fn default_pet_bubble_font_size() -> f64 {
    crate::pet_layout::DEFAULT_PET_FONT_SIZE
}

fn default_pet_hover_font_size() -> f64 {
    crate::pet_layout::DEFAULT_PET_FONT_SIZE
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            servers: Vec::new(),
            active_server_id: None,
            always_on_top: true,
            theme: ThemePreference::System,
            opencode_desktop_path: String::new(),
            opencode_cli_path: String::new(),
            pet_skin_id: default_skin_id(),
            pet_scale: default_pet_scale(),
            pet_show_bubble: true,
            pet_show_hover: true,
            pet_bubble_font_size: default_pet_bubble_font_size(),
            pet_hover_font_size: default_pet_hover_font_size(),
        }
    }
}

/// 配置文件路径：`$XDG_CONFIG_HOME/opencode-pets/config.json`。
///
/// 默认解析为 `~/.config/opencode-pets/config.json`；Windows 下使用 `%APPDATA%`。
pub fn config_file_path() -> PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| default_config_base());
    base.join("opencode-pets").join("config.json")
}

fn default_config_base() -> PathBuf {
    #[cfg(windows)]
    if let Ok(appdata) = std::env::var("APPDATA") {
        return PathBuf::from(appdata);
    }
    std::env::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".config")
}

/// 读取配置；文件不存在时返回默认配置（自动发现模式），解析失败时记录警告并返回默认配置。
pub fn load_config() -> AppConfig {
    let path = config_file_path();
    let content = match fs::read_to_string(&path) {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return AppConfig::default(),
        Err(e) => {
            logging::log(
                "WARN",
                format!("读取宠物配置失败 ({path:?}): {e}，使用默认配置"),
            );
            return AppConfig::default();
        }
    };

    match serde_json::from_str::<AppConfig>(&content) {
        Ok(cfg) => cfg,
        Err(e) => {
            logging::log(
                "WARN",
                format!("解析宠物配置失败 ({path:?}): {e}，使用默认配置"),
            );
            AppConfig::default()
        }
    }
}

/// 规范化配置：裁剪空白、补全名称与 ID、校验 URL 与当前服务器引用。
pub fn normalize_config(mut config: AppConfig) -> Result<AppConfig, String> {
    let mut servers: Vec<ServerProfile> = Vec::with_capacity(config.servers.len());
    for mut server in config.servers.drain(..) {
        server.id = server.id.trim().to_string();
        server.name = server.name.trim().to_string();
        server.url = server.url.trim().trim_end_matches('/').to_string();
        server.password = server.password.trim().to_string();

        if server.name.is_empty() {
            server.name = "OpenCode".to_string();
        }
        if server.id.is_empty() {
            server.id = generate_server_id(&servers);
        }
        if servers.iter().any(|s| s.id == server.id) {
            // 重复 ID 时重新生成，避免监控命令指向歧义
            server.id = generate_server_id(&servers);
        }
        let url_is_valid = server.url.is_empty()
            || server.url.starts_with("http://")
            || server.url.starts_with("https://");
        if !url_is_valid {
            return Err(format!(
                "服务器「{}」的地址必须以 http:// 或 https:// 开头",
                server.name
            ));
        }
        servers.push(server);
    }

    if let Some(active) = config.active_server_id.as_deref()
        && !servers.iter().any(|s| s.id == active)
    {
        // 被引用的服务器已被删除，回退到自动发现
        config.active_server_id = None;
    }

    config.opencode_desktop_path = config.opencode_desktop_path.trim().to_string();
    config.opencode_cli_path = config.opencode_cli_path.trim().to_string();
    config.pet_skin_id = config.pet_skin_id.trim().to_string();
    if config.pet_skin_id.is_empty() {
        config.pet_skin_id = default_skin_id();
    }
    config.pet_scale = crate::pet_layout::normalize_pet_scale(config.pet_scale);
    config.pet_bubble_font_size =
        crate::pet_layout::normalize_pet_font_size(config.pet_bubble_font_size);
    config.pet_hover_font_size =
        crate::pet_layout::normalize_pet_font_size(config.pet_hover_font_size);
    config.servers = servers;
    Ok(config)
}

fn generate_server_id(existing: &[ServerProfile]) -> String {
    let mut millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    loop {
        let candidate = format!("srv-{millis}");
        if !existing.iter().any(|s| s.id == candidate) {
            return candidate;
        }
        millis += 1;
    }
}

/// 保存配置到磁盘（写入前先规范化）。
pub fn save_config(config: AppConfig) -> Result<AppConfig, String> {
    let config = normalize_config(config)?;
    let path = config_file_path();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)
            .map_err(|e| format!("创建配置目录失败 ({}): {e}", dir.display()))?;
    }
    let content =
        serde_json::to_string_pretty(&config).map_err(|e| format!("序列化配置失败: {e}"))?;
    fs::write(&path, content).map_err(|e| format!("写入配置失败 ({}): {e}", path.display()))?;

    // 配置中可能包含密码，尽量收紧文件权限（仅 Unix）。
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }

    Ok(config)
}

/// 根据服务器 ID 查找配置条目；`None` 或找不到时返回 `None`（自动发现模式）。
pub fn find_server<'a>(
    config: &'a AppConfig,
    server_id: Option<&str>,
) -> Option<&'a ServerProfile> {
    let id = server_id?;
    config.servers.iter().find(|s| s.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_trims_and_fills_defaults() {
        let cfg = AppConfig {
            servers: vec![ServerProfile {
                id: String::new(),
                name: "  ".to_string(),
                url: " http://127.0.0.1:1234/ ".to_string(),
                password: " secret ".to_string(),
            }],
            active_server_id: None,
            ..AppConfig::default()
        };
        let normalized = normalize_config(cfg).unwrap();
        let s = &normalized.servers[0];
        assert_eq!(s.name, "OpenCode");
        assert_eq!(s.url, "http://127.0.0.1:1234");
        assert_eq!(s.password, "secret");
        assert!(!s.id.is_empty());
    }

    #[test]
    fn normalize_rejects_invalid_url_scheme() {
        let cfg = AppConfig {
            servers: vec![ServerProfile {
                id: "a".to_string(),
                name: "Bad".to_string(),
                url: "ws://127.0.0.1:1".to_string(),
                password: String::new(),
            }],
            active_server_id: None,
            ..AppConfig::default()
        };
        assert!(normalize_config(cfg).is_err());
    }

    #[test]
    fn normalize_resets_missing_active_server() {
        let cfg = AppConfig {
            servers: vec![ServerProfile {
                id: "a".to_string(),
                name: "A".to_string(),
                url: String::new(),
                password: String::new(),
            }],
            active_server_id: Some("missing".to_string()),
            ..AppConfig::default()
        };
        let normalized = normalize_config(cfg).unwrap();
        assert_eq!(normalized.active_server_id, None);
    }

    #[test]
    fn missing_optional_fields_fall_back_to_defaults() {
        let cfg: AppConfig =
            serde_json::from_str(r#"{"servers":[],"active_server_id":null}"#).unwrap();
        assert!(cfg.always_on_top);
        assert_eq!(cfg.theme, ThemePreference::System);
        assert!(cfg.opencode_desktop_path.is_empty());
        assert!(cfg.opencode_cli_path.is_empty());
        assert_eq!(cfg.pet_scale, 1.0);
        assert!(cfg.pet_show_bubble);
        assert!(cfg.pet_show_hover);
        assert_eq!(cfg.pet_bubble_font_size, 12.0);
        assert_eq!(cfg.pet_hover_font_size, 12.0);
    }

    #[test]
    fn normalize_clamps_pet_scale_and_defaults_skin() {
        let cfg = AppConfig {
            pet_scale: 9.0,
            pet_skin_id: "  ".to_string(),
            ..AppConfig::default()
        };
        let normalized = normalize_config(cfg).unwrap();
        assert_eq!(normalized.pet_scale, 2.0);
        assert_eq!(normalized.pet_skin_id, "deepseek");
    }

    #[test]
    fn normalize_clamps_pet_font_sizes() {
        let cfg = AppConfig {
            pet_bubble_font_size: 99.0,
            pet_hover_font_size: 2.0,
            ..AppConfig::default()
        };
        let normalized = normalize_config(cfg).unwrap();
        assert_eq!(normalized.pet_bubble_font_size, 28.0);
        assert_eq!(normalized.pet_hover_font_size, 8.0);

        let cfg = AppConfig {
            pet_bubble_font_size: 14.6,
            pet_hover_font_size: f64::NAN,
            ..AppConfig::default()
        };
        let normalized = normalize_config(cfg).unwrap();
        assert_eq!(normalized.pet_bubble_font_size, 15.0);
        assert_eq!(normalized.pet_hover_font_size, 12.0);
    }

    #[test]
    fn normalize_trims_opencode_executable_paths() {
        let cfg = AppConfig {
            opencode_desktop_path: "  /opt/opencode-desktop  ".to_string(),
            opencode_cli_path: " /usr/local/bin/opencode ".to_string(),
            ..AppConfig::default()
        };
        let normalized = normalize_config(cfg).unwrap();
        assert_eq!(normalized.opencode_desktop_path, "/opt/opencode-desktop");
        assert_eq!(normalized.opencode_cli_path, "/usr/local/bin/opencode");
    }

    #[test]
    fn find_server_by_id() {
        let cfg = AppConfig {
            servers: vec![ServerProfile {
                id: "srv-1".to_string(),
                name: "Local".to_string(),
                url: "http://127.0.0.1:1234".to_string(),
                password: String::new(),
            }],
            active_server_id: Some("srv-1".to_string()),
            ..AppConfig::default()
        };
        assert_eq!(
            find_server(&cfg, Some("srv-1")).map(|s| s.name.as_str()),
            Some("Local")
        );
        assert!(find_server(&cfg, None).is_none());
        assert!(find_server(&cfg, Some("other")).is_none());
    }
}
