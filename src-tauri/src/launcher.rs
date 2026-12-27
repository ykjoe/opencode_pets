//! 启动 OpenCode 客户端：优先 OpenCode Desktop，失败后回退到在终端窗口中运行 OpenCode CLI。
//!
//! 设置中可为两者分别填写地址（可执行文件路径，Desktop 也可填写安装目录）；留空时按平台
//! 常见安装位置、PATH 猜测。Desktop 启动失败（未找到或无法执行）时尝试 CLI；只有两者都
//! 失败才向调用方返回错误。本模块只启动用户桌面上的客户端/终端，不会启动或管理 OpenCode
//! 后台服务器。

use crate::config::AppConfig;
use crate::logging;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// 实际成功使用的启动方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchMethod {
    /// OpenCode Desktop 桌面客户端。
    Desktop,
    /// 终端窗口中的 OpenCode CLI。
    Cli,
}

/// 启动 OpenCode 客户端：优先 Desktop，失败回退 CLI；两者都失败才返回错误。
pub fn open_opencode(config: &AppConfig) -> Result<LaunchMethod, String> {
    let desktop_configured = clean_path(&config.opencode_desktop_path);
    let cli_configured = clean_path(&config.opencode_cli_path);

    match launch_desktop(&desktop_configured) {
        Ok(path) => {
            logging::log(
                "INFO",
                format!("打开 OpenCode: 已启动 Desktop ({})", path.display()),
            );
            Ok(LaunchMethod::Desktop)
        }
        Err(desktop_err) => {
            logging::log(
                "WARN",
                format!("打开 OpenCode: Desktop 启动失败，回退 CLI: {desktop_err}"),
            );
            match launch_cli(&cli_configured) {
                Ok(path) => {
                    logging::log(
                        "INFO",
                        format!("打开 OpenCode: 已在终端启动 CLI ({})", path.display()),
                    );
                    Ok(LaunchMethod::Cli)
                }
                Err(cli_err) => Err(format!("Desktop: {desktop_err}; CLI: {cli_err}")),
            }
        }
    }
}

/// 设置页占位提示用：返回自动猜到的 OpenCode Desktop 路径（只查找，不启动）。
pub fn guessed_desktop_path() -> Option<PathBuf> {
    for candidate in desktop_candidates() {
        for path in expand_desktop_candidate(&candidate) {
            if path.exists() {
                return Some(path);
            }
            // 裸命令名（如 PATH 中的 opencode-desktop）在候选列表中不存在对应文件
            if path.components().count() == 1
                && let Some(found) = find_in_path(&path.to_string_lossy())
            {
                return Some(found);
            }
        }
    }
    None
}

/// 设置页占位提示用：返回自动猜到的 OpenCode CLI 路径（只查找，不执行）。
pub fn guessed_cli_path() -> Option<PathBuf> {
    find_guessed_cli()
}

/// 清理路径输入：去空白、去成对引号、展开 `~/`。
fn clean_path(input: &str) -> String {
    let trimmed = input.trim();
    let unquoted = trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| {
            trimmed
                .strip_prefix('\'')
                .and_then(|s| s.strip_suffix('\''))
        })
        .unwrap_or(trimmed)
        .trim();
    if let Some(rest) = unquoted.strip_prefix("~/")
        && let Some(home) = std::env::home_dir()
    {
        return home.join(rest).to_string_lossy().into_owned();
    }
    unquoted.to_string()
}

// ---------- OpenCode Desktop ----------

fn launch_desktop(configured: &str) -> Result<PathBuf, String> {
    let candidates: Vec<PathBuf> = if configured.is_empty() {
        desktop_candidates()
    } else {
        vec![PathBuf::from(configured)]
    };
    let mut errors: Vec<String> = Vec::new();
    if candidates.is_empty() {
        return Err("未找到 OpenCode Desktop 安装位置（可在设置中填写地址）".to_string());
    }

    for candidate in candidates {
        let attempts = expand_desktop_candidate(&candidate);
        if attempts.is_empty() {
            errors.push(format!(
                "{}: 目录中未找到 OpenCode Desktop 可执行文件",
                candidate.display()
            ));
            continue;
        }
        for path in attempts {
            match spawn_desktop(&path) {
                Ok(()) => return Ok(path),
                Err(e) => errors.push(format!("{}: {e}", path.display())),
            }
        }
    }

    Err(format!(
        "无法启动 OpenCode Desktop（{}）",
        errors.join("; ")
    ))
}

