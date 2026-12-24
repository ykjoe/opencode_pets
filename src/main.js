// OpenCode Pets 悬浮宠物前端入口
// 窗口透明无边框，常驻显示的只有宠物本体；右键弹出原生菜单。

import { getTauriAPI } from './tauri.js';

const { invoke, listen } = getTauriAPI();

const petEl = document.getElementById('pet');
const petBadgeEl = document.getElementById('pet-badge');
const petBubbleEl = document.getElementById('pet-bubble');

// 轮询间隔（毫秒），作为 SSE 的降级方案
const POLL_INTERVAL_MS = 5000;
// 提示气泡显示时长（毫秒）
const BUBBLE_DURATION_MS = 3200;

let pollTimer = null;
let bubbleTimer = null;
let sseConnected = false;
let lastError = null;
let activeServerId = null;
let currentState = null;

// 互斥大状态：立绘动画、光晕颜色与状态徽章由 style.css 中对应的 behavior-* 类切换
const BEHAVIORS = {
  disconnected: { text: '找不到 OpenCode', badge: '' },
  error: { text: '出错了！', badge: '💢' },
  busy: { text: '好忙呀…', badge: '💫' },
  tool: { text: '调用工具中', badge: '🔧' },
  waiting: { text: '等你回复', badge: '❓' },
  working: { text: '工作中', badge: '✨' },
  idle: { text: '空闲', badge: '' },
};

// ---------- Tauri 调用辅助 ----------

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
  uiLog('INFO', '已恢复连接');
}

async function safeInvoke(cmd, args) {
  if (!invoke) {
    throw new Error('Tauri invoke 不可用（window.__TAURI__.core.invoke 缺失）');
  }
  return await invoke(cmd, args);
}

// ---------- 宠物状态与行为 ----------

function behaviorForState(state) {
  if (!state || !state.connected) return 'disconnected';

  const conversations = state.conversations || [];
  const active = state.active_conversations || 0;

  if (conversations.some((c) => c.status === 'error')) return 'error';
  if (active >= 3) return 'busy';
  if (conversations.some((c) => c.status === 'tool_calling')) return 'tool';
  if (conversations.some((c) => c.status === 'waiting_input')) return 'waiting';
  if (active >= 1) return 'working';
  return 'idle';
}

function applyBehavior(behavior, state) {
  const info = BEHAVIORS[behavior] || BEHAVIORS.idle;

  petEl.classList.remove(
    'behavior-idle',
    'behavior-working',
    'behavior-busy',
    'behavior-tool',
    'behavior-waiting',
    'behavior-error',
    'behavior-disconnected',
  );
  petEl.classList.add(`behavior-${behavior}`);
  petBadgeEl.textContent = info.badge || '';
  petBadgeEl.className = info.badge ? 'pet-badge show' : 'pet-badge';

  const lines = [info.text];
  if (state && state.connected) {
    lines.push(`活跃 ${state.active_conversations || 0} / 共 ${state.total_conversations || 0}`);
    if (state.server_url) lines.push(state.server_url);
  } else {
    lines.push('右键 → 设置 可配置服务器');
  }
  petEl.title = lines.join('\n');
}

function showBubble(message) {
  if (!message) return;
  petBubbleEl.textContent = message;
  petBubbleEl.classList.add('show');
  if (bubbleTimer) clearTimeout(bubbleTimer);
  bubbleTimer = setTimeout(() => {
    petBubbleEl.classList.remove('show');
  }, BUBBLE_DURATION_MS);
}

function hideBubble() {
  if (bubbleTimer) {
    clearTimeout(bubbleTimer);
    bubbleTimer = null;
  }
  petBubbleEl.classList.remove('show');
}

async function refresh() {
  try {
    const state = await safeInvoke('monitor_init', { serverId: activeServerId });
    clearLastError();
    currentState = state;
    applyBehavior(behaviorForState(state), state);
  } catch (e) {
    const msg = e && e.message ? e.message : String(e);
    currentState = null;
    applyBehavior('disconnected', null);
    logErrorOnce(`monitor_init 失败: ${msg}`);
    console.error('[OpenCode Pets] monitor_init 失败:', e);
  }
}

