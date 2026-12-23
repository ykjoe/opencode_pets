// Tauri v2 提供全局 __TAURI__ 对象，无需 CDN 导入
// 结构（来自 tauri-2.13.1/scripts/bundle.global.js）：
//   window.__TAURI__.core.invoke   <- invoke
//   window.__TAURI__.event.listen  <- listen
const invoke = window.__TAURI__?.core?.invoke;
const listen = window.__TAURI__?.event?.listen;

const statusEl = document.getElementById('status');
const activeEl = document.getElementById('stat-active');
const totalEl = document.getElementById('stat-total');
const serverEl = document.getElementById('stat-server');
const petFaceEl = document.getElementById('pet-face');
const petMoodEl = document.getElementById('pet-mood');
const petEl = document.getElementById('pet');
const btnRefresh = document.getElementById('btn-refresh');

// 轮询间隔（毫秒），作为 SSE 降级方案
const POLL_INTERVAL_MS = 5000;
let pollTimer = null;
let sseConnected = false;

async function update() {
  try {
    const state = await invoke('monitor_init');
    statusEl.textContent = '已连接';
    statusEl.className = 'status-indicator connected';
    activeEl.textContent = state.active_conversations;
    totalEl.textContent = state.total_conversations;
    serverEl.textContent = state.server_url || '-';
    updatePet(state);
  } catch (e) {
    statusEl.textContent = '未连接';
    statusEl.className = 'status-indicator disconnected';
    console.error('monitor_init failed:', e);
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

    sseConnected = true;
    statusEl.textContent = '实时连接';
    statusEl.className = 'status-indicator connected';

    // 立即获取最新状态
    await update();
  } catch (e) {
    console.error('handleMonitorEvent failed:', e);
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

btnRefresh.addEventListener('click', update);

// 页面可见性监听：切回标签页时立即刷新一次
document.addEventListener('visibilitychange', () => {
  if (!document.hidden) {
    update();
  }
});

// 初始化
async function init() {
  await update();

  // 启动 SSE 实时订阅（不用插件，官方 API）
  try {
    await invoke('monitor_subscribe_events');
    sseConnected = true;
    statusEl.textContent = '实时连接';
    statusEl.className = 'status-indicator connected';
  } catch (e) {
    console.error('monitor_subscribe_events failed, falling back to polling:', e);
    sseConnected = false;
  }

  // 监听 Tauri 事件：来自 SSE 的实时推送
  const unlisten = await listen('monitor-event', handleMonitorEvent);

  // 页面卸载时取消监听
  window.addEventListener('beforeunload', () => {
    unlisten.then((fn) => fn());
    stopPoll();
  });

  // 启动轮询（SSE 降级）
  startPoll();
}

init();
