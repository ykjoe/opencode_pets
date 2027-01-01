// OpenCode Pets 悬浮宠物前端入口
// 窗口透明无边框，常驻显示的只有宠物本体；右键弹出原生菜单。

import { getTauriAPI } from './tauri.js';
import {
  BUILTIN_SKIN,
  BUILTIN_SKIN_ID,
  SKIN_PLAY_ACTIONS,
  skinImageForState,
} from './skins.js';
import { WebmPlayer } from './webm-player.js';
import {
  BEHAVIORS,
  behaviorForState,
  createRefresher,
  hoverCardLines,
  normalizeFontSize,
  statusBubbleText,
} from './state.js';

const { invoke, listen } = getTauriAPI();

const petEl = document.getElementById('pet');
const statusSlotEl = document.querySelector('.status-slot');
const statusBubbleEl = document.getElementById('status-bubble');
const petBubbleEl = document.getElementById('pet-bubble');
const hoverSlotEl = document.getElementById('hover-slot');
const hoverCardEl = document.getElementById('hover-card');
const hoverCardStatusEl = document.getElementById('hover-card-status');
const hoverCardModelEl = document.getElementById('hover-card-model');
const hoverCardDeviceEl = document.getElementById('hover-card-device');
const petCanvasEl = document.getElementById('pet-canvas');
const petImageEl = document.getElementById('pet-image');

// 轮询间隔（毫秒），作为 SSE 的降级方案
const POLL_INTERVAL_MS = 5000;
// 提示气泡显示时长（毫秒）
const BUBBLE_DURATION_MS = 3200;
// 顶部任务标题气泡：每隔 60 秒短暂显示 5 秒，平时不常驻
const TOP_BUBBLE_INTERVAL_MS = 60_000;
const TOP_BUBBLE_SHOW_MS = 5_000;
// 原生合成器拖拽的兜底超时（毫秒）：个别 Wayland 合成器可能吞掉 pointerup，
// 超时后自动结束拖拽交互，避免宠物永久停在“被拖拽中”状态。
const NATIVE_DRAG_SAFETY_MS = 30000;

let pollTimer = null;
let bubbleTimer = null;
let topBubbleEnabled = null;
let topBubbleInterval = null;
let topBubbleHideTimer = null;
let topBubblePeriodicShowing = false;
let petPointerOver = false;
let lastError = null;
let activeServerId = null;
// baseBehavior 是 OpenCode 状态机的推导结果；currentBehavior 是叠加高优先级
// 交互（拖拽 / 点击回应）与空闲玩耍动画后实际显示的行为，两者可能不同。
let baseBehavior = 'disconnected';
let lastMonitorState = null;
let currentBehavior = 'disconnected';
let activeSkin = BUILTIN_SKIN;
let skinLoadSeq = 0;
const unlistenFns = [];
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

// ---------- 高优先级交互与空闲玩耍动画 ----------
// 拖拽 / 点击回应属于高优先级交互：触发后立刻打断当前动作，并按各自退出条件恢复。
// 玩耍动画在空闲超过配置间隔后随机播放一次，同样可以被交互打断。

// 内置 GIF 动画每段约 120 帧 × 80ms，作为 WebM 周期回调不可用时的固定周期
const GIF_CYCLE_MS = 9600;
// 自定义形象只有静态图片，“执行完一次动作”按固定展示时长近似
const STATIC_ACTION_MS = 2000;

// interaction: { kind: 'drag' | 'wave', cycles: number, released: boolean, timer: number|null }
let interaction = null;
// playAction: SKIN_PLAY_ACTIONS 条目 + { timer }（仅内置形象的空闲玩耍动画）
let playAction = null;
let idleSince = Date.now();
let idlePlayIntervalMs = 300_000;
let idlePlayIntervalId = null;
// 拖拽会话：{ pointerId, lastX, lastY, dpr, dragging, distance, totalDx, totalDy, busy }
let press = null;
// Wayland 原生拖拽进行中的会话（pointerup 可能晚于或绕过页面事件）
let activeNativeSession = null;
let suppressClick = false;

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