/// 取消用户填写的地址中的目录形式：安装目录会展开为常见可执行文件名。
fn expand_desktop_candidate(candidate: &Path) -> Vec<PathBuf> {
    let is_app_bundle = candidate
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("app"));
    if is_app_bundle || !candidate.is_dir() {
        return vec![candidate.to_path_buf()];
    }

    let mut names: Vec<&str> = vec![
        "opencode-desktop",
        "opencode-desktop.AppImage",
        "OpenCode.AppImage",
    ];
    if cfg!(windows) {
        names = vec![
            "opencode-desktop.exe",
            "OpenCode.exe",
            "OpenCode Desktop.exe",
        ];
    } else if cfg!(target_os = "macos") {
        names = vec!["OpenCode.app", "OpenCode Desktop.app"];
    }
    names
        .into_iter()
        .map(|name| candidate.join(name))
        .filter(|path| path.exists())
        .collect()
}

/// 为 cmd.exe 参数加双引号并移除会破坏引号/命令行的字符，兼容含空格路径并避免
/// `& | ^` 等被当作命令分隔符解释。
fn quote_cmd_arg(value: &str) -> String {
    let sanitized: String = value
        .chars()
        .filter(|c| !matches!(c, '"' | '\r' | '\n' | '\0'))
        .collect();
    format!("\"{sanitized}\"")
}

