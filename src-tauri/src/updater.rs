//! GitHub Releases 更新检查与自动安装模块。
//!
//! 更新信息来自 `https://api.github.com/repos/ykjoe/opencode_pets/releases/latest`
//! （随 tag 推送由 GitHub Actions 构建并发布资产），本模块只做只读检查与下载：
//! - 应用启动后静默检查一次：只写日志并缓存结果，不打扰宠物界面；
//! - 设置页可手动检查，发现新版本后一键下载并安装；
//! - 下载过程通过 `update-progress` 事件实时推送进度，并用 Release 资产的
//!   SHA-256 `digest` 校验完整性，校验失败立即中止；
//! - Linux（含 WSL）用「同目录暂存文件 + 原子 rename」替换当前可执行文件 /
//!   AppImage 后重启；Windows 通过独立 PowerShell helper 等待进程退出后替换
//!   便携可执行文件，安装目录不可写时静默运行 MSI / NSIS 安装包；
//! - 开发构建（debug）、.deb/.rpm 系统安装或目录不可写时只提示前往发布页手动更新。
//!
//! 安全边界：仅接受本仓库 GitHub Releases 域名下的下载地址与 https 发布页地址，
//! 不接受任意 URL；下载内容必须带 GitHub 提供的 SHA-256 digest 且校验通过才会安装。

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, command};

use crate::logging;

/// GitHub Releases「最新正式版」API。
const LATEST_RELEASE_API: &str = "https://api.github.com/repos/ykjoe/opencode_pets/releases/latest";
/// 发布页地址前缀（用于校验 API 返回的 html_url，防止任意链接进入前端）。
const RELEASE_PAGE_PREFIX: &str = "https://github.com/ykjoe/opencode_pets/releases/";
/// 资产下载地址前缀（用于校验 browser_download_url，防止任意 URL 被下载执行）。
const RELEASE_DOWNLOAD_PREFIX: &str = "https://github.com/ykjoe/opencode_pets/releases/download/";
/// 发布页兜底地址（html_url 校验失败时使用）。
const RELEASES_FALLBACK_URL: &str = "https://github.com/ykjoe/opencode_pets/releases";
/// 版本检查超时。
const CHECK_TIMEOUT: Duration = Duration::from_secs(20);
/// 下载总超时（更新包约 20–40MB，留足慢速网络余量）。
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);
/// 进度事件节流间隔，避免事件刷屏。
const PROGRESS_INTERVAL: Duration = Duration::from_millis(120);
/// 下载缓冲区大小。
const DOWNLOAD_CHUNK: usize = 64 * 1024;
/// 更新说明文本上限，避免超长 release body 拖慢设置页。
const MAX_NOTES_LEN: usize = 8000;

/// 并发保护：同一时刻只允许一次检查 / 一次安装。
static CHECK_IN_PROGRESS: AtomicBool = AtomicBool::new(false);
static INSTALL_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

/// 最近一次检查结果缓存（含安装计划，不序列化给前端）。
static LAST_CHECK: LazyLock<Mutex<Option<CheckedUpdate>>> = LazyLock::new(|| Mutex::new(None));

/// GitHub Release 资产（只取本模块关心的字段）。
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct ReleaseAsset {
    /// 资产文件名，如 `opencode-pets-0.2.0-linux-x64-bin`。
    pub name: String,
    /// 下载地址（GitHub Releases 域名）。
    pub browser_download_url: String,
    /// 文件大小（字节），缺失时未知。
    #[serde(default)]
    pub size: Option<u64>,
    /// GitHub 提供的摘要，形如 `sha256:<64 位十六进制>`。
    #[serde(default)]
    pub digest: Option<String>,
}

/// GitHub Release（只取本模块关心的字段）。
#[derive(Debug, Clone, Deserialize)]
struct GithubRelease {
    /// 版本标签，如 `v0.2.0`。
    tag_name: String,
    /// 发布页地址。
    html_url: String,
    /// 更新说明（Markdown 原文）。
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

/// 提供给设置页的更新状态快照。
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct UpdateInfo {
    /// 当前应用版本。
    pub current_version: String,
    /// 最新正式版本号（未检查时为 None）。
    pub latest_version: Option<String>,
    /// 是否有可用更新。
    pub has_update: bool,
    /// 是否已经完成过一次检查。
    pub checked: bool,
    /// 检查时间（本地时间字符串）。
    pub checked_at: Option<String>,
    /// 发布页地址（始终指向本仓库 GitHub Releases）。
    pub release_url: Option<String>,
    /// 更新说明原文（超长截断）。
    pub release_notes: Option<String>,
    /// 为当前平台选中的资产文件名。
    pub asset_name: Option<String>,
    /// 资产大小（字节）。
    pub asset_size: Option<u64>,
    /// 当前环境能否自动下载安装。
    pub can_install: bool,
    /// 无法自动安装时的原因 / 建议。
    pub install_hint: Option<String>,
}

impl UpdateInfo {
    /// 未检查时的初始状态：只带当前版本号。
    fn unknown(current_version: &str) -> Self {
        Self {
            current_version: current_version.to_string(),
            latest_version: None,
            has_update: false,
            checked: false,
            checked_at: None,
            release_url: Some(RELEASES_FALLBACK_URL.to_string()),
            release_notes: None,
            asset_name: None,
            asset_size: None,
            can_install: false,
            install_hint: None,
        }
    }
}

/// 目标平台（按编译目标 + 运行环境决定）。
// 各平台按编译目标只会构造其中一种变体，其余变体仅供单元测试使用。
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Platform {
    LinuxX64,
    LinuxArm64,
    WindowsX64,
    WindowsArm64,
    /// 未发布对应资产的其它平台（如 macOS）。
    Unsupported,
}

/// 自动安装方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InstallKind {
    /// Linux / WSL：替换普通可执行文件。
    LinuxExecutable,
    /// Linux / WSL：替换 AppImage 文件。
    LinuxAppImage,
    /// Windows：等待进程退出后用下载的便携二进制替换当前 exe。
    WindowsPortable,
    /// Windows：静默运行 NSIS 安装包（需要提权时由 helper 触发 UAC）。
    WindowsNsis,
    /// Windows：静默运行 MSI 安装包（msiexec /qn）。
    WindowsMsi,
}

impl InstallKind {
    /// 日志 / 提示用的可读名称。
    fn label(self) -> &'static str {
        match self {
            Self::LinuxExecutable => "Linux 可执行文件",
            Self::LinuxAppImage => "Linux AppImage",
            Self::WindowsPortable => "Windows 便携可执行文件",
            Self::WindowsNsis => "Windows NSIS 安装包",
            Self::WindowsMsi => "Windows MSI 安装包",
        }
    }

    /// 该方式是否需要直接替换当前可执行文件（要求安装目录可写）。
    fn replaces_executable(self) -> bool {
        matches!(
            self,
            Self::LinuxExecutable | Self::LinuxAppImage | Self::WindowsPortable
        )
    }
}