// ---------- 宠物显示配置 ----------

// 应用宠物显示配置：宠物缩放与气泡/弹窗字号分别通过 CSS 变量生效；窗口高度由后端按同套公式调整
function applyPetDisplay(cfg) {
  const rawScale = Number(cfg?.pet_scale);
  const scale = Number.isFinite(rawScale) ? Math.min(2, Math.max(0.5, rawScale)) : 1;
  const rawIdleSecs = Number(cfg?.pet_idle_play_secs);
  const idleSecs = Number.isFinite(rawIdleSecs) ? Math.min(3600, Math.max(10, rawIdleSecs)) : 300;
  idlePlayIntervalMs = idleSecs * 1000;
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
  syncTopBubbleSchedule(petDisplay.showBubble);
}

// 顶部标题气泡的周期展示：启动/开启时先显示 5 秒，此后每隔 60 秒再显示 5 秒，
// 其余时间隐藏，不占视觉注意力。
// 顶部气泡在“周期短暂显示中”或“鼠标悬停在宠物上”时可见。
function updateTopBubbleVisibility() {
  if (!statusBubbleEl) return;
  const visible = Boolean(petDisplay.showBubble) && (topBubblePeriodicShowing || petPointerOver);
  statusBubbleEl.classList.toggle('show', visible);
}

function hideTopBubble() {
  if (topBubbleHideTimer) {
    clearTimeout(topBubbleHideTimer);
    topBubbleHideTimer = null;
  }
  topBubblePeriodicShowing = false;
  updateTopBubbleVisibility();
}

function showTopBubbleTick() {
  if (!petDisplay.showBubble || !statusBubbleEl) return;
  topBubblePeriodicShowing = true;
  updateTopBubbleVisibility();
  if (topBubbleHideTimer) clearTimeout(topBubbleHideTimer);
  topBubbleHideTimer = setTimeout(() => {
    topBubbleHideTimer = null;
    topBubblePeriodicShowing = false;
    updateTopBubbleVisibility();
  }, TOP_BUBBLE_SHOW_MS);
}

