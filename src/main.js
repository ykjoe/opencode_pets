// OpenCode Pets 前端入口
// Tauri v2 在 app.withGlobalTauri=true 时会注入 window.__TAURI__：
//   window.__TAURI__.core.invoke   -> invoke
//   window.__TAURI__.event.listen  -> listen

function getTauriAPI() {
  const tauri = window.__TAURI__;
  if (!tauri) {
    console.error('[OpenCode Pets] window.__TAURI__ 未定义 - 检查 tauri.conf.json 的 app.withGlobalTauri');
    return { invoke: null, listen: null };
  }

  console.log('[OpenCode Pets] __TAURI__ keys:', Object.keys(tauri));
  return {
    invoke: tauri.core?.invoke || tauri.invoke || null,
    listen: tauri.event?.listen || tauri.listen || null,
  };
}

const { invoke, listen } = getTauriAPI();

const statusEl = document.getElementById('status');
const activeEl = document.getElementById('stat-active');
const totalEl = document.getElementById('stat-total');
const serverEl = document.getElementById('stat-server');
const petFaceEl = document.getElementById('pet-face');
const petMoodEl = document.getElementById('pet-mood');
const petEl = document.getElementById('pet');
const btnRefresh = document.getElementById('btn-refresh');

// 右键菜单与日志面板元素
const contextMenuEl = document.getElementById('context-menu');
const menuOpenLogsEl = document.getElementById('menu-open-logs');
const menuRefreshEl = document.getElementById('menu-refresh');
const logModalEl = document.getElementById('log-modal');
const logContentEl = document.getElementById('log-content');
const logPathEl = document.getElementById('log-path');
const logCloseEl = document.getElementById('log-close');
const logRefreshEl = document.getElementById('log-refresh');

// 轮询间隔（毫秒），作为 SSE 降级方案
const POLL_INTERVAL_MS = 5000;
let pollTimer = null;
let logTimer = null;
let sseConnected = false;
let lastError = null;

// 把前端日志发送到后端统一日志文件（后端不可用时静默忽略）
function uiLog(level, message) {
  if (!invoke) return;
  try {
    Promise.resolve(invoke('monitor_log', { level, message })).catch(() => {});
  } catch {
    // 忽略
  }
}

function logErrorOnce(message) {
  if (lastError === message) return;
  lastError = message;
  uiLog('ERROR', message);
}

function clearLastError() {
  if (lastError === null) return;
  lastError = null;
  uiLog('INFO', 'monitor_init 已恢复连接');
}

async function safeInvoke(cmd, args) {
  if (!invoke) {
    throw new Error('Tauri invoke 不可用（window.__TAURI__.core.invoke 缺失）');
  }
  return await invoke(cmd, args);
}

async function update() {
  try {
    const state = await safeInvoke('monitor_init');
    clearLastError();
    statusEl.textContent = sseConnected ? '实时连接' : '已连接';
    statusEl.className = 'status-indicator connected';
    activeEl.textContent = state.active_conversations;
    totalEl.textContent = state.total_conversations;
    serverEl.textContent = state.server_url || '-';
    updatePet(state);
  } catch (e) {
    const msg = e && e.message ? e.message : String(e);
    statusEl.textContent = '未连接';
    statusEl.className = 'status-indicator disconnected';
    logErrorOnce(`monitor_init 失败: ${msg}`);
    console.error('[OpenCode Pets] monitor_init 失败:', e);
  }
}

function petForState(state) {
  const conversations = state.conversations || [];
  const active = state.active_conversations || 0;
  const hasError = conversations.some((c) => c.status === 'error');
  const hasWaiting = conversations.some((c) => c.status === 'waiting_input');
  const hasToolCalling = conversations.some((c) => c.status === 'tool_calling');

  if (hasError) {
    return { face: '😰', mood: '压力', color: '#ef4444', cls: 'pet stressed' };
  }
  if (active >= 3) {
    return { face: '😵‍💫', mood: '忙碌', color: '#f59e0b', cls: 'pet busy' };
  }
  if (hasToolCalling) {
    return { face: '🛠️', mood: '调用中', color: '#3b82f6', cls: 'pet' };
  }
  if (active >= 1 || hasWaiting) {
    return { face: '😺', mood: '活跃', color: '#22c55e', cls: 'pet' };
  }
  return { face: '😴', mood: '空闲', color: '#94a3b8', cls: 'pet idle' };
}

function updatePet(state) {
  const { face, mood, color, cls } = petForState(state);
  petFaceEl.textContent = face;
  petMoodEl.textContent = mood;
  petMoodEl.style.color = color;
  petEl.className = cls;
}

// 处理来自 SSE 的实时事件，立即刷新宠物状态
async function handleMonitorEvent(event) {
  try {
    const payload = event.payload;
    if (!payload) return;

    sseConnected = true;
    statusEl.textContent = '实时连接';
    statusEl.className = 'status-indicator connected';

    // 只有与对话状态相关的事件才触发刷新
    const relevantTypes = [
      'server.connected',
      'session.created',
      'session.updated',
      'session.deleted',
      'message.created',
      'message.updated',
      'tool.call',
      'tool.result',
    ];
    if (!relevantTypes.includes(payload.event_type)) {
      return;
    }
    await update();
  } catch (e) {
    console.error('[OpenCode Pets] handleMonitorEvent 失败:', e);
  }
}

