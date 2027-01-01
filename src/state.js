// 纯状态逻辑：从 OpenCode 状态推导宠物行为与气泡文案，并提供可测试的刷新调度器。
// 这里不依赖 DOM / Tauri，方便用 node --test 直接覆盖状态机与并发刷新顺序。

// 互斥大状态：立绘动作完全由内置 WebM/GIF 动画表达，状态颜色只用于上方气泡边缘。
// drag / wave 是客户端高优先级交互状态（拖拽 / 点击回应），不属于 OpenCode 原生 hook，
// 但同样参与互斥状态机：触发后立刻打断当前动作，并按各自退出条件恢复 OpenCode 状态。
export const BEHAVIORS = {
  disconnected: { text: '找不到 OpenCode' },
  error: { text: '出错了！' },
  drag: { text: '被拖拽中' },
  wave: { text: '点击回应' },
  coding: { text: '写代码中' },
  terminal: { text: '执行命令中' },
  researching: { text: '查资料中' },
  thinking: { text: '思考中' },
  tool: { text: '调用工具中' },
  waiting: { text: '等你回复' },
  working: { text: '工作中' },
  idle: { text: '空闲' },
};

// 活跃会话的细分动作优先级：具体工具动作优先于纯思考，多个会话同时活跃时取最能说明当前工作的那个
export const ACTIVITY_PRIORITY = ['coding', 'terminal', 'researching', 'thinking'];

// 高优先级交互状态优先级：drag > wave，二者都优先于全部 OpenCode 状态；
// 拖拽进行中可以打断点击回应，反向不行（拖拽时无法点击）。
export const INTERACTION_PRIORITY = ['drag', 'wave'];

function isInteraction(value) {
  return typeof value === 'string' && INTERACTION_PRIORITY.includes(value);
}

// 正在进行（非空闲）的会话状态：与后端 MonitorState::compute_active 保持一致。
const ACTIVE_STATUSES = ['error', 'tool_calling', 'waiting_input', 'running'];

function isActiveConversation(conversation) {
  return Boolean(conversation) && ACTIVE_STATUSES.includes(conversation.status);
}

// 当前进行中的代表会话：优先匹配当前行为对应的会话，让顶部标题与底部模型保持一致；
// 没有活跃行为（空闲 / 仅会话列表）时返回 null。
export function currentConversation(state, behavior = null) {
  if (!state?.connected || behavior === 'idle' || behavior === 'disconnected') return null;
  const list = state.conversations || [];
  const pick = (predicate) => list.find((c) => c && predicate(c)) || null;

  if (behavior === 'error') return pick((c) => c.status === 'error');
  if (ACTIVITY_PRIORITY.includes(behavior)) return pick((c) => c.activity === behavior);
  if (behavior === 'tool') return pick((c) => c.status === 'tool_calling');
  if (behavior === 'waiting') return pick((c) => c.status === 'waiting_input');
  if (behavior === 'working') {
    return pick((c) => c.status === 'running') || pick(isActiveConversation);
  }

  // 空闲或交互状态：按状态机推导当前是否有进行中的会话
  const derived = behaviorForState(state);
  if (derived === 'idle' || derived === 'disconnected') return null;
  return currentConversation(state, derived);
}

// interaction：当前生效的高优先级交互状态（'drag' | 'wave' | null）。
// 传入有效交互状态时直接返回它（高优先级打断），否则按 OpenCode 状态推导。
export function behaviorForState(state, interaction = null) {
  if (isInteraction(interaction)) return interaction;
  if (!state || !state.connected) return 'disconnected';

  const conversations = state.conversations || [];
  const active = state.active_conversations || 0;

  if (conversations.some((c) => c && c.status === 'error')) return 'error';
  for (const activity of ACTIVITY_PRIORITY) {
    if (conversations.some((c) => c && c.activity === activity)) return activity;
  }
  if (conversations.some((c) => c && c.status === 'tool_calling')) return 'tool';
  if (conversations.some((c) => c && c.status === 'waiting_input')) return 'waiting';
  if (active >= 1) return 'working';
  return 'idle';
}

// 当前任务的单行状态文案：优先显示代表性会话标题，没有具体会话时回退到状态短语
export function shortenText(text, max = 24) {
  const points = Array.from(String(text || '').trim());
  return points.length > max ? `${points.slice(0, max).join('')}…` : points.join('');
}

// 顶部单行气泡：显示当前进行中的会话标题；无标题或空闲时回退为状态短语。
// 不再展示总会话数，避免顶部信息过长。
export function statusBubbleText(behavior, state) {
  // 高优先级交互状态的气泡文案与 OpenCode 状态无关
  if (behavior === 'drag') return '被拖拽中';
  if (behavior === 'wave') return '点击回应';
  if (behavior === 'disconnected' || !state || !state.connected) return '未连接 OpenCode';

  const current = currentConversation(state, behavior);
  const title = current?.title ? shortenText(String(current.title).trim()) : '';
  if (title) return title;

  switch (behavior) {
    case 'error':
      return '任务出错了';
    case 'coding':
      return '写代码中';
    case 'terminal':
      return '执行命令中';
    case 'researching':
      return '查资料中';
    case 'thinking':
      return '思考中';
    case 'tool':
      return '调用工具中';
    case 'waiting':
      return '等你回复';
    case 'working':
      return '工作中';
    default:
      return '空闲中';
  }
}

// 底部悬停弹窗三行文案：状态 + 活跃对话数 / 当前会话模型 / 设备名。
// 后两行直接展示模型与设备内容，不加“模型：”“设备：”等前缀标签。
export function hoverCardLines(behavior, state) {
  const connected = Boolean(state && state.connected);
  const label = BEHAVIORS[behavior]?.text || BEHAVIORS.idle.text;
  const active = connected ? state.active_conversations || 0 : 0;
  const current = connected ? currentConversation(state, behavior) : null;
  const model = current?.model ? String(current.model).trim() : '';
  const device = connected && state.device_name ? String(state.device_name).trim() : '';
  return {
    status: `${label} · 活跃 ${active}`,
    model: model || '—',
    device: device || '—',
  };
}

export function normalizeFontSize(value, fallback = 12) {
  const size = Number(value);
  if (!Number.isFinite(size)) return fallback;
  return Math.round(Math.min(28, Math.max(8, size)));
}

// 刷新调度器：同一时刻只执行一次 refresh，期间的多次触发合并为结束后的一次补刷；
// 每次执行带递增序号，invalidate() 可使在途请求结果失效（例如切换服务器后）。
// trailingDelayMs 给高频 SSE 事件留出合流窗口，避免事件风暴触发连续全量刷新。
export function createRefresher(run, { trailingDelayMs = 150 } = {}) {
  let inFlight = null;
  let queued = false;
  let seq = 0;

  function invalidate() {
    seq += 1;
  }

  function trigger() {
    if (inFlight) {
      queued = true;
      return inFlight;
    }
    inFlight = (async () => {
      try {
        do {
          queued = false;
          const token = ++seq;
          await run(() => token === seq);
          if (queued && trailingDelayMs > 0) {
            await new Promise((resolve) => setTimeout(resolve, trailingDelayMs));
          }
        } while (queued);
      } finally {
        inFlight = null;
      }
    })();
    return inFlight;
  }

  return { trigger, invalidate };
}