/// 一次检查得到的安装计划（仅保存在后端缓存中）。
#[derive(Debug, Clone)]
struct InstallPlan {
    /// 选中的发布资产。
    asset: ReleaseAsset,
    /// 资产 SHA-256（十六进制小写）。
    digest_sha256: String,
    /// 安装方式。
    kind: InstallKind,
    /// 需要替换的目标路径（安装包方式下为重启用的当前 exe 路径）。
    target: PathBuf,
    /// 安装完成后用于重启的路径。
    launch: PathBuf,
}

/// 检查结果：前端可见的 `UpdateInfo` + 后端私有的安装计划。
#[derive(Debug, Clone)]
struct CheckedUpdate {
    info: UpdateInfo,
    plan: Option<InstallPlan>,
}

/// 当前运行环境（用于选择资产与判断能否自动安装）。
#[derive(Debug, Clone)]
struct LocalEnvironment {
    platform: Platform,
    /// 是否以 AppImage 方式运行。
    in_appimage: bool,
    /// 更新目标所在目录是否可写（决定能否直接替换可执行文件）。
    target_dir_writable: bool,
    /// 是否为开发构建（debug），不允许自更新覆盖。
    debug_build: bool,
    /// 当前可执行文件路径。
    current_exe: PathBuf,
    /// AppImage 文件路径（非 AppImage 运行为 None）。
    appimage: Option<PathBuf>,
}

fn lock_cache() -> std::sync::MutexGuard<'static, Option<CheckedUpdate>> {
    LAST_CHECK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// 依据编译目标确定平台。
fn current_platform() -> Platform {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        Platform::LinuxX64
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        Platform::LinuxArm64
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        Platform::WindowsX64
    }
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    {
        Platform::WindowsArm64
    }
    #[cfg(not(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "aarch64"),
    )))]
    {
        Platform::Unsupported
    }
}

