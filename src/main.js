// OpenCode Pets 悬浮宠物前端入口
// 窗口透明无边框，常驻显示的只有宠物本体；右键弹出原生菜单。

import { getTauriAPI } from './tauri.js';
import { BUILTIN_SKIN, BUILTIN_SKIN_ID, skinImageForState } from './skins.js';
import { WebmPlayer } from './webm-player.js';

const { invoke, listen } = getTauriAPI();

const petEl = document.getElementById('pet');
const statusSlotEl = document.querySelector('.status-slot');
const statusBubbleEl = document.getElementById('status-bubble');
const petBubbleEl = document.getElementById('pet-bubble');
const hoverSlotEl = document.getElementById('hover-slot');
const hoverCardEl = document.getElementById('hover-card');
const hoverCardTitleEl = document.getElementById('hover-card-title');
const hoverCardMetaEl = document.getElementById('hover-card-meta');
const hoverCardDeviceEl = document.getElementById('hover-card-device');
const petCanvasEl = document.getElementById('pet-canvas');
const petImageEl = document.getElementById('pet-image');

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
let currentBehavior = 'disconnected';
let activeSkin = BUILTIN_SKIN;
// 内置 WebM 播放：WASM 解码绘制到 canvas；失败时降级到 GIF 动画
let webmFailed = false;
let webmSource = '';
let animTickActive = false;
let webmPlayer = null;
if (petCanvasEl) {
  try {
    webmPlayer = new WebmPlayer({
      canvas: petCanvasEl,
      onError: (error) => handleWebmError(error),
    });
  } catch (e) {
    console.error('[OpenCode Pets] 初始化 WebM 播放器失败:', e);
  }
}
// 宠物显示配置：大小缩放、气泡/悬停弹窗字号与开关（字号不随宠物缩放）
let petDisplay = {
  scale: 1,
  showBubble: true,
  showHover: true,
  bubbleFontSize: 12,
  hoverFontSize: 12,
};
let hoverVisible = false;

