//! 运行时日志模块。
//!
//! 同时把日志写入内存环形缓冲与磁盘文件（`~/.local/state/opencode-pets/pets.log`），
//! 供前端日志面板展示，方便排查 OpenCode 连接失败的原因。
//! 日志中不会写入认证密码等敏感信息。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

/// 内存中最多保留的日志行数。
const MAX_MEMORY_LINES: usize = 2000;

static LOG_LINES: LazyLock<Mutex<Vec<String>>> = LazyLock::new(|| Mutex::new(Vec::new()));
static LAST_DEDUP: LazyLock<Mutex<Option<String>>> = LazyLock::new(|| Mutex::new(None));
static FILE_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

/// 获取日志目录（优先遵循 `XDG_STATE_HOME`，默认 `~/.local/state/opencode-pets`）。
pub fn log_dir() -> PathBuf {
    let base = std::env::var("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            std::env::home_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".local/state")
        });
    base.join("opencode-pets")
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

/// 与上一条去重后追加日志，避免轮询失败时每 5 秒重复刷屏。
pub fn log_once(level: &str, message: impl AsRef<str>) {
    let message = message.as_ref();
    let key = format!("{level}:{message}");
    {
        let mut last = LAST_DEDUP
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if last.as_deref() == Some(key.as_str()) {
            return;
        }
        *last = Some(key);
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
