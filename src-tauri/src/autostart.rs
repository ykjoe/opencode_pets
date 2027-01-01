//! 开机自启动模块。
//!
//! 保存设置时立即同步系统开机自启动项，应用启动时也会在后台校正一次，确保配置与实际
//! 注册状态一致。各平台实现方式：
//! - 原生 Linux：写入 XDG autostart 文件 `$XDG_CONFIG_HOME/autostart/opencode-pets.desktop`
//!   （AppImage 运行时优先注册 `APPIMAGE` 指向的稳定路径）；
//! - WSL/WSLg：Linux 桌面会话在 Windows 登录时不会自动启动，因此通过内嵌的 Windows
//!   PowerShell 脚本注册当前用户的 Windows 登录计划任务，登录后延迟 5 秒执行
//!   `wsl.exe -d <发行版> --exec <可执行文件>`，从而启动当前 WSL 发行版里的应用；
//! - 原生 Windows：写入当前用户的注册表启动项
//!   `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`；
//! - macOS：写入当前用户的 LaunchAgent plist。

#[cfg(all(unix, not(target_os = "macos")))]
use std::path::PathBuf;

/// 同步系统开机自启动项，使其与 `enabled` 一致。
///
/// 该函数幂等：启用时会确保注册项指向当前可执行文件（应用移动路径后可自动修复），
/// 未注册时禁用也会视为成功。失败时返回可展示给用户的错误信息并写入日志。
pub fn sync(enabled: bool) -> Result<(), String> {
    let result = platform_sync(enabled);
    if let Err(e) = &result {
        crate::logging::log(
            "ERROR",
            format!("同步开机自启动失败 (enabled={enabled}): {e}"),
        );
    }
    result
}

/// 获取用于注册开机自启动的可执行文件路径。
fn executable_path() -> Result<String, String> {
    // AppImage 每次挂载到不同的临时目录，直接注册 current_exe 在下次启动时会失效。
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(appimage) = std::env::var_os("APPIMAGE").filter(|value| !value.is_empty()) {
        let path = PathBuf::from(appimage);
        if path.is_file() {
            return Ok(path.to_string_lossy().into_owned());
        }
    }
    let path = std::env::current_exe().map_err(|e| format!("无法获取当前可执行文件路径: {e}"))?;
    Ok(path.to_string_lossy().into_owned())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_sync(enabled: bool) -> Result<(), String> {
    if is_wsl() {
        wsl::sync(enabled)
    } else {
        xdg::sync(enabled)
    }
}

#[cfg(windows)]
fn platform_sync(enabled: bool) -> Result<(), String> {
    windows_startup::sync(enabled)
}

#[cfg(target_os = "macos")]
fn platform_sync(enabled: bool) -> Result<(), String> {
    macos_launch_agent::sync(enabled)
}

#[cfg(not(any(unix, windows)))]
fn platform_sync(_enabled: bool) -> Result<(), String> {
    Err("当前平台不支持开机自启动".to_string())
}

/// 根据发行版环境变量和内核版本判断是否运行在 WSL 中。
#[cfg(all(unix, not(target_os = "macos")))]
fn is_wsl_from(distro: Option<&str>, osrelease: &str) -> bool {
    distro.is_some_and(|name| !name.trim().is_empty())
        || osrelease.to_ascii_lowercase().contains("microsoft")
}

#[cfg(all(unix, not(target_os = "macos")))]
fn is_wsl() -> bool {
    let distro = std::env::var("WSL_DISTRO_NAME").ok();
    let osrelease = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    is_wsl_from(distro.as_deref(), &osrelease)
}

/// 原生 Linux 的 XDG autostart 实现。
#[cfg(all(unix, not(target_os = "macos")))]
mod xdg {
    use super::executable_path;
    use std::fs;
    use std::path::PathBuf;

    const FILE_NAME: &str = "opencode-pets.desktop";

    fn autostart_dir() -> Result<PathBuf, String> {
        if let Some(base) = std::env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
            return Ok(PathBuf::from(base).join("autostart"));
        }
        let home = std::env::home_dir().ok_or_else(|| "无法确定用户主目录".to_string())?;
        Ok(home.join(".config").join("autostart"))
    }

    /// 按 Desktop Entry 规范给 Exec 中的可执行文件路径加引号并转义。
    pub(super) fn quote_exec(executable: &str) -> String {
        let mut quoted = String::with_capacity(executable.len() + 2);
        quoted.push('"');
        for ch in executable.chars() {
            match ch {
                '\\' => quoted.push_str("\\\\"),
                '"' => quoted.push_str("\\\""),
                '`' => quoted.push_str("\\`"),
                '$' => quoted.push_str("\\$"),
                '%' => quoted.push_str("%%"),
                _ => quoted.push(ch),
            }
        }
        quoted.push('"');
        quoted
    }

    pub(super) fn desktop_entry(executable: &str) -> String {
        format!(
            "[Desktop Entry]\nType=Application\nName=OpenCode Pets\nComment=OpenCode monitoring pet\nExec={}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
            quote_exec(executable)
        )
    }

    pub(super) fn sync(enabled: bool) -> Result<(), String> {
        let path = autostart_dir()?.join(FILE_NAME);
        if enabled {
            let executable = executable_path()?;
            let content = desktop_entry(&executable);
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)
                    .map_err(|e| format!("创建自启动目录失败 ({}): {e}", dir.display()))?;
            }
            // 内容未变化时避免重复写盘，减少对桌面环境的无意义触发。
            if fs::read_to_string(&path).ok().as_deref() != Some(content.as_str()) {
                fs::write(&path, content)
                    .map_err(|e| format!("写入自启动文件失败 ({}): {e}", path.display()))?;
            }
        } else {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(format!("删除自启动文件失败 ({}): {e}", path.display()));
                }
            }
        }
        Ok(())
    }
}

