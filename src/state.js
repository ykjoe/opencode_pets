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

function conversationWithActivity(state, activity) {
  return (state?.conversations || []).find((c) => c && c.activity === activity);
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

function conversationTitleWithStatus(state, statuses) {
  const list = state?.conversations || [];
  for (const status of statuses) {
    const match = list.find((c) => c && c.status === status && c.title);
    if (match) return shortenText(match.title);
  }
  return '';
}

export function statusBubbleText(behavior, state) {
  // 高优先级交互状态的气泡文案与 OpenCode 状态无关
  if (behavior === 'drag') return '被拖拽中';
  if (behavior === 'wave') return '点击回应';
  if (behavior === 'disconnected' || !state || !state.connected) return '未连接 OpenCode';
  const active = state.active_conversations || 0;
  switch (behavior) {
    case 'error': {
      const title = conversationTitleWithStatus(state, ['error']);
      return title ? `任务出错：${title}` : '任务出错了';
    }
    case 'coding':
    case 'terminal':
    case 'researching':
    case 'thinking': {
      const prefix = {
        coding: '写代码',
        terminal: '执行命令',
        researching: '查资料',
        thinking: '思考中',
      }[behavior];
      const match = conversationWithActivity(state, behavior);
      const title = match && match.title ? shortenText(match.title) : '';
      return title
        ? `${prefix}：${title}`
        : {
            coding: '写代码中',
            terminal: '执行命令中',
            researching: '查资料中',
            thinking: '思考中',
          }[behavior];
    }
    case 'tool': {
      const title = conversationTitleWithStatus(state, ['tool_calling']);
      return title ? `调用工具：${title}` : '调用工具中';
    }
    case 'waiting': {
      const title = conversationTitleWithStatus(state, ['waiting_input']);
      return title ? `等你回复：${title}` : '等你回复';
    }
    case 'working': {
      const title = conversationTitleWithStatus(state, [
        'running',
        'tool_calling',
        'waiting_input',
        'error',
      ]);
      return title ? `工作中：${title}` : '工作中';
    }
    default:
      return state.total_conversations
        ? `空闲中 · 共 ${state.total_conversations} 个会话`
        : '空闲中';
  }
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