function startPoll() {
  if (pollTimer) clearInterval(pollTimer);
  update();
  // 时间监听机制：后台定时轮询，作为 SSE 的降级方案
  pollTimer = setInterval(update, POLL_INTERVAL_MS);
}

function stopPoll() {
  if (pollTimer) {
    clearInterval(pollTimer);
    pollTimer = null;
  }
}

// ---------- 日志面板 ----------

async function refreshLogs() {
  if (!logModalEl.classList.contains('open')) return;
  try {
    const lines = await safeInvoke('monitor_get_logs');
    const path = await safeInvoke('monitor_get_log_path');
    logPathEl.textContent = path || '';
    const text = (lines || []).join('\n');
    logContentEl.textContent = text || '(暂无日志)';
    logContentEl.scrollTop = logContentEl.scrollHeight;
  } catch (e) {
    logContentEl.textContent = `读取日志失败: ${e}`;
  }
}

function openLogModal() {
  logModalEl.classList.add('open');
  refreshLogs();
  if (logTimer) clearInterval(logTimer);
  logTimer = setInterval(refreshLogs, 1000);
}

function closeLogModal() {
  logModalEl.classList.remove('open');
  if (logTimer) {
    clearInterval(logTimer);
    logTimer = null;
  }
}

logCloseEl.addEventListener('click', closeLogModal);
logRefreshEl.addEventListener('click', refreshLogs);
logModalEl.addEventListener('click', (e) => {
  if (e.target === logModalEl) closeLogModal();
});
document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') {
    closeLogModal();
    hideContextMenu();
  }
});

// ---------- 右键菜单 ----------

function hideContextMenu() {
  contextMenuEl.classList.add('hidden');
}

function showContextMenu(x, y) {
  contextMenuEl.classList.remove('hidden');
  const menuWidth = contextMenuEl.offsetWidth || 160;
  const menuHeight = contextMenuEl.offsetHeight || 80;
  const left = Math.min(x, window.innerWidth - menuWidth - 4);
  const top = Math.min(y, window.innerHeight - menuHeight - 4);
  contextMenuEl.style.left = `${Math.max(4, left)}px`;
  contextMenuEl.style.top = `${Math.max(4, top)}px`;
}

document.addEventListener('contextmenu', (e) => {
  e.preventDefault();
  showContextMenu(e.clientX, e.clientY);
});

document.addEventListener('click', (e) => {
  if (!contextMenuEl.contains(e.target)) {
    hideContextMenu();
  }
});

window.addEventListener('blur', hideContextMenu);

menuOpenLogsEl.addEventListener('click', () => {
  hideContextMenu();
  openLogModal();
});

menuRefreshEl.addEventListener('click', () => {
  hideContextMenu();
  update();
});

// ---------- 背景梅花 ----------

function generateBlossoms() {
  const blossoms = document.getElementById('blossoms');
  if (!blossoms) return;
  const count = 24;
  const colors = ['#ef4444', '#f87171', '#fb7185'];
  for (let i = 0; i < count; i++) {
    const b = document.createElement('div');
    b.className = 'plum-blossom';
    b.textContent = '✿';
    b.style.left = Math.random() * 100 + 'vw';
    b.style.top = Math.random() * 100 + 'vh';
    b.style.fontSize = 1 + Math.random() * 2 + 'rem';
    b.style.color = colors[Math.floor(Math.random() * colors.length)];
    b.style.opacity = String(0.15 + Math.random() * 0.35);
    b.style.animationDelay = Math.random() * 12 + 's';
    b.style.animationDuration = 10 + Math.random() * 10 + 's';
    blossoms.appendChild(b);
  }
}

btnRefresh.addEventListener('click', update);

// 页面可见性监听：切回标签页时立即刷新一次
document.addEventListener('visibilitychange', () => {
  if (!document.hidden) {
    update();
  }
});

// 初始化
async function init() {
  generateBlossoms();
  uiLog('INFO', `前端初始化，__TAURI__=${window.__TAURI__ ? '已注入' : '缺失'}`);

  if (!invoke) {
    statusEl.textContent = 'IPC 不可用';
    statusEl.className = 'status-indicator disconnected';
    return;
  }

  await update();

  // 启动 SSE 实时订阅（不用插件，官方 API）
  try {
    await safeInvoke('monitor_subscribe_events');
    sseConnected = true;
    statusEl.textContent = '实时连接';
    statusEl.className = 'status-indicator connected';
    uiLog('INFO', 'SSE 订阅启动成功');
  } catch (e) {
    console.error('[OpenCode Pets] monitor_subscribe_events 失败，降级轮询:', e);
    uiLog('ERROR', `monitor_subscribe_events 失败: ${e}`);
    sseConnected = false;
  }

  // 监听 Tauri 事件：来自 SSE 的实时推送
  try {
    const unlisten = await listen('monitor-event', handleMonitorEvent);
    window.addEventListener('beforeunload', () => {
      unlisten.then((fn) => fn && fn());
      stopPoll();
    });
  } catch (e) {
    console.error('[OpenCode Pets] listen 注册失败:', e);
    uiLog('ERROR', `listen('monitor-event') 注册失败: ${e}`);
  }

  // 启动轮询（SSE 降级）
  startPoll();
}

init();