function syncTopBubbleSchedule(enabled) {
  const next = Boolean(enabled);
  if (topBubbleEnabled === next) return;
  topBubbleEnabled = next;
  if (topBubbleInterval) {
    clearInterval(topBubbleInterval);
    topBubbleInterval = null;
  }
  if (!next) {
    hideTopBubble();
    return;
  }
  showTopBubbleTick();
  topBubbleInterval = setInterval(showTopBubbleTick, TOP_BUBBLE_INTERVAL_MS);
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
  // WebM 会话失效意味着周期回调不再触发：为进行中的高优先级动作 / 玩耍动画补上定时器兜底
  if (interaction) scheduleInteractionCycleTimer();
  if (playAction && !playAction.timer) {
    playAction.timer = setTimeout(() => endIdlePlay(), GIF_CYCLE_MS);
  }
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
    // 空闲超过设定间隔后的玩耍动画：仅内置形象支持，叠加在空闲状态之上（无交互时）
    const playOverride =
      state === 'idle' && playAction && !interaction
        ? SKIN_PLAY_ACTIONS.find((item) => item.id === playAction.id) || null
        : null;
    if (!webmPlayer || webmFailed) {
      const fallbackGifs = activeSkin.fallbackGifs || BUILTIN_SKIN.fallbackGifs;
      const src = playOverride
        ? playOverride.gif
        : fallbackGifs[state] || fallbackGifs.idle || './assets/deepseek.webp';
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
    const src = playOverride ? playOverride.webm : assets[state] || assets.idle;
    petImageEl.hidden = true;
    petCanvasEl.hidden = false;
    // 内置形象始终需要 tick 时钟：WebM 帧驱动与（GIF 回退时的）空闲玩耍计时都依赖它
    setAnimTickActive(true);
    const playOptions = {};
    if (playOverride) {
      // 玩耍动画只播放一遍，结束后回到空闲状态动画
      playOptions.loop = false;
      playOptions.onCycleEnd = () => endIdlePlay();
    } else if (interaction && interaction.kind === state) {
      // 高优先级动作：每轮播完回调一次，用于“执行完一次动作后退出”
      playOptions.loop = true;
      playOptions.onCycleEnd = () => markInteractionCycleDone();
    }
    const isNewSource = webmSource !== src;
    webmSource = src;
    webmPlayer
      .play(src, playOptions)
      .then(() => {
        if (isNewSource && webmSource === src) {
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
  const seq = ++skinLoadSeq;
  try {
    const [cfg, customSkins] = await Promise.all([
      safeInvoke('monitor_get_config'),
      safeInvoke('pet_get_custom_skins'),
    ]);
    if (seq !== skinLoadSeq) return;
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
    const skinChanged =
      Boolean(activeSkin?.builtin) !== Boolean(nextSkin?.builtin) ||
      activeSkin?.id !== nextSkin?.id;
    activeSkin = nextSkin;
    if (skinChanged) {
      // 仅当切换到另一套形象时才重置 WebM 失败记忆，避免每次保存设置都重新尝试并闪烁。
      webmFailed = false;
      webmSource = '';
      if (webmPlayer) webmPlayer.stop();
      // 切换形象时结束进行中的玩耍动画 / 高优先级动作，并重新计算空闲计时
      cancelPlayAction();
      if (interaction) {
        clearInteractionTimer();
        interaction = null;
      }
      idleSince = Date.now();
    }
    petEl.classList.toggle('skin-builtin', Boolean(activeSkin.builtin));
    petEl.classList.toggle('skin-custom', !activeSkin.builtin);
    updateSkinMedia(currentBehavior);
    uiLog('INFO', `已加载宠物形象: ${activeSkin.name || activeSkin.id}`);
  } catch (e) {
    if (seq !== skinLoadSeq) return;
    console.error('[OpenCode Pets] 加载宠物形象失败:', e);
    activeSkin = BUILTIN_SKIN;
    petEl.classList.add('skin-builtin');
    petEl.classList.remove('skin-custom');
    updateSkinMedia(currentBehavior);
  }
}

function applyBehavior(behavior, state) {
  const next = BEHAVIORS[behavior] ? behavior : 'idle';
  const idleEntered = next === 'idle' && baseBehavior !== 'idle';
  baseBehavior = next;
  lastMonitorState = state;
  // 离开空闲时取消玩耍动画；重新进入空闲时重新计时
  if (next !== 'idle') cancelPlayAction();
  if (idleEntered) idleSince = Date.now();
  renderPet();
}

// 按优先级渲染实际显示行为：拖拽 / 点击回应 > OpenCode 状态；
// 空闲玩耍动画不改状态机，只在空闲行为上叠加一次动画。
function renderPet() {
  const behavior = interaction ? interaction.kind : baseBehavior;
  currentBehavior = BEHAVIORS[behavior] ? behavior : 'idle';

  petEl.classList.remove(...Object.keys(BEHAVIORS).map((id) => `behavior-${id}`));
  petEl.classList.add(`behavior-${currentBehavior}`);
  updateSkinMedia(currentBehavior);

  // 正上方单行状态气泡（由周期定时器控制短暂显示，内容保持实时更新）
  if (statusBubbleEl) {
    statusBubbleEl.textContent = statusBubbleText(currentBehavior, lastMonitorState);
    statusBubbleEl.dataset.behavior = currentBehavior;
  }

  // 正下方悬停弹窗固定三行：状态 + 活跃对话数 / 当前会话模型 / 设备名
  const cardLines = hoverCardLines(currentBehavior, lastMonitorState);
  if (hoverCardStatusEl) hoverCardStatusEl.textContent = cardLines.status;
  if (hoverCardModelEl) hoverCardModelEl.textContent = cardLines.model;
  if (hoverCardDeviceEl) hoverCardDeviceEl.textContent = cardLines.device;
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

const refresher = createRefresher(async (isCurrent) => {
  const serverId = activeServerId;
  try {
    const state = await safeInvoke('monitor_init', { serverId });
    if (!isCurrent()) return;
    clearLastError();
    applyBehavior(behaviorForState(state), state);
  } catch (e) {
    if (!isCurrent()) return;
    const msg = e && e.message ? e.message : String(e);
    applyBehavior('disconnected', null);
    logErrorOnce(`monitor_init 失败: ${msg}`);
    console.error('[OpenCode Pets] monitor_init 失败:', e);
  }
});

function refresh() {
  return refresher.trigger();
}

async function loadActiveServerId() {
  try {
    const cfg = await safeInvoke('monitor_get_config');
    activeServerId = cfg?.active_server_id || null;
  } catch (e) {
    activeServerId = null;
    console.error('[OpenCode Pets] 读取配置失败:', e);
  }
  // 切换服务器后让在途的旧刷新结果失效
  refresher.invalidate();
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
  'session.status',
  'session.idle',
  'session.execution.started',
  'session.execution.succeeded',
  'session.execution.failed',
  'session.execution.interrupted',
  'session.step.started',
  'session.step.first-token',
  'session.step.ended',
  'session.step.failed',
  'session.reasoning.started',
  'session.reasoning.ended',
  'session.text.started',
  'session.text.ended',
  'session.tool.called',
  'session.tool.success',
  'session.tool.failed',
  'session.shell.started',
  'session.shell.ended',
  'session.compaction.started',
  'session.compaction.ended',
  'session.compaction.failed',
  'permission.asked',
  'permission.replied',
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

    if (RELEVANT_EVENT_TYPES.includes(event.event_type)) {
      await refresh();
    }
  } catch (e) {
    console.error('[OpenCode Pets] handleMonitorEvent 失败:', e);
  }
}

async function subscribeSSE() {
  try {
    await safeInvoke('monitor_unsubscribe_events');
    await safeInvoke('monitor_subscribe_events', { serverId: activeServerId });
    uiLog('INFO', `SSE 订阅启动成功 (server_id=${activeServerId ?? 'auto'})`);
  } catch (e) {
    console.error('[OpenCode Pets] 订阅 SSE 失败，降级轮询:', e);
    uiLog('ERROR', `订阅 SSE 失败: ${e}`);
  }
}

// 设置保存后：重新读取当前服务器与宠物形象、刷新状态、重新订阅 SSE
async function handleConfigChanged() {
  await loadActiveServerId();
  await loadPetSkin();
  await refresh();
  await subscribeSSE();
}

// ---------- 高优先级交互状态（拖拽 / 点击回应）与空闲玩耍动画 ----------

// WebM 周期回调是否可用：不可用（GIF 回退 / 自定义静态形象）时用页面定时器近似“一次动作”
function usesWebmCycle() {
  return Boolean(activeSkin?.builtin && webmPlayer && !webmFailed);
}

function interactionCycleMs() {
  return activeSkin?.builtin ? GIF_CYCLE_MS : STATIC_ACTION_MS;
}

function clearInteractionTimer() {
  if (interaction?.timer) {
    clearTimeout(interaction.timer);
    interaction.timer = null;
  }
}

// GIF 回退与自定义形象的周期兜底：每个周期触发一次“完成动作”回调
function scheduleInteractionCycleTimer() {
  clearInteractionTimer();
  if (usesWebmCycle() || !interaction) return;
  const ms = interactionCycleMs();
  const fire = () => {
    if (!interaction) return;
    interaction.timer = null;
    markInteractionCycleDone();
    if (interaction && !interaction.timer) {
      interaction.timer = setTimeout(fire, ms);
    }
  };
  interaction.timer = setTimeout(fire, ms);
}

// kind: 'drag' | 'wave'。drag 优先级高于 wave（拖拽可以打断进行中的点击回应）。
function beginInteraction(kind) {
  if (interaction?.kind === 'drag') return;
  if (interaction?.kind === kind) return;
  cancelPlayAction();
  clearInteractionTimer();
  interaction = {
    kind,
    cycles: 0,
    released: kind !== 'drag',
    timer: null,
  };
  scheduleInteractionCycleTimer();
  renderPet();
}

function markInteractionCycleDone() {
  if (!interaction) return;
  interaction.cycles += 1;
  maybeFinishInteraction();
}

// 拖拽松开：悬空反馈在“移动宠物位置”完成后才允许退出
function releaseInteraction(kind) {
  if (interaction?.kind !== kind) return;
  interaction.released = true;
  maybeFinishInteraction();
}

// 退出条件：点击回应完成一次动作；悬空反馈需要“松开并完成一次动作”
function maybeFinishInteraction() {
  if (!interaction) return;
  const done = interaction.kind === 'wave'
    ? interaction.cycles >= 1
    : interaction.released && interaction.cycles >= 1;
  if (!done) return;
  clearInteractionTimer();
  interaction = null;
  idleSince = Date.now();
  renderPet();
}

function cancelPlayAction() {
  if (!playAction) return;
  if (playAction.timer) clearTimeout(playAction.timer);
  playAction = null;
}

function endIdlePlay() {
  if (!playAction) return;
  cancelPlayAction();
  idleSince = Date.now();
  if (!interaction) renderPet();
}

// 空闲超过配置间隔后随机播放一个内置玩耍动画（只播放一遍）
function startIdlePlay() {
  if (!SKIN_PLAY_ACTIONS.length) return;
  const pick = SKIN_PLAY_ACTIONS[Math.floor(Math.random() * SKIN_PLAY_ACTIONS.length)];
  cancelPlayAction();
  playAction = { id: pick.id, webm: pick.webm, gif: pick.gif, timer: null };
  idleSince = Date.now();
  if (!usesWebmCycle()) {
    // GIF 回退：按固定周期结束本次玩耍动画
    playAction.timer = setTimeout(() => endIdlePlay(), GIF_CYCLE_MS);
  }
  renderPet();
}

// 由页面定时器与 pet-anim-tick 双路驱动，避免单一计时通道失效
function checkIdlePlay() {
  if (!activeSkin?.builtin || !SKIN_PLAY_ACTIONS.length) return;
  if (playAction || interaction) return;
  if (baseBehavior !== 'idle') return;
  if (Date.now() - idleSince < idlePlayIntervalMs) return;
  startIdlePlay();
}

// 鼠标移入宠物时同时显示顶部状态气泡与正下方悬停弹窗；移出后顶部气泡回到周期展示
petEl.addEventListener('mouseenter', () => {
  petPointerOver = true;
  setHoverVisible(true);
  updateTopBubbleVisibility();
});
petEl.addEventListener('mouseleave', () => {
  petPointerOver = false;
  setHoverVisible(false);
  updateTopBubbleVisibility();
});

// 左键交互：按下后指针移动超过阈值才进入拖拽，保证单击 / 双击仍然可靠。
// Wayland（含 WSLg）无法用 `set_position` 移动顶层窗口，改由后端 `pet_drag_begin`
// 启动合成器原生拖拽；其他平台继续用 Pointer Events + `set_position` 手动跟随，
// 拖拽结束后可准确收到 `pointerup` 并退出悬空反馈状态。
petEl.addEventListener('pointerdown', (e) => {
  if (e.button !== 0 || !e.isPrimary) return;
  if (activeNativeSession) endNativeDrag(activeNativeSession);
  suppressClick = false;
  press = {
    pointerId: e.pointerId,
    lastX: e.screenX,
    lastY: e.screenY,
    dpr: window.devicePixelRatio || 1,
    dragging: false,
    distance: 0,
    totalDx: 0,
    totalDy: 0,
    busy: false,
    ready: false,
    failed: false,
    ended: false,
    native: false,
    safetyTimer: null,
    beginPromise: null,
    pending: Promise.resolve(),
  };
  try {
    petEl.setPointerCapture(e.pointerId);
  } catch {
    // 捕获失败时退化为普通事件流，仍可拖动窗口内的宠物
  }
});

// 把累计位移发给后端（绝对目标位置 = 起点 + 累计位移），同一时刻最多一个 IPC 在途
function flushDragMove() {
  const session = press;
  if (!session?.dragging || !session.ready || session.busy || session.native || session.failed) {
    return;
  }
  const payload = { dx: session.totalDx, dy: session.totalDy, dpr: session.dpr };
  session.busy = true;
  session.pending = Promise.resolve(safeInvoke('pet_drag_move', payload))
    .catch((err) => {
      console.error('[OpenCode Pets] 拖动失败:', err);
    })
    .finally(() => {
      session.busy = false;
      // 同一次按压会话的后续位移在完成后补发；旧会话不干扰新的按压
      if (press === session) flushDragMove();
    });
}

// 结束 Wayland 原生拖拽会话：通知后端清理状态并恢复交互状态机。
function endNativeDrag(session) {
  if (!session || session.ended) return;
  session.ended = true;
  if (session.safetyTimer) {
    clearTimeout(session.safetyTimer);
    session.safetyTimer = null;
  }
  if (activeNativeSession === session) activeNativeSession = null;
  if (press === session) press = null;
  suppressClick = true;
  Promise.resolve(safeInvoke('pet_drag_end')).catch((err) => {
    console.error('[OpenCode Pets] 结束拖动失败:', err);
  });
  releaseInteraction('drag');
}

function finishPress(e) {
  if (!press || (e && e.pointerId !== undefined && e.pointerId !== press.pointerId)) return;
  const session = press;
  press = null;
  if (!session.dragging) return;
  suppressClick = true;
  // 拖拽结束：先等待开始命令落定，再按拖拽模式收尾（顺序避免竞态）
  Promise.resolve(session.beginPromise).then(() => {
    if (session.native) {
      endNativeDrag(session);
      return;
    }
    if (session.failed) {
      safeInvoke('pet_drag_end').catch(() => {});
      return;
    }
    return session.pending
      .then(() =>
        safeInvoke('pet_drag_move', {
          dx: session.totalDx,
          dy: session.totalDy,
          dpr: session.dpr,
        }),
      )
      .catch((err) => {
        console.error('[OpenCode Pets] 拖动失败:', err);
      })
      .then(() => safeInvoke('pet_drag_end'))
      .catch((err) => {
        console.error('[OpenCode Pets] 结束拖动失败:', err);
      });
  });
  releaseInteraction('drag');
}

petEl.addEventListener('pointermove', (e) => {
  if (!press || e.pointerId !== press.pointerId) return;
  if ((e.buttons & 1) === 0) {
    finishPress(e);
    return;
  }
  if (press.dragging && press.native) return;
  const dx = e.screenX - press.lastX;
  const dy = e.screenY - press.lastY;
  press.lastX = e.screenX;
  press.lastY = e.screenY;
  press.distance += Math.hypot(dx, dy);
  if (!press.dragging) {
    if (press.distance < 4) return;
    press.dragging = true;
    // 高优先级“悬空反馈”：立刻打断当前动作（含点击回应）
    beginInteraction('drag');
    const session = press;
    session.beginPromise = Promise.resolve(safeInvoke('pet_drag_begin'))
      .then((native) => {
        session.native = Boolean(native);
        session.ready = true;
        if (session.native) {
          activeNativeSession = session;
          session.safetyTimer = setTimeout(
            () => endNativeDrag(session),
            NATIVE_DRAG_SAFETY_MS,
          );
          // 开始命令返回前指针已经松开：立即收尾
          if (press !== session) endNativeDrag(session);
        } else if (press === session) {
          // 只有同一次按压仍在进行时才补发累计位移
          flushDragMove();
        }
      })
      .catch((err) => {
        session.failed = true;
        console.error('[OpenCode Pets] 开始拖动失败:', err);
        uiLog('ERROR', `开始拖动失败: ${err}`);
      });
  }
  press.totalDx += dx;
  press.totalDy += dy;
  flushDragMove();
});

petEl.addEventListener('pointerup', finishPress);
petEl.addEventListener('pointercancel', finishPress);
window.addEventListener('blur', () => {
  const session = press;
  if (!session) {
    if (activeNativeSession) endNativeDrag(activeNativeSession);
    return;
  }
  const wasDragging = session.dragging;
  press = null;
  if (!wasDragging) return;
  suppressClick = true;
  Promise.resolve(session.beginPromise).then(() => {
    if (session.native) {
      endNativeDrag(session);
      return;
    }
    if (session.failed) return;
    safeInvoke('pet_drag_end').catch(() => {});
  });
  releaseInteraction('drag');
});

// 单击宠物：高优先级“点击回应”；双击仍打开 OpenCode（dblclick 独立触发）
petEl.addEventListener('click', (e) => {
  if (e.button !== 0) return;
  if (suppressClick) {
    suppressClick = false;
    return;
  }
  beginInteraction('wave');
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
    unlistenFns.push(await listen('monitor-event', handleMonitorEvent));
    // 后端的动画时钟：每次 tick 按时间戳选帧并绘制（不依赖页面定时器/rAF）
    unlistenFns.push(
      await listen('pet-anim-tick', () => {
        if (webmPlayer) webmPlayer.tick();
        checkIdlePlay();
      }),
    );
    unlistenFns.push(
      await listen('pet-notice', (event) => {
        const message = event.payload?.message;
        if (message) showBubble(message);
      }),
    );
    unlistenFns.push(
      await listen('pet-refresh', () => {
        refresh();
      }),
    );
    unlistenFns.push(
      await listen('config-changed', () => {
        handleConfigChanged();
      }),
    );
    unlistenFns.push(
      await listen('skins-changed', () => {
        loadPetSkin();
      }),
    );
    unlistenFns.push(
      await listen('topmost-changed', (event) => {
        uiLog(
          'INFO',
          `菜单切换窗口置顶: ${event.payload?.always_on_top ? '开启' : '关闭'}`,
        );
      }),
    );
  } catch (e) {
    console.error('[OpenCode Pets] listen 注册失败:', e);
    uiLog('ERROR', `listen 注册失败: ${e}`);
  }

  await loadActiveServerId();
  await loadPetSkin();
  await refresh();
  await subscribeSSE();
  startPoll();
  // 空闲玩耍动画计时兜底（WebM tick 之外的第二通道）
  idlePlayIntervalId = setInterval(checkIdlePlay, 1000);

  window.addEventListener('beforeunload', () => {
    if (pollTimer) clearInterval(pollTimer);
    if (idlePlayIntervalId) clearInterval(idlePlayIntervalId);
    if (bubbleTimer) clearTimeout(bubbleTimer);
    cancelPlayAction();
    clearInteractionTimer();
    if (webmPlayer) webmPlayer.stop();
    setAnimTickActive(false);
    for (const unlisten of unlistenFns.splice(0)) {
      try {
        Promise.resolve(unlisten()).catch(() => {});
      } catch {
        // 忽略卸载阶段的事件注销错误
      }
    }
    if (invoke) {
      Promise.resolve(invoke('monitor_unsubscribe_events')).catch(() => {});
    }
  });
}

init();