/// WSLg 的 Windows 登录计划任务桥接。
#[cfg(all(unix, not(target_os = "macos")))]
mod wsl {
    use super::executable_path;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    /// 内嵌脚本必须是纯 ASCII，Windows PowerShell 5.1 会按 ANSI 读取无 BOM 文件。
    const SCRIPT: &str = include_str!("wslg_autostart.ps1");

    fn windows_powershell() -> Option<PathBuf> {
        for candidate in [
            "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe",
            "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/pwsh.exe",
        ] {
            if Path::new(candidate).is_file() {
                return Some(PathBuf::from(candidate));
            }
        }
        std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|dir| dir.join("powershell.exe"))
                .find(|path| path.is_file())
        })
    }

    fn script_path() -> Result<PathBuf, String> {
        let dir = crate::logging::log_dir();
        fs::create_dir_all(&dir)
            .map_err(|e| format!("创建自启动脚本目录失败 ({}): {e}", dir.display()))?;
        let path = dir.join("wslg_autostart.ps1");
        let needs_write = fs::read_to_string(&path)
            .map(|existing| existing != SCRIPT)
            .unwrap_or(true);
        if needs_write {
            fs::write(&path, SCRIPT)
                .map_err(|e| format!("写入自启动脚本失败 ({}): {e}", path.display()))?;
        }
        Ok(path)
    }

    fn distro_name() -> Result<String, String> {
        std::env::var("WSL_DISTRO_NAME")
            .ok()
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty())
            .ok_or_else(|| "无法确定当前 WSL 发行版名称（缺少 WSL_DISTRO_NAME）".to_string())
    }

    pub(super) fn sync(enabled: bool) -> Result<(), String> {
        let Some(ps) = windows_powershell() else {
            // 禁用时找不到 PowerShell 视为没有需要清理的任务，避免阻塞普通设置保存。
            if !enabled {
                return Ok(());
            }
            return Err("未找到 Windows PowerShell，无法配置 WSLg 开机自启动".to_string());
        };
        let script = script_path()?;
        let mut command = Command::new(&ps);
        command
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(&script)
            .args(["-Mode", if enabled { "enable" } else { "disable" }]);
        if enabled {
            let distro = distro_name()?;
            let executable = executable_path()?;
            if distro.chars().any(char::is_whitespace) {
                return Err(format!(
                    "WSL 发行版名称包含空白字符，无法注册开机自启动计划任务: {distro}"
                ));
            }
            if executable.contains('"') || executable.contains(['\n', '\r']) {
                return Err(
                    "可执行文件路径包含不支持的字符，无法注册开机自启动计划任务".to_string()
                );
            }
            command.args(["-Distro", &distro, "-Executable", &executable]);
        }
        let output = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("调用 Windows PowerShell 失败: {e}"))?;
        if output.status.success() {
            return Ok(());
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = [stderr.trim(), stdout.trim()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("; ");
        let code = output
            .status
            .code()
            .map(|value| value.to_string())
            .unwrap_or_else(|| "unknown".to_string());
        if detail.is_empty() {
            Err(format!("Windows 登录计划任务更新失败（退出码 {code}）"))
        } else {
            Err(format!("Windows 登录计划任务更新失败: {detail}"))
        }
    }
}

