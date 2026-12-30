//! 自定义宠物形象存储。
//!
//! 状态机固定为 [`SKIN_STATES`] 中的 12 个状态（9 个 OpenCode 原生状态 + 2 个高优先级
//! 交互状态 `drag` / `wave` + 1 个连接降级状态）；每套自定义形象为每个状态保存一张
//! 图片（以 data URL 形式存取），未提供的状态由前端回退到空闲形象。内置的
//! DeepSeek 形象打包在前端资源里，不写入本文件。
//!
//! 自定义形象保存在配置目录下的 `skins.json`，与主配置文件分离，避免保存普通设置时
//! 覆盖图片数据。

use crate::logging;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::PathBuf;

/// 内置 DeepSeek 形象的固定 ID。
pub const BUILTIN_SKIN_ID: &str = "deepseek";

/// 固定状态机的状态 ID（顺序与前端状态列表一致，与设置页的状态图片一一对应）。
///
/// `drag` / `wave` 是客户端高优先级交互状态（拖拽 / 点击回应），触发后打断当前动作；
/// 与前端 `SKIN_STATES`（src/skins.js）保持同步。
pub const SKIN_STATES: [&str; 12] = [
    "idle",
    "working",
    "thinking",
    "coding",
    "terminal",
    "researching",
    "tool",
    "waiting",
    "error",
    "drag",
    "wave",
    "disconnected",
];

/// 允许的图片 MIME 子类型（data URL 中 `data:image/<subtype>;base64,` 的部分）。
const ALLOWED_IMAGE_SUBTYPES: [&str; 5] = ["png", "jpeg", "jpg", "webp", "gif"];

/// 单张图片 base64 载荷的最大长度（8 MB base64 约等于 6 MB 原始图片数据）。
const MAX_IMAGE_DATA_URL_LEN: usize = 8 * 1024 * 1024;

/// 一套自定义宠物形象。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct CustomSkin {
    /// 稳定唯一 ID；新建时留空，由后端生成 `custom-<millis>`。
    #[serde(default)]
    pub id: String,
    /// 展示名称。
    #[serde(default)]
    pub name: String,
    /// 状态 ID → 图片 data URL（`data:image/png;base64,...`）。
    #[serde(default)]
    pub images: BTreeMap<String, String>,
}

/// 自定义形象文件路径：与 `config.json` 同目录的 `skins.json`。
pub fn skins_file_path() -> PathBuf {
    crate::config::config_file_path().with_file_name("skins.json")
}

/// 读取自定义形象列表；文件不存在或解析失败时返回空列表并记录警告。
pub fn load_custom_skins() -> Vec<CustomSkin> {
    let path = skins_file_path();
    let content = match fs::read_to_string(&path) {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => {
            logging::log(
                "WARN",
                format!("读取自定义形象失败 ({path:?}): {e}，忽略自定义形象"),
            );
            return Vec::new();
        }
    };

    match serde_json::from_str::<Vec<CustomSkin>>(&content) {
        Ok(skins) => {
            let before = skins.len();
            let sanitized = sanitize_loaded_skins(skins);
            if sanitized.len() != before {
                logging::log(
                    "WARN",
                    format!(
                        "自定义形象文件中有 {} 条无效记录已被忽略 ({path:?})",
                        before - sanitized.len()
                    ),
                );
            }
            sanitized
        }
        Err(e) => {
            logging::log(
                "WARN",
                format!("解析自定义形象失败 ({path:?}): {e}，忽略自定义形象"),
            );
            Vec::new()
        }
    }
}

/// 读取时清洗自定义形象：丢弃非法/保留/重复 ID、裁剪过长名称、过滤非法状态与图片条目。
/// 手工编辑或损坏的 skins.json 不应让前端加载外链、SVG 或未知状态。
fn sanitize_loaded_skins(skins: Vec<CustomSkin>) -> Vec<CustomSkin> {
    let mut seen = HashSet::new();
    skins
        .into_iter()
        .filter_map(|skin| sanitize_loaded_skin(skin, &mut seen))
        .collect()
}

fn sanitize_loaded_skin(skin: CustomSkin, seen: &mut HashSet<String>) -> Option<CustomSkin> {
    let id = skin.id.trim().to_string();
    if !is_safe_skin_id(&id) || id == BUILTIN_SKIN_ID || !seen.insert(id.clone()) {
        return None;
    }
    let mut name = skin.name.trim().to_string();
    if name.is_empty() {
        name = "自定义形象".to_string();
    }
    if name.chars().count() > 40 {
        name = name.chars().take(40).collect();
    }
    let mut images = BTreeMap::new();
    for (state, data) in skin.images {
        let state = state.trim();
        if !SKIN_STATES.contains(&state) {
            continue;
        }
        let data = data.trim();
        if is_supported_image_data_url(data) {
            images.insert(state.to_string(), data.to_string());
        }
    }
    if images.is_empty() {
        return None;
    }
    Some(CustomSkin { id, name, images })
}

