//! 自定义宠物形象存储。
//!
//! 状态机固定为 [`SKIN_STATES`] 中的 7 个大状态；每套自定义形象为每个状态保存一张
//! 图片（以 data URL 形式存取），未提供的状态由前端回退到空闲形象。内置的
//! DeepSeek 形象打包在前端资源里，不写入本文件。
//!
//! 自定义形象保存在配置目录下的 `skins.json`，与主配置文件分离，避免保存普通设置时
//! 覆盖图片数据。

use crate::logging;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

/// 内置 DeepSeek 形象的固定 ID。
pub const BUILTIN_SKIN_ID: &str = "deepseek";

/// 固定状态机的状态 ID（顺序与前端状态列表一致）。
pub const SKIN_STATES: [&str; 7] = [
    "idle",
    "working",
    "busy",
    "tool",
    "waiting",
    "error",
    "disconnected",
];

/// 允许的图片 MIME 子类型（data URL 中 `data:image/<subtype>;base64,` 的部分）。
const ALLOWED_IMAGE_SUBTYPES: [&str; 5] = ["png", "jpeg", "jpg", "webp", "gif"];

/// 单张图片 data URL 的最大长度（约 6 MB 的 base64 数据）。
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
        Ok(skins) => skins,
        Err(e) => {
            logging::log(
                "WARN",
                format!("解析自定义形象失败 ({path:?}): {e}，忽略自定义形象"),
            );
            Vec::new()
        }
    }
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
    if !is_safe_skin_id(&skin.id) || skin.id == BUILTIN_SKIN_ID {
        // 空 ID、格式不合法或与内置形象重名时视为新建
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
}