/// 原生 Windows 的注册表 Run 启动项实现。
#[cfg(windows)]
mod windows_startup {
    use super::executable_path;
    use std::process::{Command, Output, Stdio};

    const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN_VALUE: &str = "OpenCodePets";

    fn failure_detail(output: &Output) -> String {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = [stderr.trim(), stdout.trim()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("; ");
        let code = output
            .status
            .code()
            .map(|value| value.to_string())
            .unwrap_or_else(|| "unknown".to_string());
        if detail.is_empty() {
            format!("退出码 {code}")
        } else {
            format!("退出码 {code}: {detail}")
        }
    }

    pub(super) fn sync(enabled: bool) -> Result<(), String> {
        if enabled {
            let executable = executable_path()?;
            let quoted = format!("\"{executable}\"");
            let output = Command::new("reg")
                .args([
                    "add", RUN_KEY, "/v", RUN_VALUE, "/t", "REG_SZ", "/d", &quoted, "/f",
                ])
                .stdin(Stdio::null())
                .output()
                .map_err(|e| format!("调用 reg.exe 失败: {e}"))?;
            if !output.status.success() {
                return Err(format!(
                    "写入 Windows 开机启动项失败 ({})",
                    failure_detail(&output)
                ));
            }
        } else {
            // 先查询再删除，确保禁用一个从未注册过的启动项也能成功。
            let query = Command::new("reg")
                .args(["query", RUN_KEY, "/v", RUN_VALUE])
                .stdin(Stdio::null())
                .output()
                .map_err(|e| format!("调用 reg.exe 失败: {e}"))?;
            if !query.status.success() {
                return Ok(());
            }
            let delete = Command::new("reg")
                .args(["delete", RUN_KEY, "/v", RUN_VALUE, "/f"])
                .stdin(Stdio::null())
                .output()
                .map_err(|e| format!("调用 reg.exe 失败: {e}"))?;
            if !delete.status.success() {
                return Err(format!(
                    "删除 Windows 开机启动项失败 ({})",
                    failure_detail(&delete)
                ));
            }
        }
        Ok(())
    }
}

/// macOS 的 LaunchAgent 实现。
#[cfg(target_os = "macos")]
mod macos_launch_agent {
    use super::executable_path;
    use std::fs;
    use std::path::PathBuf;

    const LABEL: &str = "com.opencodepets.app";

    fn plist_path() -> Result<PathBuf, String> {
        let home = std::env::home_dir().ok_or_else(|| "无法确定用户主目录".to_string())?;
        Ok(home
            .join("Library")
            .join("LaunchAgents")
            .join(format!("{LABEL}.plist")))
    }

    fn escape_xml(value: &str) -> String {
        value
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&apos;")
    }

    pub(super) fn sync(enabled: bool) -> Result<(), String> {
        let path = plist_path()?;
        if enabled {
            let executable = escape_xml(&executable_path()?);
            let content = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>Label</key>\n  <string>{LABEL}</string>\n  <key>ProgramArguments</key>\n  <array>\n    <string>{executable}</string>\n  </array>\n  <key>RunAtLoad</key>\n  <true/>\n</dict>\n</plist>\n"
            );
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)
                    .map_err(|e| format!("创建 LaunchAgents 目录失败 ({}): {e}", dir.display()))?;
            }
            if fs::read_to_string(&path).ok().as_deref() != Some(content.as_str()) {
                fs::write(&path, content)
                    .map_err(|e| format!("写入 LaunchAgent 失败 ({}): {e}", path.display()))?;
            }
        } else {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(format!("删除 LaunchAgent 失败 ({}): {e}", path.display()));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn xdg_desktop_entry_quotes_exec_path() {
        let entry = xdg::desktop_entry("/opt/OpenCode Pets/run");
        assert!(entry.contains("Type=Application"));
        assert!(entry.contains("Exec=\"/opt/OpenCode Pets/run\""));
        assert!(entry.contains("X-GNOME-Autostart-enabled=true"));
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn desktop_exec_escapes_special_characters() {
        assert_eq!(
            xdg::quote_exec("/tmp/a\"b$c%d`e\\f"),
            "\"/tmp/a\\\"b\\$c%%d\\`e\\\\f\""
        );
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn detects_wsl_environment() {
        assert!(is_wsl_from(Some("Ubuntu-22.04"), ""));
        assert!(!is_wsl_from(Some("  "), "6.8.0-generic"));
        assert!(is_wsl_from(None, "4.4.0-19041-Microsoft"));
        assert!(!is_wsl_from(None, "6.8.0-generic"));
    }
}