fn save_custom_skins(skins: &[CustomSkin]) -> Result<(), String> {
    let path = skins_file_path();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)
            .map_err(|e| format!("创建配置目录失败 ({}): {e}", dir.display()))?;
    }
    let content =
        serde_json::to_string_pretty(skins).map_err(|e| format!("序列化自定义形象失败: {e}"))?;
    fs::write(&path, content)
        .map_err(|e| format!("写入自定义形象失败 ({}): {e}", path.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn generate_skin_id(existing: &[CustomSkin]) -> String {
    let mut millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    loop {
        let candidate = format!("custom-{millis}");
        if !existing.iter().any(|s| s.id == candidate) {
            return candidate;
        }
        millis += 1;
    }
}

fn is_safe_skin_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn is_supported_image_data_url(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("data:image/") else {
        return false;
    };
    let Some((subtype, payload)) = rest.split_once(";base64,") else {
        return false;
    };
    if !ALLOWED_IMAGE_SUBTYPES
        .iter()
        .any(|allowed| subtype.eq_ignore_ascii_case(allowed))
    {
        return false;
    }
    !payload.is_empty()
        && payload.len() <= MAX_IMAGE_DATA_URL_LEN
        && payload
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=')
}

/// 校验并规范化一套自定义形象。
fn normalize_skin(mut skin: CustomSkin, existing: &[CustomSkin]) -> Result<CustomSkin, String> {
    skin.name = skin.name.trim().to_string();
    if skin.name.is_empty() {
        skin.name = "自定义形象".to_string();
    }
    if skin.name.chars().count() > 40 {
        return Err("形象名称不能超过 40 个字符".to_string());
    }

    skin.id = skin.id.trim().to_string();
    if skin.id == BUILTIN_SKIN_ID {
        return Err("形象 ID 不能使用内置形象的保留 ID".to_string());
    }
    if !is_safe_skin_id(&skin.id) {
        // 空 ID 或格式不合法时视为新建
        skin.id = generate_skin_id(existing);
    }

    let mut images = BTreeMap::new();
    for (state, data) in skin.images {
        let state = state.trim().to_string();
        if !SKIN_STATES.contains(&state.as_str()) {
            return Err(format!("未知的宠物状态: {state}"));
        }
        let data = data.trim();
        if data.is_empty() {
            continue;
        }
        let oversized = data.starts_with("data:image/")
            && data
                .split_once(";base64,")
                .is_some_and(|(_, payload)| payload.len() > MAX_IMAGE_DATA_URL_LEN);
        if oversized {
            return Err(format!(
                "状态「{state}」的图片数据过大（最大约 6 MB），请压缩后再上传"
            ));
        }
        if !is_supported_image_data_url(data) {
            return Err(format!(
                "状态「{state}」的图片格式不受支持（仅支持 PNG / JPEG / WebP / GIF）"
            ));
        }
        images.insert(state, data.to_string());
    }
    if images.is_empty() {
        return Err("请至少为一个状态上传图片".to_string());
    }
    skin.images = images;
    Ok(skin)
}

/// 新增或更新一套自定义形象，返回更新后的完整列表。
pub fn upsert_custom_skin(skin: CustomSkin) -> Result<Vec<CustomSkin>, String> {
    let mut skins = load_custom_skins();
    let normalized = normalize_skin(skin, &skins)?;
    if let Some(existing) = skins.iter_mut().find(|s| s.id == normalized.id) {
        *existing = normalized;
    } else {
        skins.push(normalized);
    }
    save_custom_skins(&skins)?;
    Ok(skins)
}

/// 删除指定自定义形象，返回更新后的完整列表。
pub fn delete_custom_skin(id: &str) -> Result<Vec<CustomSkin>, String> {
    let mut skins = load_custom_skins();
    let before = skins.len();
    skins.retain(|s| s.id != id);
    if skins.len() == before {
        return Ok(skins);
    }
    save_custom_skins(&skins)?;
    Ok(skins)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_skin() -> CustomSkin {
        let mut images = BTreeMap::new();
        images.insert("idle".to_string(), "data:image/png;base64,AAAA".to_string());
        CustomSkin {
            id: String::new(),
            name: "  我的形象  ".to_string(),
            images,
        }
    }

    #[test]
    fn normalize_trims_name_and_generates_id() {
        let skin = normalize_skin(sample_skin(), &[]).unwrap();
        assert_eq!(skin.name, "我的形象");
        assert!(skin.id.starts_with("custom-"));
    }

    #[test]
    fn interaction_states_are_valid() {
        assert!(SKIN_STATES.contains(&"drag"));
        assert!(SKIN_STATES.contains(&"wave"));
        let mut skin = sample_skin();
        skin.images
            .insert("drag".to_string(), "data:image/png;base64,AAAA".to_string());
        skin.images
            .insert("wave".to_string(), "data:image/png;base64,AAAA".to_string());
        assert!(normalize_skin(skin, &[]).is_ok());
    }

    #[test]
    fn busy_is_not_a_valid_state() {
        let mut skin = sample_skin();
        skin.images
            .insert("busy".to_string(), "data:image/png;base64,AAAA".to_string());
        assert!(normalize_skin(skin, &[]).is_err());
        assert!(!SKIN_STATES.contains(&"busy"));
    }

    #[test]
    fn normalize_rejects_unknown_state() {
        let mut skin = sample_skin();
        skin.images.insert(
            "dancing".to_string(),
            "data:image/png;base64,AAAA".to_string(),
        );
        assert!(normalize_skin(skin, &[]).is_err());
    }

    #[test]
    fn normalize_rejects_non_image_data() {
        let mut skin = sample_skin();
        skin.images.insert(
            "working".to_string(),
            "https://example.com/x.png".to_string(),
        );
        assert!(normalize_skin(skin, &[]).is_err());
    }

    #[test]
    fn normalize_rejects_builtin_id() {
        let mut skin = sample_skin();
        skin.id = BUILTIN_SKIN_ID.to_string();
        assert!(normalize_skin(skin, &[]).is_err());
    }

    #[test]
    fn normalize_rejects_svg_and_oversized_payload() {
        let mut skin = sample_skin();
        skin.images.insert(
            "working".to_string(),
            "data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=".to_string(),
        );
        assert!(normalize_skin(skin, &[]).is_err());

        let mut skin = sample_skin();
        skin.images.insert(
            "working".to_string(),
            format!(
                "data:image/png;base64,{}",
                "A".repeat(MAX_IMAGE_DATA_URL_LEN + 1)
            ),
        );
        let err = normalize_skin(skin, &[]).unwrap_err();
        assert!(err.contains("过大"), "unexpected error: {err}");
    }

    #[test]
    fn normalize_rejects_unknown_state_and_empty_images() {
        let mut skin = sample_skin();
        skin.images.clear();
        assert!(normalize_skin(skin, &[]).is_err());

        let mut skin = sample_skin();
        skin.name = "x".repeat(41);
        assert!(normalize_skin(skin, &[]).is_err());
    }

    #[test]
    fn sanitize_loaded_skins_filters_invalid_entries() {
        let make = |id: &str, state: &str, data: &str| {
            let mut images = BTreeMap::new();
            images.insert(state.to_string(), data.to_string());
            CustomSkin {
                id: id.to_string(),
                name: "  ".to_string(),
                images,
            }
        };
        let skins = vec![
            make("custom-1", "idle", "data:image/png;base64,AAAA"),
            make("custom-1", "idle", "data:image/png;base64,BBBB"),
            make("deepseek", "idle", "data:image/png;base64,AAAA"),
            make("bad id!", "idle", "data:image/png;base64,AAAA"),
            make("custom-2", "idle", "https://evil.example/x.png"),
            make("custom-3", "unknown", "data:image/png;base64,AAAA"),
            CustomSkin {
                id: "custom-4".to_string(),
                name: "名称".to_string(),
                images: BTreeMap::from([
                    (
                        "idle".to_string(),
                        "data:image/svg+xml;base64,AAAA".to_string(),
                    ),
                    (
                        "working".to_string(),
                        " data:image/webp;base64,BBBB ".to_string(),
                    ),
                ]),
            },
        ];
        let cleaned = sanitize_loaded_skins(skins);
        assert_eq!(cleaned.len(), 2);
        assert_eq!(cleaned[0].id, "custom-1");
        assert_eq!(cleaned[0].name, "自定义形象");
        assert_eq!(cleaned[1].id, "custom-4");
        assert_eq!(cleaned[1].images.len(), 1);
        assert_eq!(
            cleaned[1].images.get("working").map(String::as_str),
            Some("data:image/webp;base64,BBBB")
        );
    }
}