async function loadActiveServerId() {
  try {
    const cfg = await safeInvoke('monitor_get_config');
    activeServerId = cfg?.active_server_id || null;
  } catch (e) {
    activeServerId = null;
    console.error('[OpenCode Pets] 读取配置失败:', e);
  }
}

function startPoll() {
  if (pollTimer) clearInterval(pollTimer);
  // 时间监听机制：后台定时轮询，作为 SSE 的降级方案
  pollTimer = setInterval(refresh, POLL_INTERVAL_MS);
}

// ---------- SSE 实时事件 ----------

const RELEVANT_EVENT_TYPES = [
  'server.connected',
  'session.created',
  'session.updated',
  'session.deleted',
  'message.created',
  'message.updated',
  'tool.call',
  'tool.result',
];

async function handleMonitorEvent(tauriEvent) {
  try {
    const payload = tauriEvent.payload;
    if (!payload) return;

    const serverId = payload.server_id ?? null;
    if (serverId !== activeServerId) return;

    const event = payload.event || payload;
    if (!event.event_type) return;

    sseConnected = true;
    if (RELEVANT_EVENT_TYPES.includes(event.event_type)) {
      await refresh();
    }
  } catch (e) {
    console.error('[OpenCode Pets] handleMonitorEvent 失败:', e);
  }
}

async function subscribeSSE() {
  try {
    await safeInvoke('monitor_subscribe_events', { serverId: activeServerId });
    sseConnected = true;
    uiLog('INFO', `SSE 订阅启动成功 (server_id=${activeServerId ?? 'auto'})`);
  } catch (e) {
    sseConnected = false;
    console.error('[OpenCode Pets] monitor_subscribe_events 失败，降级轮询:', e);
    uiLog('ERROR', `monitor_subscribe_events 失败: ${e}`);
  }
}

// 设置保存后：重新读取当前服务器、刷新状态、重新订阅 SSE
async function handleConfigChanged() {
  await loadActiveServerId();
  await refresh();
  await subscribeSSE();
}

// ---------- 宠物交互 ----------

// 左键按住拖动窗口；同时给出“被戳了一下”的反馈
petEl.addEventListener('mousedown', (e) => {
  if (e.button !== 0) return;
  petEl.classList.add('poked');
  setTimeout(() => petEl.classList.remove('poked'), 180);
  safeInvoke('pet_start_dragging').catch((err) => {
    console.error('[OpenCode Pets] 拖动失败:', err);
  });
});

// 右键在点击位置弹出菜单（设置 / 日志 / 刷新 / 打开 OpenCode / 隐藏 / 退出）
document.addEventListener('contextmenu', (e) => {
  e.preventDefault();
  hideBubble();
  safeInvoke('pet_show_context_menu', {
    clientX: e.clientX,
    clientY: e.clientY,
    dpr: window.devicePixelRatio || 1,
  }).catch((err) => {
    console.error('[OpenCode Pets] 弹出菜单失败:', err);
    uiLog('ERROR', `pet_show_context_menu 失败: ${err}`);
  });
});

// 滚轮不做任何界面变化，避免透明窗口出现滚动
document.addEventListener('wheel', (e) => e.preventDefault(), { passive: false });

// ---------- 初始化 ----------

async function init() {
  uiLog('INFO', `宠物前端初始化，__TAURI__=${window.__TAURI__ ? '已注入' : '缺失'}`);

  if (!invoke) {
    applyBehavior('disconnected', null);
    return;
  }

  // 先注册事件监听，避免启动阶段漏掉 SSE 推送
  try {
    await listen('monitor-event', handleMonitorEvent);
    await listen('pet-notice', (event) => {
      const message = event.payload?.message;
      if (message) showBubble(message);
    });
    await listen('pet-refresh', () => {
      refresh();
    });
    await listen('config-changed', () => {
      handleConfigChanged();
    });
  } catch (e) {
    console.error('[OpenCode Pets] listen 注册失败:', e);
    uiLog('ERROR', `listen 注册失败: ${e}`);
  }

  await loadActiveServerId();
  await refresh();
  await subscribeSSE();
  startPoll();

  window.addEventListener('beforeunload', () => {
    if (pollTimer) clearInterval(pollTimer);
  });
}

init();
