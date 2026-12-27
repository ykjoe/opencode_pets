//! 运行时日志模块。
//!
//! 同时把日志写入内存环形缓冲与磁盘文件（Linux `~/.local/state/opencode-pets/pets.log`，
//! Windows `%LOCALAPPDATA%\opencode-pets\pets.log`），
//! 供前端日志面板展示，方便排查 OpenCode 连接失败的原因。
//! 日志中不会写入认证密码等敏感信息。

use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

/// 内存中最多保留的日志行数。
const MAX_MEMORY_LINES: usize = 2000;
/// `log_once` 最近去重键的数量，避免 A/B 交替错误反复刷屏。
const DEDUP_WINDOW: usize = 32;

static LOG_LINES: LazyLock<Mutex<Vec<String>>> = LazyLock::new(|| Mutex::new(Vec::new()));
static RECENT_LOGS: LazyLock<Mutex<VecDeque<String>>> =
    LazyLock::new(|| Mutex::new(VecDeque::new()));
static FILE_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

/// 获取日志目录。
///
/// 优先遵循 `XDG_STATE_HOME`；Windows 未设置时使用 `%LOCALAPPDATA%`；
/// 其余平台默认 `~/.local/state`。
pub fn log_dir() -> PathBuf {
    if let Ok(base) = std::env::var("XDG_STATE_HOME") {
        return PathBuf::from(base).join("opencode-pets");
    }
    #[cfg(windows)]
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(local).join("opencode-pets");
    }
    std::env::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".local/state/opencode-pets")
}

/// 获取日志文件完整路径。
pub fn log_file_path() -> PathBuf {
    log_dir().join("pets.log")
}

/// 初始化日志系统，创建日志目录并写入启动分隔行。
pub fn init() {
    if let Err(e) = fs::create_dir_all(log_dir()) {
        eprintln!("failed to create log directory: {e}");
    }
    log("INFO", "=== OpenCode Pets started ===");
}

/// 追加一条日志（写入内存与文件，同时输出到 stderr）。
pub fn log(level: &str, message: impl AsRef<str>) {
    let message = message.as_ref();
    let timestamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    let line = format!("[{timestamp}] {level:<5} {message}");

    {
        let mut lines = LOG_LINES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if lines.len() >= MAX_MEMORY_LINES {
            lines.remove(0);
        }
        lines.push(line.clone());
    }

    {
        let _guard = FILE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_file_path())
        {
            Ok(mut file) => {
                if let Err(e) = writeln!(file, "{line}") {
                    eprintln!("failed to write log file: {e}");
                }
            }
            Err(e) => eprintln!("failed to open log file: {e}"),
        }
    }

    eprintln!("{line}");
}

/// 记录最近出现的去重键；返回 true 表示该键在窗口内未出现（应真正写日志）。
fn remember_dedup_key(seen: &mut VecDeque<String>, key: &str) -> bool {
    if seen.iter().any(|existing| existing == key) {
        return false;
    }
    if seen.len() >= DEDUP_WINDOW {
        seen.pop_front();
    }
    seen.push_back(key.to_string());
    true
}

/// 与最近若干条日志去重后追加，避免轮询失败或交替错误反复刷屏。
pub fn log_once(level: &str, message: impl AsRef<str>) {
    let message = message.as_ref();
    let key = format!("{level}:{message}");
    {
        let mut seen = RECENT_LOGS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !remember_dedup_key(&mut seen, &key) {
            return;
        }
    }
    log(level, message);
}

/// 返回内存中缓存的日志行（按时间顺序）。
pub fn get_logs() -> Vec<String> {
    LOG_LINES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedup_remembers_recent_keys_beyond_last_line() {
        let mut seen = VecDeque::new();
        assert!(remember_dedup_key(&mut seen, "A"));
        assert!(remember_dedup_key(&mut seen, "B"));
        assert!(!remember_dedup_key(&mut seen, "A"));
        assert!(!remember_dedup_key(&mut seen, "B"));
    }

    #[test]
    fn dedup_window_evicts_oldest_entries() {
        let mut seen = VecDeque::new();
        for i in 0..DEDUP_WINDOW {
            assert!(remember_dedup_key(&mut seen, &format!("k{i}")));
        }
        assert_eq!(seen.len(), DEDUP_WINDOW);
        assert!(remember_dedup_key(&mut seen, "new-key"));
        assert_eq!(seen.len(), DEDUP_WINDOW);
        assert!(remember_dedup_key(&mut seen, "k0"));
    }
}