fn spawn_desktop(path: &Path) -> Result<(), String> {
    let text = path.to_string_lossy();
    let text_str: &str = text.as_ref();
    let lower = text.to_lowercase();

    let mut command = if lower.ends_with(".app") && path.is_dir() {
        // macOS 应用包：交给 open 启动
        let mut cmd = Command::new("open");
        cmd.arg(path);
        cmd
    } else if cfg!(windows) && (lower.ends_with(".lnk") || lower.ends_with(".url")) {
        // Windows 快捷方式：通过 cmd start 打开（路径加引号，支持空格与特殊字符）
        let quoted = quote_cmd_arg(text_str);
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", "start", "", quoted.as_str()]);
        cmd
    } else {
        Command::new(path)
    };

    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn desktop_candidates() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();

    #[cfg(windows)]
    {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        let program_files = [
            std::env::var_os("PROGRAMFILES"),
            std::env::var_os("PROGRAMFILES(X86)"),
        ];
        if let Some(local) = &local {
            for rel in [
                r"Programs\ai.opencode.desktop\opencode-desktop.exe",
                r"Programs\opencode-desktop\opencode-desktop.exe",
                r"Programs\OpenCode\OpenCode.exe",
                r"Programs\opencode\opencode-desktop.exe",
                r"opencode-desktop\opencode-desktop.exe",
            ] {
                let p = local.join(rel);
                if p.is_file() {
                    out.push(p);
                }
            }
        }
        for root in program_files.into_iter().flatten() {
            let root = PathBuf::from(root);
            for rel in [
                r"OpenCode\OpenCode.exe",
                r"OpenCode Desktop\OpenCode.exe",
                r"opencode-desktop\opencode-desktop.exe",
            ] {
                let p = root.join(rel);
                if p.is_file() {
                    out.push(p);
                }
            }
        }
        out.push(PathBuf::from("opencode-desktop.exe"));
        out.push(PathBuf::from("opencode-desktop"));
    }

    #[cfg(target_os = "macos")]
    {
        for p in [
            "/Applications/OpenCode.app",
            "/Applications/OpenCode Desktop.app",
        ] {
            let p = PathBuf::from(p);
            if p.exists() {
                out.push(p);
            }
        }
        if let Some(home) = std::env::home_dir() {
            for name in ["OpenCode.app", "OpenCode Desktop.app"] {
                let p = home.join("Applications").join(name);
                if p.exists() {
                    out.push(p);
                }
            }
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        // WSL：扫描 Windows 用户目录下 OpenCode Desktop 的常见安装位置
        if let Ok(entries) = std::fs::read_dir("/mnt/c/Users") {
            for entry in entries.flatten() {
                let programs = entry.path().join("AppData/Local/Programs");
                for rel in [
                    "ai.opencode.desktop/opencode-desktop.exe",
                    "opencode-desktop/opencode-desktop.exe",
                    "OpenCode/OpenCode.exe",
                    "opencode/opencode-desktop.exe",
                ] {
                    let p = programs.join(rel);
                    if p.is_file() {
                        out.push(p);
                    }
                }
            }
        }
        if let Some(home) = std::env::home_dir() {
            for rel in [
                ".local/bin/opencode-desktop",
                "Applications/OpenCode.AppImage",
            ] {
                let p = home.join(rel);
                if p.is_file() {
                    out.push(p);
                }
            }
        }
        for p in [
            "/usr/local/bin/opencode-desktop",
            "/usr/bin/opencode-desktop",
            "/opt/OpenCode/opencode-desktop",
            "/opt/opencode-desktop/opencode-desktop",
        ] {
            let p = PathBuf::from(p);
            if p.is_file() {
                out.push(p);
            }
        }
        out.push(PathBuf::from("opencode-desktop"));
    }

    out
}

// ---------- OpenCode CLI ----------

fn launch_cli(configured: &str) -> Result<PathBuf, String> {
    let cli = if configured.is_empty() {
        find_guessed_cli()
    } else {
        find_cli(configured)
    }
    .ok_or_else(|| {
        if configured.is_empty() {
            "未找到 OpenCode CLI（已查找常见路径与 PATH，可在设置中填写地址）".to_string()
        } else {
            format!("OpenCode CLI 不存在或不可执行: {configured}")
        }
    })?;

    launch_cli_in_terminal(&cli)?;
    Ok(cli)
}

/// 按用户填写的路径/命令名解析 CLI（相对路径、绝对路径或 PATH 中的命令名）。
fn find_cli(spec: &str) -> Option<PathBuf> {
    let spec = clean_path(spec);
    if spec.is_empty() {
        return None;
    }
    let path = Path::new(&spec);
    let has_separator = spec.contains('/') || (cfg!(windows) && spec.contains('\\'));
    if path.is_absolute() || has_separator {
        return is_executable_file(path).then(|| path.to_path_buf());
    }
    find_in_path(&spec)
}

/// 未配置时猜测 CLI 位置：常见安装目录 + PATH 中的 `opencode`。
fn find_guessed_cli() -> Option<PathBuf> {
    for candidate in cli_candidates() {
        if let Some(found) = find_cli(&candidate.to_string_lossy()) {
            return Some(found);
        }
    }
    find_in_path("opencode")
}

fn cli_candidates() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();

    #[cfg(windows)]
    {
        if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
            for rel in [
                r".opencode\bin\opencode.exe",
                r".local\bin\opencode.exe",
                r".bun\bin\opencode.exe",
                r"bin\opencode.exe",
            ] {
                out.push(home.join(rel));
            }
        }
        if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
            out.push(appdata.join(r"npm\opencode.cmd"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            out.push(local.join(r"Programs\opencode\opencode.exe"));
        }
    }

    #[cfg(not(windows))]
    {
        if let Some(home) = std::env::home_dir() {
            for rel in [
                ".opencode/bin/opencode",
                ".local/bin/opencode",
                ".bun/bin/opencode",
                "bin/opencode",
            ] {
                out.push(home.join(rel));
            }
        }
        for p in [
            "/usr/local/bin/opencode",
            "/usr/bin/opencode",
            "/opt/homebrew/bin/opencode",
        ] {
            out.push(PathBuf::from(p));
        }
    }

    out
}

/// 在 PATH 中查找命令/文件；`name` 本身包含路径分隔符时直接检查该路径。
fn find_in_path(name: &str) -> Option<PathBuf> {
    if name.contains('/') || (cfg!(windows) && name.contains('\\')) {
        let p = PathBuf::from(name);
        return is_executable_file(&p).then_some(p);
    }

    let path_var = std::env::var_os("PATH")?;
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".to_string())
            .split(';')
            .filter(|ext| !ext.is_empty())
            .map(|ext| ext.to_string())
            .collect()
    } else {
        vec![String::new()]
    };

    for dir in std::env::split_paths(&path_var) {
        for ext in &exts {
            let lower_name = name.to_lowercase();
            let lower_ext = ext.to_lowercase();
            let candidate = if !ext.is_empty() && !lower_name.ends_with(&lower_ext) {
                dir.join(format!("{name}{ext}"))
            } else {
                dir.join(name)
            };
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 == 0 {
            return false;
        }
    }
    true
}

// ---------- 终端窗口 ----------

