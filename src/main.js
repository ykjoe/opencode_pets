// Tauri v2 前端入口
// 支持多种可能的 __TAURI__ 注入路径（兼容不同版本/配置）

function getTauriAPI() {
  const tauri = window.__TAURI__;
  if (!tauri) {
    console.error('[OpenCode Pets] window.__TAURI__ 未定义 - Tauri IPC 未注入');
    return { invoke: null, listen: null };
  }

  // 记录完整结构用于调试
  console.log('[OpenCode Pets] __TAURI__ 结构:', Object.keys(tauri));
  if (tauri.core) console.log('[OpenCode Pets] __TAURI__.core:', Object.keys(tauri.core));
  if (tauri.event) console.log('[OpenCode Pets] __TAURI__.event:', Object.keys(tauri.event));

  // Tauri v2 标准路径
  const invoke = tauri.core?.invoke;
  const listen = tauri.event?.listen;

  // 兼容旧版/非标准路径
  const altInvoke = tauri.invoke || tauri.core?.tauri?.invoke;
  const altListen = tauri.listen || tauri.event?.tauri?.listen;

  return {
    invoke: invoke || altInvoke || null,
    listen: listen || altListen || null,
  };
}

const { invoke, listen } = getTauriAPI();

if (!invoke) {
  console.error('[OpenCode Pets] invoke 未找到 - 检查 tauri.conf.json 的 security.csp 和 frontendDist');
}
if (!listen) {
  console.error('[OpenCode Pets] listen 未找到 - 检查 tauri.conf.json 的 security.csp 和 frontendDist');
}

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

async function safeInvoke(cmd, args) {
  if (!invoke) {
    throw new Error('invoke 不可用 - Tauri IPC 未注入');
  }
  try {
    return await invoke(cmd, args);
  } catch (e) {
    console.error(`[OpenCode Pets] invoke('${cmd}') 失败:`, e);
    throw e;
  }
}

async function safeListen(event, handler) {
  if (!listen) {
    throw new Error('listen 不可用 - Tauri IPC 未注入');
  }
  try {
    return await listen(event, handler);
  } catch (e) {
    console.error(`[OpenCode Pets] listen('${event}') 失败:`, e);
    throw e;
  }
}

async function update() {
  try {
    const state = await safeInvoke('monitor_init');
    console.log('[OpenCode Pets] monitor_init 成功:', state);
    statusEl.textContent = '已连接';
    statusEl.className = 'status-indicator connected';
    activeEl.textContent = state.active_conversations;
    totalEl.textContent = state.total_conversations;
    serverEl.textContent = state.server_url || '-';
    updatePet(state);
  } catch (e) {
    statusEl.textContent = '未连接';
    statusEl.className = 'status-indicator disconnected';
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

btnRefresh.addEventListener('click', update);

// 页面可见性监听：切回标签页时立即刷新一次
document.addEventListener('visibilitychange', () => {
  if (!document.hidden) {
    update();
  }
});

// 初始化
async function init() {
  console.log('[OpenCode Pets] 初始化开始');
  await update();

  // 启动 SSE 实时订阅（不用插件，官方 API）
  try {
    await safeInvoke('monitor_subscribe_events');
    sseConnected = true;
    statusEl.textContent = '实时连接';
    statusEl.className = 'status-indicator connected';
    console.log('[OpenCode Pets] SSE 订阅启动成功');
  } catch (e) {
    console.error('[OpenCode Pets] monitor_subscribe_events 失败，降级轮询:', e);
    sseConnected = false;
  }

  // 监听 Tauri 事件：来自 SSE 的实时推送
  try {
    const unlisten = await safeListen('monitor-event', handleMonitorEvent);
    console.log('[OpenCode Pets] 事件监听器已注册');

    // 页面卸载时取消监听
    window.addEventListener('beforeunload', () => {
      unlisten.then((fn) => fn && fn());
      stopPoll();
    });
  } catch (e) {
    console.error('[OpenCode Pets] 事件监听注册失败:', e);
  }

  // 启动轮询（SSE 降级）
  startPoll();
  console.log('[OpenCode Pets] 初始化完成');
}

init();