/// 用「试创建探针文件」的方式检测目录可写性，比读权限位更可靠。
fn is_dir_writable(dir: &Path) -> bool {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let probe = dir.join(format!(
        ".opencode-pets-update-probe-{}-{nonce}",
        std::process::id()
    ));
    match File::create_new(&probe) {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// 探测当前运行环境。
fn detect_environment() -> LocalEnvironment {
    // AppImage 每次挂载到不同的临时目录，替换必须针对 $APPIMAGE 指向的稳定文件。
    let appimage = std::env::var_os("APPIMAGE")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .and_then(|path| fs::canonicalize(&path).ok())
        .filter(|path| path.is_file());
    let in_appimage = std::env::var_os("APPIMAGE").is_some_and(|value| !value.is_empty());
    let current_exe = std::env::current_exe()
        .and_then(|path| fs::canonicalize(&path))
        .unwrap_or_else(|_| PathBuf::from("opencode-pets-tauri"));
    let target_dir = appimage
        .as_ref()
        .and_then(|p| p.parent())
        .or_else(|| current_exe.parent())
        .map(Path::to_path_buf);
    let target_dir_writable = target_dir.as_deref().map(is_dir_writable).unwrap_or(false);
    LocalEnvironment {
        platform: current_platform(),
        in_appimage,
        target_dir_writable,
        debug_build: cfg!(debug_assertions),
        current_exe,
        appimage,
    }
}

/// 解析 Release tag 为 semver（兼容 `v` 前缀）。
fn parse_version_tag(tag: &str) -> Result<semver::Version, String> {
    let trimmed = tag.trim();
    let trimmed = trimmed.strip_prefix(['v', 'V']).unwrap_or(trimmed);
    semver::Version::parse(trimmed).map_err(|e| format!("无法解析版本号「{tag}」: {e}"))
}

/// 校验并规范化发布页地址；只接受本仓库 Releases 域名。
fn sanitize_release_url(url: &str) -> String {
    if url.len() <= 2048 && url.starts_with(RELEASE_PAGE_PREFIX) {
        url.to_string()
    } else {
        RELEASES_FALLBACK_URL.to_string()
    }
}

/// 校验资产下载地址：必须是本仓库 Releases 下载域名的合法 https URL。
fn validate_asset_url(url: &str) -> Result<(), String> {
    let chars_ok = url.len() <= 2048
        && url
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-._~:/?#[]@!$&'()*+,;=%".contains(c));
    if url.starts_with(RELEASE_DOWNLOAD_PREFIX) && chars_ok {
        Ok(())
    } else {
        Err("发布资产下载地址不合法，已拒绝下载".to_string())
    }
}

/// 解析 GitHub 的 `digest` 字段（`sha256:<64 位十六进制>`）。
fn parse_sha256_digest(digest: Option<&str>) -> Result<String, String> {
    let raw = digest.map(str::trim).unwrap_or("");
    let hex = raw
        .strip_prefix("sha256:")
        .ok_or_else(|| "发布资产缺少 SHA-256 校验信息，无法安全自动安装".to_string())?;
    if hex.len() != 64 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("发布资产的 SHA-256 校验信息格式不正确".to_string());
    }
    Ok(hex.to_ascii_lowercase())
}

/// 把摘要字节格式化为十六进制字符串。
fn digest_hex(digest: &[u8]) -> String {
    digest.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// 计算 SHA-256 的十六进制表示（生产路径直接流式 `digest_hex`，本函数供测试复用）。
#[cfg_attr(not(test), allow(dead_code))]
fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    digest_hex(&hasher.finalize())
}

/// 资产名是否匹配平台与架构（只认本工作流产出的命名约定）。
fn linux_name_matches(name: &str, arch_tokens: &[&str]) -> bool {
    let lower = name.to_ascii_lowercase();
    if !lower.starts_with("opencode-pets-") || !lower.contains("-linux-") {
        return false;
    }
    arch_tokens
        .iter()
        .any(|token| lower.contains(&format!("-linux-{token}-")))
}

fn windows_name_matches(name: &str, arch_tokens: &[&str]) -> bool {
    let lower = name.to_ascii_lowercase();
    if !lower.starts_with("opencode-pets-") || !lower.contains("-windows-") {
        return false;
    }
    arch_tokens
        .iter()
        .any(|token| lower.contains(&format!("-windows-{token}-")))
}

/// 按平台与运行方式挑选要下载的资产。
///
/// Linux：AppImage 运行时选 AppImage 资产，否则选 `-bin` 便携二进制；
/// Windows：目录可写时优先用便携二进制原地替换，不可写时优先 MSI、其次 NSIS。
fn select_asset(
    platform: Platform,
    in_appimage: bool,
    target_dir_writable: bool,
    assets: &[ReleaseAsset],
) -> Result<(ReleaseAsset, InstallKind), String> {
    let find = |predicate: &dyn Fn(&ReleaseAsset) -> bool| {
        assets.iter().find(|asset| predicate(asset)).cloned()
    };
    let linux = |tokens: &[&str], suffix: &str| {
        find(&|asset| {
            linux_name_matches(&asset.name, tokens)
                && asset.name.to_ascii_lowercase().ends_with(suffix)
        })
    };
    let windows_bin = |tokens: &[&str]| {
        find(&|asset| {
            windows_name_matches(&asset.name, tokens)
                && asset.name.to_ascii_lowercase().ends_with("-bin.exe")
        })
    };
    let windows_msi = |tokens: &[&str]| {
        find(&|asset| {
            windows_name_matches(&asset.name, tokens)
                && asset.name.to_ascii_lowercase().ends_with("-msi.msi")
        })
    };
    let windows_setup = |tokens: &[&str]| {
        find(&|asset| {
            windows_name_matches(&asset.name, tokens)
                && (asset.name.to_ascii_lowercase().ends_with("-nsis-setup.exe")
                    || asset.name.to_ascii_lowercase().ends_with("-setup.exe"))
        })
    };

    match platform {
        Platform::LinuxX64 => {
            let tokens = ["x64", "amd64", "x86_64"];
            if in_appimage {
                linux(&tokens, "-appimage.appimage")
                    .map(|asset| (asset, InstallKind::LinuxAppImage))
            } else {
                linux(&tokens, "-bin").map(|asset| (asset, InstallKind::LinuxExecutable))
            }
            .ok_or_else(|| "发布资产中未找到 Linux x64 更新包".to_string())
        }
        Platform::LinuxArm64 => {
            let tokens = ["arm64", "aarch64"];
            if in_appimage {
                linux(&tokens, "-appimage.appimage")
                    .map(|asset| (asset, InstallKind::LinuxAppImage))
            } else {
                linux(&tokens, "-bin").map(|asset| (asset, InstallKind::LinuxExecutable))
            }
            .ok_or_else(|| "发布资产中未找到 Linux arm64 更新包".to_string())
        }
        Platform::WindowsX64 | Platform::WindowsArm64 => {
            let tokens: &[&str] = if platform == Platform::WindowsX64 {
                &["x64", "amd64"]
            } else {
                &["arm64", "aarch64"]
            };
            let arch = if platform == Platform::WindowsX64 {
                "x64"
            } else {
                "arm64"
            };
            // 目录可写：便携二进制原地替换最干净（不重装、不留双份）；否则走安装包。
            if target_dir_writable && let Some(asset) = windows_bin(tokens) {
                return Ok((asset, InstallKind::WindowsPortable));
            }
            if !target_dir_writable && let Some(asset) = windows_msi(tokens) {
                return Ok((asset, InstallKind::WindowsMsi));
            }
            if let Some(asset) = windows_setup(tokens) {
                return Ok((asset, InstallKind::WindowsNsis));
            }
            if !target_dir_writable {
                return Err(format!(
                    "安装目录不可写且发布资产中未找到 Windows {arch} 安装包（MSI / NSIS）"
                ));
            }
            if let Some(asset) = windows_msi(tokens) {
                return Ok((asset, InstallKind::WindowsMsi));
            }
            Err(format!("发布资产中未找到 Windows {arch} 更新包"))
        }
        Platform::Unsupported => Err("当前平台暂不支持自动安装更新".to_string()),
    }
}

/// 把 GitHub Release 与本地环境组合成检查结果与安装计划。
fn evaluate_release(
    current_version: &str,
    release: GithubRelease,
    env: &LocalEnvironment,
) -> Result<CheckedUpdate, String> {
    if release.draft || release.prerelease {
        return Err("最新 Release 不是正式版本，已忽略".to_string());
    }
    let latest = parse_version_tag(&release.tag_name)?;
    let current = parse_version_tag(current_version)?;
    let has_update = latest > current;

    let mut info = UpdateInfo {
        current_version: current_version.trim().to_string(),
        latest_version: Some(latest.to_string()),
        has_update,
        checked: true,
        checked_at: Some(chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()),
        release_url: Some(sanitize_release_url(&release.html_url)),
        release_notes: release.body.as_deref().map(|body| {
            let trimmed = body.trim();
            if trimmed.chars().count() <= MAX_NOTES_LEN {
                trimmed.to_string()
            } else {
                trimmed.chars().take(MAX_NOTES_LEN).collect()
            }
        }),
        asset_name: None,
        asset_size: None,
        can_install: false,
        install_hint: None,
    };

    if !has_update {
        return Ok(CheckedUpdate { info, plan: None });
    }

    let (asset, kind) = match select_asset(
        env.platform,
        env.in_appimage,
        env.target_dir_writable,
        &release.assets,
    ) {
        Ok(selected) => selected,
        Err(e) => {
            info.install_hint = Some(e);
            return Ok(CheckedUpdate { info, plan: None });
        }
    };

    // 资产名 / 大小始终展示，便于用户了解更新包体积（即使当前环境不能自动安装）。
    info.asset_name = Some(asset.name.clone());
    info.asset_size = asset.size;

    // 开发构建（debug）不允许用正式版覆盖本地构建产物，只提示手动下载。
    if env.debug_build {
        info.install_hint =
            Some("当前为开发构建，不支持自动安装更新，请前往发布页面下载正式版".to_string());
        return Ok(CheckedUpdate { info, plan: None });
    }

    // 替换可执行文件类安装方式要求目标目录可写；安装包方式（MSI/NSIS）由 helper 提权处理。
    if kind.replaces_executable() && !env.target_dir_writable {
        info.install_hint = Some(
            "当前安装目录不可写，无法自动替换可执行文件；请前往发布页面手动下载更新".to_string(),
        );
        return Ok(CheckedUpdate { info, plan: None });
    }
    // AppImage 运行但 $APPIMAGE 指向的文件不可用时无法原地替换。
    if kind == InstallKind::LinuxAppImage && env.appimage.is_none() {
        info.install_hint =
            Some("无法定位当前 AppImage 文件，请前往发布页面手动下载更新".to_string());
        return Ok(CheckedUpdate { info, plan: None });
    }
    let digest = match parse_sha256_digest(asset.digest.as_deref()) {
        Ok(digest) => digest,
        Err(e) => {
            info.install_hint = Some(e);
            return Ok(CheckedUpdate { info, plan: None });
        }
    };
    if let Err(e) = validate_asset_url(&asset.browser_download_url) {
        info.install_hint = Some(e);
        return Ok(CheckedUpdate { info, plan: None });
    }

    let (target, launch) = match kind {
        InstallKind::LinuxExecutable => (env.current_exe.clone(), env.current_exe.clone()),
        InstallKind::LinuxAppImage => {
            let appimage = env
                .appimage
                .clone()
                .unwrap_or_else(|| env.current_exe.clone());
            (appimage.clone(), appimage)
        }
        InstallKind::WindowsPortable | InstallKind::WindowsNsis | InstallKind::WindowsMsi => {
            (env.current_exe.clone(), env.current_exe.clone())
        }
    };
    info.can_install = true;
    info.install_hint = None;

    Ok(CheckedUpdate {
        info,
        plan: Some(InstallPlan {
            asset,
            digest_sha256: digest,
            kind,
            target,
            launch,
        }),
    })
}

/// 请求 GitHub 最新正式 Release。
fn fetch_latest_release(current_version: &str) -> Result<GithubRelease, String> {
    let client = reqwest::blocking::Client::builder()
        .user_agent(format!("OpenCode-Pets/{current_version}"))
        .connect_timeout(Duration::from_secs(10))
        .timeout(CHECK_TIMEOUT)
        .build()
        .map_err(|e| format!("创建更新检查客户端失败: {e}"))?;
    let response = client
        .get(LATEST_RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .map_err(|e| format!("连接 GitHub 失败: {e}"))?;
    let status = response.status();
    if !status.is_success() {
        let body = response.text().unwrap_or_default();
        let detail = serde_json::from_str::<serde_json::Value>(&body)
            .ok()
            .and_then(|value| {
                value
                    .get("message")
                    .and_then(|message| message.as_str())
                    .map(str::to_string)
            });
        if status.as_u16() == 403 {
            return Err(format!(
                "GitHub API 请求被拒绝（HTTP 403，可能触发限流，请稍后再试）{detail_part}",
                detail_part = detail.map(|d| format!(": {d}")).unwrap_or_default()
            ));
        }
        return Err(format!(
            "GitHub API 返回 HTTP {status}{detail_part}",
            detail_part = detail.map(|d| format!(": {d}")).unwrap_or_default()
        ));
    }
    response
        .json::<GithubRelease>()
        .map_err(|e| format!("解析 GitHub Release 响应失败: {e}"))
}

/// 更新临时目录（下载与安装脚本的存放位置）。
fn update_temp_dir() -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join("opencode-pets-update");
    fs::create_dir_all(&dir)
        .map_err(|e| format!("创建更新临时目录失败 ({}): {e}", dir.display()))?;
    Ok(dir)
}

/// 校验资产文件名（只允许安全字符，防止路径穿越 / 任意写入）。
fn sanitize_asset_file_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    let valid = !trimmed.is_empty()
        && trimmed.len() <= 180
        && !trimmed.starts_with('.')
        && !trimmed.contains("..")
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if valid {
        Ok(trimmed.to_string())
    } else {
        Err(format!("发布资产文件名不合法: {name}"))
    }
}