#[cfg(all(unix, not(target_os = "macos")))]
fn launch_cli_in_terminal(cli: &Path) -> Result<(), String> {
    let mut terminals: Vec<(String, Vec<String>)> = Vec::new();
    if let Ok(term) = std::env::var("TERMINAL") {
        let mut parts = term.split_whitespace();
        if let Some(program) = parts.next() {
            terminals.push((
                program.to_string(),
                parts.map(str::to_string).collect::<Vec<_>>(),
            ));
        }
    }
    for name in [
        "x-terminal-emulator",
        "gnome-terminal",
        "kgx",
        "konsole",
        "xfce4-terminal",
        "mate-terminal",
        "lxterminal",
        "alacritty",
        "kitty",
        "wezterm",
        "xterm",
    ] {
        terminals.push((name.to_string(), Vec::new()));
    }

    let cli_arg = cli.to_string_lossy().to_string();
    let mut errors: Vec<String> = Vec::new();
    for (program, prefix) in terminals {
        let Some(prog_path) = find_in_path(&program) else {
            continue;
        };
        let base = Path::new(&program)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(program.as_str())
            .to_string();
        let mut args = prefix;
        match base.as_str() {
            "gnome-terminal" | "kgx" | "mate-terminal" | "lxterminal" => {
                args.push("--".to_string());
                args.push(cli_arg.clone());
            }
            "konsole" => {
                args.push("-e".to_string());
                args.push(cli_arg.clone());
            }
            "xfce4-terminal" => {
                args.push("-x".to_string());
                args.push(cli_arg.clone());
            }
            "wezterm" => {
                args.push("start".to_string());
                args.push("--".to_string());
                args.push(cli_arg.clone());
            }
            _ => {
                args.push("-e".to_string());
                args.push(cli_arg.clone());
            }
        }
        match Command::new(&prog_path)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(_) => {
                logging::log("INFO", format!("已打开终端 {base} 运行 OpenCode CLI"));
                return Ok(());
            }
            Err(e) => errors.push(format!("{base}: {e}")),
        }
    }

    Err(format!(
        "无法打开终端运行 OpenCode CLI（已尝试 x-terminal-emulator/gnome-terminal/xterm 等）: {}",
        errors.join("; ")
    ))
}

#[cfg(target_os = "macos")]
fn launch_cli_in_terminal(cli: &Path) -> Result<(), String> {
    let command = format!("'{}'", cli.to_string_lossy().replace('\'', "'\\''"));
    let escaped = command.replace('\\', "\\\\").replace('"', "\\\"");
    let script =
        format!("tell application \"Terminal\"\nactivate\ndo script \"{escaped}\"\nend tell");
    Command::new("osascript")
        .args(["-e", script.as_str()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("无法打开终端运行 OpenCode CLI: {e}"))
}

#[cfg(windows)]
fn launch_cli_in_terminal(cli: &Path) -> Result<(), String> {
    let cli_str = quote_cmd_arg(&cli.to_string_lossy());
    Command::new("cmd")
        .args([
            "/C",
            "start",
            "OpenCode CLI",
            "cmd.exe",
            "/K",
            cli_str.as_str(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("无法打开终端运行 OpenCode CLI: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_path_trims_whitespace_and_matching_quotes() {
        assert_eq!(clean_path("  /usr/bin/opencode  "), "/usr/bin/opencode");
        assert_eq!(
            clean_path("\"C:\\Program Files\\OpenCode.exe\""),
            "C:\\Program Files\\OpenCode.exe"
        );
        assert_eq!(clean_path("'opencode'"), "opencode");
        assert_eq!(clean_path("  \"  opencode \"  "), "opencode");
    }

    #[test]
    fn quote_cmd_arg_wraps_and_sanitizes_paths() {
        assert_eq!(
            quote_cmd_arg(r"C:\Program Files\OpenCode\OpenCode.exe"),
            r#""C:\Program Files\OpenCode\OpenCode.exe""#
        );
        assert_eq!(quote_cmd_arg("a\"b&c\nd"), r#""ab&cd""#);
    }

    #[test]
    fn find_cli_rejects_nonexistent_explicit_path() {
        assert!(find_cli("/definitely/not/here/opencode-cli").is_none());
        assert!(find_cli("").is_none());
    }

    #[test]
    fn cli_candidates_are_not_empty() {
        assert!(!cli_candidates().is_empty());
        assert!(!desktop_candidates().is_empty());
    }
}