// 互斥大状态：立绘动作完全由内置 WebM/GIF 动画表达，状态颜色只用于上方气泡边缘
const BEHAVIORS = {
  disconnected: { text: '找不到 OpenCode' },
  error: { text: '出错了！' },
  busy: { text: '好忙呀…' },
  tool: { text: '调用工具中' },
  waiting: { text: '等你回复' },
  working: { text: '工作中' },
  idle: { text: '空闲' },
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

// 当前任务的单行状态文案：优先显示代表性会话标题，没有具体会话时回退到状态短语
function shortenText(text, max = 24) {
  const points = Array.from(String(text || '').trim());
  return points.length > max ? `${points.slice(0, max).join('')}…` : points.join('');
}

function conversationTitleWithStatus(state, statuses) {
  const list = state?.conversations || [];
  for (const status of statuses) {
    const match = list.find((c) => c && c.status === status && c.title);
    if (match) return shortenText(match.title);
  }
  return '';
}

function statusBubbleText(behavior, state) {
  if (behavior === 'disconnected' || !state || !state.connected) return '未连接 OpenCode';
  const active = state.active_conversations || 0;
  switch (behavior) {
    case 'error': {
      const title = conversationTitleWithStatus(state, ['error']);
      return title ? `任务出错：${title}` : '任务出错了';
    }
    case 'busy':
      return `忙碌中 · ${active} 个任务同时进行`;
    case 'tool': {
      const title = conversationTitleWithStatus(state, ['tool_calling']);
      return title ? `调用工具：${title}` : '调用工具中';
    }
    case 'waiting': {
      const title = conversationTitleWithStatus(state, ['waiting_input']);
      return title ? `等你回复：${title}` : '等你回复';
    }
    case 'working': {
      const title = conversationTitleWithStatus(state, ['running', 'tool_calling', 'waiting_input', 'error']);
      return title ? `工作中：${title}` : '工作中';
    }
    default:
      return state.total_conversations
        ? `空闲中 · 共 ${state.total_conversations} 个会话`
        : '空闲中';
  }
}

function normalizeFontSize(value, fallback = 12) {
  const size = Number(value);
  if (!Number.isFinite(size)) return fallback;
  return Math.round(Math.min(28, Math.max(8, size)));
}

// 应用宠物显示配置：宠物缩放与气泡/弹窗字号分别通过 CSS 变量生效；窗口高度由后端按同套公式调整
function applyPetDisplay(cfg) {
  const rawScale = Number(cfg?.pet_scale);
  const scale = Number.isFinite(rawScale) ? Math.min(2, Math.max(0.5, rawScale)) : 1;
  petDisplay = {
    scale,
    showBubble: cfg?.pet_show_bubble !== false,
    showHover: cfg?.pet_show_hover !== false,
    bubbleFontSize: normalizeFontSize(cfg?.pet_bubble_font_size),
    hoverFontSize: normalizeFontSize(cfg?.pet_hover_font_size),
  };
  document.documentElement.style.setProperty('--pet-scale', String(scale));
  document.documentElement.style.setProperty('--bubble-font-size', `${petDisplay.bubbleFontSize}px`);
  document.documentElement.style.setProperty('--hover-font-size', `${petDisplay.hoverFontSize}px`);
  if (statusSlotEl) statusSlotEl.hidden = !petDisplay.showBubble;
  if (hoverSlotEl) hoverSlotEl.hidden = !petDisplay.showHover;
  if (!petDisplay.showHover) setHoverVisible(false);
}

// ---------- 宠物显示与状态 ----------

// 开关后端的动画时钟（pet-anim-tick 事件）。只在播放内置 WebM 时打开，避免无谓唤醒。
function setAnimTickActive(active) {
  const next = Boolean(active) && Boolean(invoke);
  if (animTickActive === next) return;
  animTickActive = next;
  Promise.resolve(invoke('pet_anim_set_active', { active: next })).catch((e) => {
    console.error('[OpenCode Pets] 切换动画时钟失败:', e);
  });
}

// WebM 加载或解码失败：整个内置形象降级为 GIF 动画，避免宠物消失或停在半截画面。
function handleWebmError(error) {
  if (!activeSkin?.builtin || webmFailed) return;
  webmFailed = true;
  webmSource = '';
  if (webmPlayer) webmPlayer.stop();
  setAnimTickActive(false);
  updateSkinMedia(currentBehavior);
  uiLog(
    'WARN',
    `内置形象 WebM 解码失败，已切换到 GIF 动画回退: ${error?.message || error}`,
  );
}

// 按固定状态机为当前形象切换素材：内置形象用内置 WASM 解码播放对应状态的 WebM，
// 解码不可用时退回 GIF 动画；自定义形象显示对应状态的图片（缺失时回退到空闲或任意已上传图片）。
function updateSkinMedia(behavior) {
  const state = BEHAVIORS[behavior] ? behavior : 'idle';
  if (activeSkin?.builtin) {
    if (!webmPlayer || webmFailed) {
      const fallbackGifs = activeSkin.fallbackGifs || BUILTIN_SKIN.fallbackGifs;
      const src =
        fallbackGifs[state] || fallbackGifs.idle || './assets/deepseek.webp';
      if (webmPlayer) webmPlayer.stop();
      webmSource = '';
      setAnimTickActive(false);
      petCanvasEl.hidden = true;
      petImageEl.hidden = false;
      if (petImageEl.getAttribute('src') !== src) {
        petImageEl.src = src;
      }
      return;
    }
    const assets = activeSkin.assets || BUILTIN_SKIN.assets;
    const src = assets[state] || assets.idle;
    petImageEl.hidden = true;
    petCanvasEl.hidden = false;
    setAnimTickActive(true);
    if (webmSource === src) return;
    webmSource = src;
    webmPlayer
      .play(src)
      .then(() => {
        if (webmSource === src) {
          uiLog('INFO', `内置形象 WebM 播放已启用（WASM 解码）: ${state}`);
        }
      })
      .catch((error) => {
        if (webmSource !== src) return;
        handleWebmError(error);
      });
    return;
  }

  if (webmPlayer) webmPlayer.stop();
  webmSource = '';
  setAnimTickActive(false);
  petCanvasEl.hidden = true;
  petImageEl.hidden = false;
  const src = skinImageForState(activeSkin, state) || './assets/deepseek.webp';
  if (petImageEl.getAttribute('src') !== src) {
    petImageEl.src = src;
  }
}

async function loadPetSkin() {
  try {
    const [cfg, customSkins] = await Promise.all([
      safeInvoke('monitor_get_config'),
      safeInvoke('pet_get_custom_skins'),
    ]);
    const skinId = cfg?.pet_skin_id || BUILTIN_SKIN_ID;
    let nextSkin = BUILTIN_SKIN;
    if (skinId !== BUILTIN_SKIN_ID && Array.isArray(customSkins)) {
      const custom = customSkins.find((skin) => skin && skin.id === skinId);
      if (custom && custom.images) {
        nextSkin = {
          ...custom,
          builtin: false,
          description: '自定义形象',
        };
      }
    }
    applyPetDisplay(cfg);
    activeSkin = nextSkin;
    webmFailed = false;
    webmSource = '';
    if (webmPlayer) webmPlayer.stop();
    petEl.classList.toggle('skin-builtin', Boolean(activeSkin.builtin));
    petEl.classList.toggle('skin-custom', !activeSkin.builtin);
    updateSkinMedia(currentBehavior);
    uiLog('INFO', `已加载宠物形象: ${activeSkin.name || activeSkin.id}`);
  } catch (e) {
    console.error('[OpenCode Pets] 加载宠物形象失败:', e);
    activeSkin = BUILTIN_SKIN;
    petEl.classList.add('skin-builtin');
    petEl.classList.remove('skin-custom');
    updateSkinMedia(currentBehavior);
  }
}

function applyBehavior(behavior, state) {
  const info = BEHAVIORS[behavior] || BEHAVIORS.idle;
  currentBehavior = BEHAVIORS[behavior] ? behavior : 'idle';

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
  updateSkinMedia(currentBehavior);

  // 正上方常驻的单行状态气泡
  if (statusBubbleEl) {
    statusBubbleEl.textContent = statusBubbleText(currentBehavior, state);
    statusBubbleEl.dataset.behavior = currentBehavior;
  }

  // 正下方悬停弹窗内容（不再使用原生 title，避免出现位置不固定的系统提示）
  if (hoverCardTitleEl) hoverCardTitleEl.textContent = info.text;
  if (hoverCardMetaEl) {
    hoverCardMetaEl.textContent = state && state.connected
      ? `活跃 ${state.active_conversations || 0} / 共 ${state.total_conversations || 0}`
      : '右键 → 设置 可配置服务器';
  }
  if (hoverCardDeviceEl) {
    const deviceText = state && state.connected ? state.device_name || '' : '';
    hoverCardDeviceEl.textContent = deviceText;
    hoverCardDeviceEl.hidden = !deviceText;
  }
}

// 鼠标移到宠物上时，信息弹窗固定在宠物正下方显示（不跟随光标），同时让窗口临时增高以容纳弹窗
function setHoverVisible(show) {
  if (!hoverCardEl) return;
  const visible = Boolean(show) && petDisplay.showHover;
  hoverCardEl.classList.toggle('show', visible);
  hoverCardEl.setAttribute('aria-hidden', visible ? 'false' : 'true');
  if (hoverVisible === visible) return;
  hoverVisible = visible;
  if (invoke) {
    Promise.resolve(invoke('pet_hover_set_visible', { visible })).catch((err) => {
      console.error('[OpenCode Pets] 调整悬停弹窗窗口高度失败:', err);
    });
  }
}

function showBubble(message) {
  if (!message || !petBubbleEl) return;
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
  if (petBubbleEl) petBubbleEl.classList.remove('show');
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

// 设置保存后：重新读取当前服务器与宠物形象、刷新状态、重新订阅 SSE
async function handleConfigChanged() {
  await loadActiveServerId();
  await loadPetSkin();
  await refresh();
  await subscribeSSE();
}

// ---------- 宠物交互 ----------

// 悬停显示/隐藏正下方的信息弹窗
petEl.addEventListener('mouseenter', () => setHoverVisible(true));
petEl.addEventListener('mouseleave', () => setHoverVisible(false));

// 左键：拖动超过阈值才开始移动窗口，避免干扰双击打开 OpenCode；双击宠物打开 OpenCode
let pointerDown = null;

petEl.addEventListener('mousedown', (e) => {
  if (e.button !== 0) return;
  pointerDown = { x: e.screenX, y: e.screenY, dragging: false };
  petEl.classList.add('poked');
});

window.addEventListener('mousemove', (e) => {
  if (!pointerDown || pointerDown.dragging) return;
  if ((e.buttons & 1) === 0) {
    pointerDown = null;
    petEl.classList.remove('poked');
    return;
  }
  if (Math.hypot(e.screenX - pointerDown.x, e.screenY - pointerDown.y) < 4) return;
  pointerDown.dragging = true;
  petEl.classList.remove('poked');
  safeInvoke('pet_start_dragging').catch((err) => {
    console.error('[OpenCode Pets] 拖动失败:', err);
  });
});

window.addEventListener('mouseup', () => {
  pointerDown = null;
  petEl.classList.remove('poked');
});

petEl.addEventListener('dblclick', () => {
  safeInvoke('pet_open_opencode').catch((err) => {
    console.error('[OpenCode Pets] 双击打开 OpenCode 失败:', err);
    uiLog('ERROR', `双击打开 OpenCode 失败: ${err}`);
    showBubble('打开 OpenCode 失败，请检查设置');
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
    // 后端的动画时钟：每次 tick 按时间戳选帧并绘制（不依赖页面定时器/rAF）
    await listen('pet-anim-tick', () => {
      if (webmPlayer) webmPlayer.tick();
    });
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
    await listen('skins-changed', () => {
      loadPetSkin();
    });
    await listen('topmost-changed', (event) => {
      uiLog(
        'INFO',
        `菜单切换窗口置顶: ${event.payload?.always_on_top ? '开启' : '关闭'}`,
      );
    });
  } catch (e) {
    console.error('[OpenCode Pets] listen 注册失败:', e);
    uiLog('ERROR', `listen 注册失败: ${e}`);
  }

  await loadActiveServerId();
  await loadPetSkin();
  await refresh();
  await subscribeSSE();
  startPoll();

  window.addEventListener('beforeunload', () => {
    if (pollTimer) clearInterval(pollTimer);
    if (webmPlayer) webmPlayer.stop();
    setAnimTickActive(false);
  });
}

init();
