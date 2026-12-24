// 日志窗口逻辑：实时显示后端内存日志与日志文件路径

import { getTauriAPI } from './tauri.js';
import { loadTheme } from './theme.js';

const { invoke, listen } = getTauriAPI();

const pathEl = document.getElementById('log-path');
const contentEl = document.getElementById('log-content');
const refreshBtn = document.getElementById('btn-refresh');

async function refreshLogs() {
  if (!invoke) {
    contentEl.textContent = 'Tauri invoke 不可用';
    return;
  }
  try {
    const [lines, path] = await Promise.all([
      invoke('monitor_get_logs'),
      invoke('monitor_get_log_path'),
    ]);
    pathEl.textContent = path || '';
    const nearBottom = contentEl.scrollHeight - contentEl.scrollTop - contentEl.clientHeight < 40;
    contentEl.textContent = (lines || []).join('\n') || '(暂无日志)';
    if (nearBottom) {
      contentEl.scrollTop = contentEl.scrollHeight;
    }
  } catch (e) {
    contentEl.textContent = `读取日志失败: ${e}`;
  }
}

refreshBtn.addEventListener('click', refreshLogs);

loadTheme(invoke);
if (listen) {
  listen('config-changed', () => loadTheme(invoke)).catch(() => {});
}

refreshLogs();
const timer = setInterval(refreshLogs, 1000);
window.addEventListener('beforeunload', () => clearInterval(timer));