/// 流式下载并校验 SHA-256；`on_progress(downloaded, total)` 用于推送进度。
fn download_and_verify<F>(
    url: &str,
    expected_sha256: &str,
    dest: &Path,
    total_hint: Option<u64>,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(u64, u64),
{
    let client = reqwest::blocking::Client::builder()
        .user_agent(format!("OpenCode-Pets/{}", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(DOWNLOAD_TIMEOUT)
        .build()
        .map_err(|e| format!("创建下载客户端失败: {e}"))?;
    let mut response = client
        .get(url)
        .send()
        .map_err(|e| format!("下载更新包失败: {e}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("下载更新包失败（HTTP {status}）"));
    }
    let total = response.content_length().or(total_hint).unwrap_or(0);
    let mut file = File::create(dest).map_err(|e| format!("创建更新包临时文件失败: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; DOWNLOAD_CHUNK];
    let mut downloaded: u64 = 0;
    let mut last_emit = Instant::now();

    loop {
        let read = response
            .read(&mut buffer)
            .map_err(|e| format!("下载更新包失败: {e}"))?;
        if read == 0 {
            break;
        }
        file.write_all(&buffer[..read])
            .map_err(|e| format!("写入更新包临时文件失败: {e}"))?;
        hasher.update(&buffer[..read]);
        downloaded += read as u64;
        if last_emit.elapsed() >= PROGRESS_INTERVAL {
            on_progress(downloaded, total);
            last_emit = Instant::now();
        }
    }
    file.flush()
        .map_err(|e| format!("写入更新包临时文件失败: {e}"))?;
    drop(file);
    on_progress(downloaded, total);

    if total != 0 && downloaded != total {
        return Err(format!(
            "更新包大小不一致（期望 {total} 字节，实际下载 {downloaded} 字节）"
        ));
    }
    let actual = digest_hex(&hasher.finalize());
    if !actual.eq_ignore_ascii_case(expected_sha256) {
        return Err("更新包 SHA-256 校验失败，已中止安装".to_string());
    }
    Ok(())
}

/// 推送更新进度事件到所有窗口（设置页据此渲染进度条）。
fn emit_progress(app: &AppHandle, stage: &str, downloaded: u64, total: u64) {
    let _ = app.emit(
        "update-progress",
        serde_json::json!({
            "stage": stage,
            "downloaded": downloaded,
            "total": total,
        }),
    );
}

/// Unix（含 WSL）：把下载好的新可执行文件放入目标目录后原子 rename 替换。
#[cfg(all(unix, not(target_os = "macos")))]
fn replace_unix_executable(downloaded: &Path, target: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let parent = target
        .parent()
        .ok_or_else(|| format!("无法确定更新目标目录: {}", target.display()))?;
    let file_name = target
        .file_name()
        .ok_or_else(|| format!("更新目标路径不合法: {}", target.display()))?;
    let staging = parent.join(format!(
        ".{}.new-{}",
        file_name.to_string_lossy(),
        std::process::id()
    ));
    let _ = fs::remove_file(&staging);
    fs::copy(downloaded, &staging)
        .map_err(|e| format!("写入新版本到安装目录失败 ({}): {e}", staging.display()))?;
    // 固定 0755：可执行文件的标准权限，避免带入源文件或旧文件的异常权限位。
    fs::set_permissions(&staging, fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("设置新版本可执行权限失败: {e}"))?;
    // rename 在同一目录内是原子操作；旧文件即使仍被运行中的进程打开也会安全保留其 inode。
    if let Err(e) = fs::rename(&staging, target) {
        let _ = fs::remove_file(&staging);
        return Err(format!("替换可执行文件失败 ({}): {e}", target.display()));
    }
    Ok(())
}

/// 启动更新后的新版本进程（stdout/stderr 全部丢弃，避免占用旧终端）。
#[cfg(all(unix, not(target_os = "macos")))]
fn spawn_relaunch(target: &Path) -> Result<(), String> {
    std::process::Command::new(target)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("重启应用失败 ({}): {e}", target.display()))
}

/// Unix 分支的安装执行：替换文件 → 拉起新进程 → 退出当前应用。
#[cfg(all(unix, not(target_os = "macos")))]
fn apply_unix_install(
    app: &AppHandle,
    plan: &InstallPlan,
    downloaded: &Path,
) -> Result<(), String> {
    replace_unix_executable(downloaded, &plan.target)?;
    // 先拉起新进程再退出：若拉起失败则保留旧进程并报错，避免应用凭空消失。
    spawn_relaunch(&plan.launch)?;
    logging::log(
        "INFO",
        format!(
            "更新已安装（{}），已启动新版本进程，当前应用即将退出",
            plan.kind.label()
        ),
    );
    app.exit(0);
    Ok(())
}

/// Windows 更新脚本：等待本进程退出后用下载的便携二进制替换目标 exe 并重启。
// 仅 Windows 安装路径使用；其它平台编译时只有单元测试引用（校验脚本保持纯 ASCII）。
#[allow(dead_code)]
const WINDOWS_REPLACE_SCRIPT: &str = include_str!("updater_replace.ps1");
/// Windows 更新脚本：等待本进程退出后静默运行 MSI / NSIS 安装包并重启。
#[allow(dead_code)]
const WINDOWS_INSTALLER_SCRIPT: &str = include_str!("updater_installer.ps1");

/// 启动隐藏的 Windows PowerShell helper（父进程退出后继续工作）。
#[cfg(windows)]
fn spawn_windows_helper(script: &str, args: &[&str]) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let dir = update_temp_dir()?;
    let script_path = dir.join(format!("apply-update-{}.ps1", std::process::id()));
    fs::write(&script_path, script)
        .map_err(|e| format!("写入更新脚本失败 ({}): {e}", script_path.display()))?;
    let powershell = std::env::var_os("SystemRoot")
        .map(|root| PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from("powershell.exe"));
    let mut command = Command::new(powershell);
    command
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-File",
        ])
        .arg(&script_path);
    for arg in args {
        command.arg(arg);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);
    command
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("启动 Windows 更新助手失败: {e}"))
}

/// Windows 分支的安装执行：启动 helper（等进程退出后替换 / 静默安装）→ 退出当前应用。
#[cfg(windows)]
fn apply_windows_update(
    app: &AppHandle,
    plan: &InstallPlan,
    downloaded: &Path,
) -> Result<(), String> {
    let restart_exe = plan.launch.to_string_lossy().into_owned();
    let pid = std::process::id().to_string();
    let log_path = update_temp_dir()?
        .join("apply-update.log")
        .to_string_lossy()
        .into_owned();

    match plan.kind {
        InstallKind::WindowsPortable => {
            let source = downloaded.to_string_lossy().into_owned();
            let target = plan.target.to_string_lossy().into_owned();
            spawn_windows_helper(
                WINDOWS_REPLACE_SCRIPT,
                &[
                    "-ProcessId",
                    &pid,
                    "-Source",
                    &source,
                    "-Target",
                    &target,
                    "-LogPath",
                    &log_path,
                ],
            )?;
        }
        InstallKind::WindowsNsis | InstallKind::WindowsMsi => {
            let installer = downloaded.to_string_lossy().into_owned();
            let installer_type = if plan.kind == InstallKind::WindowsMsi {
                "msi"
            } else {
                "nsis"
            };
            spawn_windows_helper(
                WINDOWS_INSTALLER_SCRIPT,
                &[
                    "-ProcessId",
                    &pid,
                    "-Installer",
                    &installer,
                    "-RestartExe",
                    &restart_exe,
                    "-LogPath",
                    &log_path,
                    "-InstallerType",
                    installer_type,
                ],
            )?;
        }
        other => return Err(format!("当前平台不支持该更新方式: {}", other.label())),
    }
    logging::log(
        "INFO",
        "已启动 Windows 更新助手，当前应用即将退出以完成安装",
    );
    app.exit(0);
    Ok(())
}

/// 执行安装：按平台分发到具体实现；非对应平台返回错误。
fn apply_install(app: &AppHandle, plan: &InstallPlan, downloaded: &Path) -> Result<(), String> {
    match plan.kind {
        InstallKind::LinuxExecutable | InstallKind::LinuxAppImage => {
            #[cfg(all(unix, not(target_os = "macos")))]
            {
                apply_unix_install(app, plan, downloaded)
            }
            #[cfg(not(all(unix, not(target_os = "macos"))))]
            {
                let _ = (app, plan, downloaded);
                Err("当前平台不支持 Linux 更新方式".to_string())
            }
        }
        InstallKind::WindowsPortable | InstallKind::WindowsNsis | InstallKind::WindowsMsi => {
            #[cfg(windows)]
            {
                apply_windows_update(app, plan, downloaded)
            }
            #[cfg(not(windows))]
            {
                let _ = (app, plan, downloaded);
                Err("当前平台不支持 Windows 更新方式".to_string())
            }
        }
    }
}

/// 检查更新的完整流程（阻塞）：请求 GitHub → 评估 → 缓存 → 广播事件。
fn perform_check(app: &AppHandle, current_version: &str) -> Result<UpdateInfo, String> {
    let release = fetch_latest_release(current_version)?;
    let env = detect_environment();
    let checked = evaluate_release(current_version, release, &env)?;
    let info = checked.info.clone();
    if info.has_update {
        logging::log(
            "INFO",
            format!(
                "检查更新: 发现新版本 v{}（当前 v{}），资产 {}",
                info.latest_version.as_deref().unwrap_or("?"),
                info.current_version,
                info.asset_name.as_deref().unwrap_or("无匹配资产")
            ),
        );
    } else {
        logging::log(
            "INFO",
            format!("检查更新: 已是最新版本 v{}", info.current_version),
        );
    }
    if let Some(checked) = lock_cache().as_ref() {
        logging::log(
            "DEBUG",
            format!(
                "检查更新缓存已存在（v{}）",
                checked.info.latest_version.as_deref().unwrap_or("?")
            ),
        );
    }
    *lock_cache() = Some(checked);
    let _ = app.emit("update-info", &info);
    Ok(info)
}

/// 带并发保护的检查入口。
fn check_update_blocking(app: &AppHandle, current_version: &str) -> Result<UpdateInfo, String> {
    if CHECK_IN_PROGRESS.swap(true, Ordering::SeqCst) {
        return Err("正在检查更新，请稍候…".to_string());
    }
    let result = perform_check(app, current_version);
    CHECK_IN_PROGRESS.store(false, Ordering::SeqCst);
    result
}

/// 带并发保护的安装入口；成功后应用会自行退出重启，不重置标记。
fn install_update_blocking(app: &AppHandle) -> Result<(), String> {
    if INSTALL_IN_PROGRESS.swap(true, Ordering::SeqCst) {
        return Err("正在安装更新，请稍候…".to_string());
    }
    let result = perform_install(app);
    if result.is_err() {
        INSTALL_IN_PROGRESS.store(false, Ordering::SeqCst);
    }
    result
}

/// 安装的完整流程（阻塞）：取计划 → 下载 → 校验 → 安装 → 重启。
fn perform_install(app: &AppHandle) -> Result<(), String> {
    let plan = {
        let guard = lock_cache();
        let Some(checked) = guard.as_ref() else {
            return Err("尚未检查更新，请先点击「检查更新」".to_string());
        };
        if !checked.info.has_update {
            return Err("当前已是最新版本，无需安装更新".to_string());
        }
        if !checked.info.can_install {
            return Err(checked
                .info
                .install_hint
                .clone()
                .unwrap_or_else(|| "当前环境不支持自动安装更新".to_string()));
        }
        checked
            .plan
            .clone()
            .ok_or_else(|| "当前环境不支持自动安装更新".to_string())?
    };

    logging::log(
        "INFO",
        format!("开始下载更新: {} ({})", plan.asset.name, plan.kind.label()),
    );
    let temp_dir = update_temp_dir()?;
    let file_name = sanitize_asset_file_name(&plan.asset.name)?;
    let final_path = temp_dir.join(&file_name);
    let part_path = temp_dir.join(format!("{file_name}.part"));
    let _ = fs::remove_file(&part_path);
    let _ = fs::remove_file(&final_path);

    let total = plan.asset.size.unwrap_or(0);
    emit_progress(app, "downloading", 0, total);
    let download_result = download_and_verify(
        &plan.asset.browser_download_url,
        &plan.digest_sha256,
        &part_path,
        plan.asset.size,
        |downloaded, total| emit_progress(app, "downloading", downloaded, total),
    );
    if let Err(e) = download_result {
        let _ = fs::remove_file(&part_path);
        logging::log("ERROR", format!("更新下载/校验失败: {e}"));
        return Err(e);
    }
    if let Err(e) = fs::rename(&part_path, &final_path) {
        let _ = fs::remove_file(&part_path);
        return Err(format!("整理更新包文件失败: {e}"));
    }

    emit_progress(app, "verifying", total, total);
    logging::log("INFO", "更新包下载完成，SHA-256 校验通过，开始安装");
    emit_progress(app, "installing", total, total);
    let result = apply_install(app, &plan, &final_path);
    if let Err(e) = &result {
        let _ = fs::remove_file(&final_path);
        logging::log("ERROR", format!("安装更新失败: {e}"));
    }
    result
}

/// 启动时静默检查一次：只写日志并缓存，供设置页打开时展示，不打扰宠物界面。
pub fn start_startup_check(app: AppHandle) {
    std::thread::spawn(move || {
        // 稍等片刻，让宠物窗口与监控连接先完成初始化。
        std::thread::sleep(Duration::from_secs(1));
        let current_version = app.package_info().version.to_string();
        if let Err(e) = check_update_blocking(&app, &current_version) {
            logging::log("WARN", format!("启动时检查更新失败: {e}"));
        }
    });
}

/// 读取缓存的更新状态；从未检查过时返回仅含当前版本的初始快照。
pub fn cached_update_info(current_version: &str) -> UpdateInfo {
    match lock_cache().as_ref() {
        Some(checked) if checked.info.current_version == current_version.trim() => {
            checked.info.clone()
        }
        _ => UpdateInfo::unknown(current_version),
    }
}

/// 获取当前更新状态（含当前版本号）。
#[command]
pub fn pet_get_update_info(app: AppHandle) -> UpdateInfo {
    cached_update_info(&app.package_info().version.to_string())
}

/// 手动检查更新（设置页「检查更新」按钮）。
#[command]
pub async fn pet_check_update(app: AppHandle) -> Result<UpdateInfo, String> {
    let current_version = app.package_info().version.to_string();
    tauri::async_runtime::spawn_blocking(move || check_update_blocking(&app, &current_version))
        .await
        .map_err(|e| format!("检查更新任务失败: {e}"))?
}

/// 下载并安装已发现的更新；成功后应用自动重启。
#[command]
pub async fn pet_install_update(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || install_update_blocking(&app))
        .await
        .map_err(|e| format!("安装更新任务失败: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str, digest_hex: &str) -> ReleaseAsset {
        ReleaseAsset {
            name: name.to_string(),
            browser_download_url: format!(
                "https://github.com/ykjoe/opencode_pets/releases/download/v0.2.0/{name}"
            ),
            size: Some(1024),
            digest: Some(format!("sha256:{digest_hex}")),
        }
    }

    const DIGEST: &str = "aa55aa55aa55aa55aa55aa55aa55aa55aa55aa55aa55aa55aa55aa55aa55aa55";

    fn sample_assets() -> Vec<ReleaseAsset> {
        vec![
            asset("opencode-pets-0.2.0-linux-x64-bin", DIGEST),
            asset("opencode-pets-0.2.0-linux-amd64-appimage.AppImage", DIGEST),
            asset("opencode-pets-0.2.0-linux-arm64-bin", DIGEST),
            asset(
                "opencode-pets-0.2.0-linux-aarch64-appimage.AppImage",
                DIGEST,
            ),
            asset("opencode-pets-0.2.0-windows-x64-bin.exe", DIGEST),
            asset("opencode-pets-0.2.0-windows-x64-nsis-setup.exe", DIGEST),
            asset("opencode-pets-0.2.0-windows-x64-msi.msi", DIGEST),
            asset("opencode-pets-0.2.0-windows-arm64-bin.exe", DIGEST),
            asset("opencode-pets-0.2.0-windows-arm64-nsis-setup.exe", DIGEST),
            asset("opencode-pets-0.2.0-windows-arm64-msi.msi", DIGEST),
        ]
    }

    fn release(tag: &str, assets: Vec<ReleaseAsset>) -> GithubRelease {
        GithubRelease {
            tag_name: tag.to_string(),
            html_url: format!("https://github.com/ykjoe/opencode_pets/releases/tag/{tag}"),
            body: Some("- 修复若干问题".to_string()),
            draft: false,
            prerelease: false,
            assets,
        }
    }

    fn env(platform: Platform, in_appimage: bool, writable: bool, debug: bool) -> LocalEnvironment {
        LocalEnvironment {
            platform,
            in_appimage,
            target_dir_writable: writable,
            debug_build: debug,
            current_exe: PathBuf::from("/opt/opencode-pets/opencode-pets-tauri"),
            appimage: in_appimage
                .then(|| PathBuf::from("/opt/opencode-pets/OpenCode-Pets.AppImage")),
        }
    }

    #[test]
    fn parse_version_tag_strips_v_prefix_and_rejects_garbage() {
        assert_eq!(parse_version_tag("v0.2.0").unwrap().to_string(), "0.2.0");
        assert_eq!(parse_version_tag("0.2.1").unwrap().to_string(), "0.2.1");
        assert!(parse_version_tag("release-2024").is_err());
        assert!(parse_version_tag("").is_err());
    }

    #[test]
    fn parses_github_release_payload() {
        let payload = r#"{
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/ykjoe/opencode_pets/releases/tag/v0.2.0",
            "body": "- fix drag",
            "assets": [
                {
                    "name": "opencode-pets-0.2.0-linux-x64-bin",
                    "browser_download_url": "https://github.com/ykjoe/opencode_pets/releases/download/v0.2.0/opencode-pets-0.2.0-linux-x64-bin",
                    "size": 123,
                    "digest": "sha256:aa55aa55aa55aa55aa55aa55aa55aa55aa55aa55aa55aa55aa55aa55aa55aa55"
                },
                {
                    "name": "opencode-pets-0.2.0-linux-x64-extra",
                    "browser_download_url": "https://github.com/ykjoe/opencode_pets/releases/download/v0.2.0/opencode-pets-0.2.0-linux-x64-extra"
                }
            ]
        }"#;
        let release: GithubRelease = serde_json::from_str(payload).unwrap();
        assert_eq!(release.tag_name, "v0.2.0");
        assert_eq!(release.assets.len(), 2);
        assert_eq!(release.assets[0].size, Some(123));
        assert!(
            release.assets[0]
                .digest
                .as_deref()
                .unwrap()
                .starts_with("sha256:")
        );
        assert_eq!(release.assets[1].size, None);
        assert_eq!(release.assets[1].digest, None);
    }

    #[test]
    fn evaluates_no_update_when_versions_equal() {
        let result = evaluate_release(
            "0.1.0",
            release("v0.1.0", sample_assets()),
            &env(Platform::LinuxX64, false, true, false),
        )
        .unwrap();
        assert!(!result.info.has_update);
        assert!(!result.info.can_install);
        assert!(result.plan.is_none());
        assert_eq!(result.info.latest_version.as_deref(), Some("0.1.0"));
        assert!(result.info.checked);
    }

    #[test]
    fn evaluates_linux_binary_update_plan() {
        let result = evaluate_release(
            "0.1.0",
            release("v0.2.0", sample_assets()),
            &env(Platform::LinuxX64, false, true, false),
        )
        .unwrap();
        assert!(result.info.has_update);
        assert!(result.info.can_install);
        assert_eq!(
            result.info.asset_name.as_deref(),
            Some("opencode-pets-0.2.0-linux-x64-bin")
        );
        let plan = result.plan.unwrap();
        assert_eq!(plan.kind, InstallKind::LinuxExecutable);
        assert_eq!(plan.digest_sha256, DIGEST);
        assert_eq!(
            plan.target,
            PathBuf::from("/opt/opencode-pets/opencode-pets-tauri")
        );
    }

    #[test]
    fn evaluates_appimage_update_plan() {
        let result = evaluate_release(
            "0.1.0",
            release("v0.2.0", sample_assets()),
            &env(Platform::LinuxX64, true, true, false),
        )
        .unwrap();
        assert!(result.info.can_install);
        let plan = result.plan.unwrap();
        assert_eq!(plan.kind, InstallKind::LinuxAppImage);
        assert_eq!(
            plan.asset.name,
            "opencode-pets-0.2.0-linux-amd64-appimage.AppImage"
        );
    }

    #[test]
    fn evaluates_windows_plans_by_writability() {
        let writable = evaluate_release(
            "0.1.0",
            release("v0.2.0", sample_assets()),
            &env(Platform::WindowsX64, false, true, false),
        )
        .unwrap();
        assert_eq!(writable.plan.unwrap().kind, InstallKind::WindowsPortable);

        // 目录不可写：优先 MSI，其次 NSIS。
        let locked = evaluate_release(
            "0.1.0",
            release("v0.2.0", sample_assets()),
            &env(Platform::WindowsX64, false, false, false),
        )
        .unwrap();
        assert_eq!(locked.plan.unwrap().kind, InstallKind::WindowsMsi);

        let assets = sample_assets()
            .into_iter()
            .filter(|a| !a.name.ends_with(".msi"))
            .collect();
        let nsis_only = evaluate_release(
            "0.1.0",
            release("v0.2.0", assets),
            &env(Platform::WindowsX64, false, false, false),
        )
        .unwrap();
        assert_eq!(nsis_only.plan.unwrap().kind, InstallKind::WindowsNsis);

        let arm = evaluate_release(
            "0.1.0",
            release("v0.2.0", sample_assets()),
            &env(Platform::WindowsArm64, false, false, false),
        )
        .unwrap();
        assert_eq!(arm.plan.unwrap().kind, InstallKind::WindowsMsi);
    }

    #[test]
    fn evaluates_arm64_linux_update() {
        let result = evaluate_release(
            "0.1.0",
            release("v0.2.0", sample_assets()),
            &env(Platform::LinuxArm64, false, true, false),
        )
        .unwrap();
        let plan = result.plan.unwrap();
        assert_eq!(plan.kind, InstallKind::LinuxExecutable);
        assert_eq!(plan.asset.name, "opencode-pets-0.2.0-linux-arm64-bin");
    }

    #[test]
    fn debug_build_cannot_install_but_still_reports_update() {
        let result = evaluate_release(
            "0.1.0",
            release("v0.2.0", sample_assets()),
            &env(Platform::LinuxX64, false, true, true),
        )
        .unwrap();
        assert!(result.info.has_update);
        assert!(!result.info.can_install);
        assert!(
            result
                .info
                .install_hint
                .as_deref()
                .unwrap()
                .contains("开发构建")
        );
        assert!(result.plan.is_none());
    }

    #[test]
    fn unwritable_target_reports_manual_hint() {
        let result = evaluate_release(
            "0.1.0",
            release("v0.2.0", sample_assets()),
            &env(Platform::LinuxX64, false, false, false),
        )
        .unwrap();
        assert!(result.info.has_update);
        assert!(!result.info.can_install);
        assert!(
            result
                .info
                .install_hint
                .as_deref()
                .unwrap()
                .contains("不可写")
        );
        assert!(result.plan.is_none());
    }

    #[test]
    fn missing_asset_reports_hint_and_release_url() {
        let result = evaluate_release(
            "0.1.0",
            release("v0.2.0", Vec::new()),
            &env(Platform::LinuxX64, false, true, false),
        )
        .unwrap();
        assert!(result.info.has_update);
        assert!(!result.info.can_install);
        assert!(
            result
                .info
                .release_url
                .as_deref()
                .unwrap()
                .starts_with("https://github.com/ykjoe/opencode_pets/releases/")
        );
        assert!(result.plan.is_none());
    }

    #[test]
    fn unsupported_platform_reports_hint() {
        let result = evaluate_release(
            "0.1.0",
            release("v0.2.0", sample_assets()),
            &env(Platform::Unsupported, false, true, false),
        )
        .unwrap();
        assert!(result.info.has_update);
        assert!(!result.info.can_install);
        assert!(
            result
                .info
                .install_hint
                .as_deref()
                .unwrap()
                .contains("不支持")
        );
    }

    #[test]
    fn missing_digest_blocks_auto_install() {
        let mut assets = sample_assets();
        assets[0].digest = None;
        let result = evaluate_release(
            "0.1.0",
            release("v0.2.0", assets),
            &env(Platform::LinuxX64, false, true, false),
        )
        .unwrap();
        assert!(result.info.has_update);
        assert!(!result.info.can_install);
        assert!(
            result
                .info
                .install_hint
                .as_deref()
                .unwrap()
                .contains("SHA-256")
        );
        assert!(result.plan.is_none());
    }

    #[test]
    fn invalid_asset_url_blocks_auto_install() {
        let mut assets = sample_assets();
        assets[0].browser_download_url = "https://evil.example.com/payload".to_string();
        let result = evaluate_release(
            "0.1.0",
            release("v0.2.0", assets),
            &env(Platform::LinuxX64, false, true, false),
        )
        .unwrap();
        assert!(result.info.has_update);
        assert!(!result.info.can_install);
        assert!(result.plan.is_none());
    }

    #[test]
    fn draft_and_prerelease_are_rejected() {
        let mut rel = release("v0.2.0", sample_assets());
        rel.prerelease = true;
        assert!(
            evaluate_release("0.1.0", rel, &env(Platform::LinuxX64, false, true, false)).is_err()
        );
    }

    #[test]
    fn select_asset_prefers_portable_when_writable_and_msi_when_locked() {
        let assets = sample_assets();
        let (a, kind) = select_asset(Platform::WindowsX64, false, true, &assets).unwrap();
        assert_eq!(kind, InstallKind::WindowsPortable);
        assert!(a.name.ends_with("-bin.exe"));
        let (_, kind) = select_asset(Platform::WindowsX64, false, false, &assets).unwrap();
        assert_eq!(kind, InstallKind::WindowsMsi);
    }

    #[test]
    fn select_asset_rejects_unknown_names() {
        let assets = vec![asset("some-random-file.zip", DIGEST)];
        assert!(select_asset(Platform::LinuxX64, false, true, &assets).is_err());
        assert!(select_asset(Platform::Unsupported, false, true, &assets).is_err());
    }

    #[test]
    fn sha256_hex_matches_known_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn digest_parsing_accepts_only_sha256_hex() {
        assert_eq!(
            parse_sha256_digest(Some(&format!("sha256:{DIGEST}"))).unwrap(),
            DIGEST
        );
        assert!(parse_sha256_digest(Some("md5:abcd")).is_err());
        assert!(parse_sha256_digest(Some("sha256:short")).is_err());
        assert!(parse_sha256_digest(None).is_err());
    }

    #[test]
    fn asset_url_validation_only_allows_repo_releases() {
        assert!(
            validate_asset_url(
                "https://github.com/ykjoe/opencode_pets/releases/download/v0.2.0/a-bin"
            )
            .is_ok()
        );
        assert!(validate_asset_url("https://evil.example.com/a").is_err());
        assert!(validate_asset_url("http://github.com/ykjoe/opencode_pets/a").is_err());
    }

    #[test]
    fn sanitize_asset_file_name_rejects_traversal() {
        assert!(sanitize_asset_file_name("opencode-pets-0.2.0-linux-x64-bin").is_ok());
        assert!(sanitize_asset_file_name("opencode-pets-0.2.0-windows-x64-bin.exe").is_ok());
        assert!(sanitize_asset_file_name("../escape").is_err());
        assert!(sanitize_asset_file_name("a/b").is_err());
        assert!(sanitize_asset_file_name(".hidden").is_err());
        assert!(sanitize_asset_file_name("").is_err());
    }

    #[test]
    fn windows_scripts_are_ascii_only() {
        assert!(WINDOWS_REPLACE_SCRIPT.is_ascii());
        assert!(WINDOWS_INSTALLER_SCRIPT.is_ascii());
    }

    #[test]
    fn release_url_falls_back_when_off_repo() {
        assert_eq!(
            sanitize_release_url("https://evil.example.com/releases/tag/v1"),
            RELEASES_FALLBACK_URL
        );
        assert_eq!(
            sanitize_release_url("https://github.com/ykjoe/opencode_pets/releases/tag/v0.2.0"),
            "https://github.com/ykjoe/opencode_pets/releases/tag/v0.2.0"
        );
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn replace_unix_executable_swaps_content_atomically() {
        use std::os::unix::fs::PermissionsExt;

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("opencode-pets-update-test-{nonce}"));
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("opencode-pets-tauri");
        fs::write(&target, b"old-binary").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).unwrap();
        let downloaded = dir.join("downloaded-bin");
        fs::write(&downloaded, b"new-binary-bytes").unwrap();

        replace_unix_executable(&downloaded, &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new-binary-bytes");
        let mode = fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
        // 暂存文件已被 rename 消费掉。
        assert!(
            fs::read_dir(&dir)
                .unwrap()
                .filter_map(Result::ok)
                .all(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_and_verify_roundtrip_with_local_http_server() {
        use std::net::TcpListener;

        let payload: Vec<u8> = (0..=255u8).cycle().take(300 * 1024).collect();
        let expected = sha256_hex(&payload);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server_payload = payload.clone();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = vec![0u8; 2048];
            let _ = stream.read(&mut request);
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                server_payload.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&server_payload);
        });

        let dir =
            std::env::temp_dir().join(format!("opencode-pets-update-dl-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("asset.bin");

        let mut progress_calls = 0usize;
        download_and_verify(
            &format!("http://{addr}/asset.bin"),
            &expected,
            &dest,
            Some(payload.len() as u64),
            |_, _| progress_calls += 1,
        )
        .unwrap();
        assert_eq!(fs::read(&dest).unwrap(), payload);
        assert!(progress_calls >= 1);
        server.join().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_and_verify_rejects_bad_digest() {
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = vec![0u8; 2048];
            let _ = stream.read(&mut request);
            let body = b"tampered";
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(body);
        });

        let dir = std::env::temp_dir().join(format!(
            "opencode-pets-update-dl-bad-{}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("asset.bin");
        // 与真实摘要不同的 64 位十六进制值。
        let wrong_digest = "0".repeat(64);
        let result = download_and_verify(
            &format!("http://{addr}/asset.bin"),
            &wrong_digest,
            &dest,
            None,
            |_, _| {},
        );
        assert!(result.unwrap_err().contains("SHA-256"));
        server.join().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }
}
