// 宠物形象定义：动作状态机固定为 12 个状态（9 个 OpenCode 原生状态 + 2 个高优先级交互状态 +
// 1 个客户端连接降级状态），内置 DeepSeek 形象与自定义形象共用同一套状态图片映射；
// 设置页状态卡片与状态机保持一一对应。名称后带 * 的是高优先级动作，触发后立刻打断当前动画。
// OpenCode v2 原生事件契约里的其余 hooks 只在设置页“Opencode hooks”中列出，不进入状态机。

export const BUILTIN_SKIN_ID = 'deepseek';

// 固定状态机列表（ID 与 main.js 中 behavior-* 类一一对应，顺序即设置页展示顺序）。
// hooks 仅用于设置页展示该动作对应的 OpenCode 原生事件来源，不参与运行时状态判断；
// nativeHook === false 的客户端交互 / 连接降级状态归入 CLIENT_RUNTIME_STATES，
// 其中 highPriority: true 的高优先级动作在设置页名称后展示 *。
export const SKIN_STATES = [
  {
    id: 'idle',
    label: '空闲',
    desc: '没有活跃对话，安静待机',
    hooks: [
      'session.status: idle',
      'session.idle',
      'session.execution.succeeded',
      'session.execution.interrupted',
    ],
  },
  {
    id: 'working',
    label: '工作中',
    desc: '有至少一个活跃对话正在处理（输出文本或执行结束后的过渡）',
    hooks: [
      'session.status: busy',
      'session.execution.started',
      'session.step.first-token',
      'session.step.streamed',
      'session.step.ended',
      'session.text.started',
      'session.text.delta',
      'session.text.ended',
      'session.tool.success',
      'session.shell.ended',
    ],
  },
  {
    id: 'thinking',
    label: '思考中',
    desc: '模型正在推理、规划下一步，或尚未产生首 token',
    hooks: [
      'session.step.started',
      'session.reasoning.started',
      'session.reasoning.delta',
      'session.reasoning.ended',
    ],
  },
  {
    id: 'coding',
    label: '写代码',
    desc: '正在编辑或写入代码文件（edit / write / patch 等工具）',
    hooks: ['session.tool.called: edit/write/patch'],
  },
  {
    id: 'terminal',
    label: '执行命令',
    desc: '正在运行终端 / Shell 命令或 shell 类工具',
    hooks: ['session.shell.started', 'session.tool.called: shell/bash/terminal'],
  },
  {
    id: 'researching',
    label: '查资料',
    desc: '正在读取文件、搜索或抓取资料（read / grep / glob / web 等工具）',
    hooks: ['session.tool.called: read/grep/glob/web'],
  },
  {
    id: 'tool',
    label: '调用工具中',
    desc: '有对话正在调用其他工具（具体工具名会优先分流到写代码 / 执行命令 / 查资料 / 等你回复）',
    hooks: [
      'session.tool.input.started',
      'session.tool.input.delta',
      'session.tool.input.ended',
      'session.tool.called: 其他工具',
      'session.tool.progress',
      'session.tool.durable',
    ],
  },
  {
    id: 'waiting',
    label: '等你回复',
    desc: '有对话正在等待用户输入（question / ask_user_question 工具）',
    hooks: ['session.tool.called: question/ask_user_question'],
  },
  {
    id: 'error',
    label: '出错了',
    desc: '任一对话执行或步骤失败，或最近 10 分钟内以错误结束',
    hooks: ['session.execution.failed', 'session.step.failed'],
  },
  {
    // 拖拽反馈是客户端交互行为，不是 OpenCode 原生 hook；高优先级，触发后打断当前动作，
    // 松开鼠标并完成一次动作后退出（拖拽期间动画循环播放）。
    id: 'drag',
    label: '悬空反馈',
    desc: '被鼠标拖拽时悬空挣扎；松开并完成一次动作后退出',
    nativeHook: false,
    highPriority: true,
    kind: 'interaction',
    hooks: [],
  },
  {
    // 点击回应同样是客户端交互行为；高优先级，打断当前动作并在完成一次动作后退出。
    id: 'wave',
    label: '点击回应',
    desc: '被点击时元气挥手回应；完成一次动作后退出',
    nativeHook: false,
    highPriority: true,
    kind: 'interaction',
    hooks: [],
  },
  {
    // 连接失败是客户端降级行为，不是 OpenCode 原生 hook；仍属于状态机，因此设置里保留对应图片槽位。
    id: 'disconnected',
    label: '找不到 OpenCode',
    desc: '无法连接或尚未连接服务器（客户端连接降级状态，不是 OpenCode 原生 hook）',
    nativeHook: false,
    hooks: [],
  },
];

// 设置页“OpenCode 状态”分组：有原生事件来源的状态机状态，以及客户端交互 / 连接降级状态。
export const OPENCODE_MATCHED_STATES = SKIN_STATES.filter((state) => state.nativeHook !== false);
export const CLIENT_RUNTIME_STATES = SKIN_STATES.filter((state) => state.nativeHook === false);

// 内置形象使用的 dsh-pet 玩耍动画池（可在设置页“宠物形象 → 玩耍”中预览）。
// 这些是内置形象的表现素材，不参与 OpenCode 状态机，也不占用自定义形象的状态图片槽位。
export const SKIN_PLAY_ACTIONS = [
  {
    id: 'play-mofang',
    label: '原地专心玩魔方',
    desc: '空闲时安静地拧魔方',
    webm: './assets/skins/deepseek/play-mofang.webm',
    gif: './assets/skins/deepseek/play-mofang.gif',
  },
  {
    id: 'play-sanqiu',
    label: '三球抛接',
    desc: '抛接三个小球',
    webm: './assets/skins/deepseek/play-sanqiu.webm',
    gif: './assets/skins/deepseek/play-sanqiu.gif',
  },
  {
    id: 'play-wuziqi',
    label: '下五子棋',
    desc: '独自研究五子棋',
    webm: './assets/skins/deepseek/play-wuziqi.webm',
    gif: './assets/skins/deepseek/play-wuziqi.gif',
  },
  {
    id: 'play-lumao',
    label: '撸猫',
    desc: '摸摸身边的小猫',
    webm: './assets/skins/deepseek/play-lumao.webm',
    gif: './assets/skins/deepseek/play-lumao.gif',
  },
  {
    id: 'play-dangqiuqian',
    label: '荡秋千',
    desc: '悠闲地荡秋千',
    webm: './assets/skins/deepseek/play-dangqiuqian.webm',
    gif: './assets/skins/deepseek/play-dangqiuqian.gif',
  },
];

// 内置形象使用的 dsh-pet 动作动画池（可在设置页“宠物形象 → 动作”中预览）。
// 包含移动、转向、拖拽与点击回应等互动动作，同样不属于 OpenCode 状态机。
export const SKIN_ACTION_ANIMATIONS = [
  {
    id: 'action-pangxie',
    label: '螃蟹走路',
    desc: '横向移动动作',
    webm: './assets/skins/deepseek/action-pangxie.webm',
    gif: './assets/skins/deepseek/action-pangxie.gif',
  },
  {
    id: 'action-piaofu',
    label: '原地漂浮踏步',
    desc: '小范围漂浮移动动作',
    webm: './assets/skins/deepseek/action-piaofu.webm',
    gif: './assets/skins/deepseek/action-piaofu.gif',
  },
  {
    id: 'action-benpao',
    label: '原地左转奔跑',
    desc: '转身奔跑移动动作',
    webm: './assets/skins/deepseek/action-benpao.webm',
    gif: './assets/skins/deepseek/action-benpao.gif',
  },
  {
    id: 'action-dongzhang',
    label: '东张西望',
    desc: '转向时左右张望',
    webm: './assets/skins/deepseek/action-dongzhang.webm',
    gif: './assets/skins/deepseek/action-dongzhang.gif',
  },
  {
    // 高优先级交互动作：与状态机 drag / wave 状态共用同一套素材，设置页名称后带 *。
    id: 'action-drag',
    label: '被鼠标拖拽悬空反馈',
    desc: '被拖拽时悬空挣扎',
    highPriority: true,
    webm: './assets/skins/deepseek/action-drag.webm',
    gif: './assets/skins/deepseek/action-drag.gif',
  },
  {
    // 高优先级交互动作：与状态机 wave 状态共用同一套素材，设置页名称后带 *。
    id: 'action-wave',
    label: '点击回应-元气挥手',
    desc: '被点击时元气挥手回应',
    highPriority: true,
    webm: './assets/skins/deepseek/action-wave.webm',
    gif: './assets/skins/deepseek/action-wave.gif',
  },
];

// OpenCode v2 事件契约中当前没有合适动作可以匹配的状态。
// 它们只在设置页列出（其中部分事件会触发状态刷新），不改变固定动作状态机，也不允许为自定义形象上传图片。
export const OPENCODE_UNMAPPED_STATES = [
  {
    id: 'retry',
    label: '自动重试',
    desc: '模型请求失败后 OpenCode 正在自动重试',
    hooks: ['session.status: retry', 'session.retry.scheduled'],
  },
  {
    id: 'permission',
    label: '等待权限确认',
    desc: '工具请求用户授权或授权已回复（当前仅触发刷新，暂未匹配动作）',
    hooks: ['permission.asked', 'permission.replied'],
  },
  {
    id: 'form',
    label: '等待填写表单',
    desc: 'OpenCode 创建、回复或取消交互表单（当前仅触发刷新，暂未匹配动作）',
    hooks: ['form.created', 'form.replied', 'form.cancelled'],
  },
  {
    id: 'compaction',
    label: '压缩上下文',
    desc: '会话正在压缩上下文（started / delta / ended）',
    hooks: ['session.compaction.started', 'session.compaction.delta', 'session.compaction.ended'],
  },
  {
    id: 'compaction_failed',
    label: '上下文压缩失败',
    desc: '会话上下文压缩失败；单次压缩失败不等同于整个任务失败',
    hooks: ['session.compaction.failed'],
  },
  {
    id: 'tool_failed',
    label: '工具调用失败',
    desc: '单个工具调用失败；模型可能继续处理，不等同于任务出错',
    hooks: ['session.tool.failed'],
  },
  {
    id: 'inbox',
    label: '消息队列变化',
    desc: '用户消息入队、投递、取消或投递方式变化',
    hooks: [
      'session.inbox.enqueued',
      'session.inbox.delivered',
      'session.inbox.delivery.changed',
      'session.inbox.cancelled',
    ],
  },
  {
    id: 'session_lifecycle',
    label: '会话生命周期',
    desc: '会话创建、删除、归档、恢复、分叉、移动、重命名或查看',
    hooks: [
      'session.created',
      'session.deleted',
      'session.archived',
      'session.unarchived',
      'session.forked',
      'session.moved',
      'session.renamed',
      'session.viewed',
    ],
  },
  {
    id: 'session_config',
    label: '会话配置更新',
    desc: '会话的 Agent、模型、技能、指令、权限、元数据、消息内容或合成消息更新',
    hooks: [
      'session.agent.selected',
      'session.model.selected',
      'session.skill.activated',
      'session.instructions.updated',
      'session.permissions',
      'session.metadata.updated',
      'session.message.content.updated',
      'session.synthetic',
    ],
  },
  {
    id: 'revert',
    label: '会话回退',
    desc: '会话回退已暂存、已提交或已清除',
    hooks: ['session.revert.staged', 'session.revert.committed', 'session.revert.cleared'],
  },
  {
    id: 'usage',
    label: '用量统计更新',
    desc: '会话 token / 费用用量记录或更新',
    hooks: ['session.usage.recorded', 'session.usage.updated'],
  },
  {
    id: 'server_connected',
    label: 'SSE 事件流已连接',
    desc: 'OpenCode 事件流建立或重连成功，仅触发一次状态刷新',
    hooks: ['server.connected'],
  },
  {
    id: 'workspace_config',
    label: '项目与配置更新',
    desc: 'Agent、命令、配置、模型/提供商、技能、插件、引用、项目、工作树、文件、VCS、Web 搜索、产物或安装更新',
    hooks: [
      'agent.updated',
      'artifact.updated',
      'command.updated',
      'config.updated',
      'filesystem.changed',
      'installation.updated',
      'installation.update-available',
      'model.updated',
      'models-dev.refreshed',
      'plugin.updated',
      'project.updated',
      'provider.updated',
      'reference.updated',
      'skill.updated',
      'vcs.branch.updated',
      'websearch.updated',
      'worktree.resolved',
      'worktree.updated',
    ],
  },
  {
    id: 'integration_credentials',
    label: '集成 / 凭据 / MCP 更新',
    desc: '集成、凭据切换以及 MCP 资源或连接状态变化',
    hooks: [
      'credential.switched',
      'credential.updated',
      'integration.updated',
      'mcp.resources.changed',
      'mcp.status.changed',
    ],
  },
  {
    id: 'terminal_processes',
    label: '终端 / PTY / Shell 进程',
    desc: '独立终端或持久化 PTY、Shell 进程的创建、更新与退出（不是会话内命令执行状态）',
    hooks: [
      'persistent-pty.added',
      'persistent-pty.removed',
      'persistent-pty.updated',
      'pty.created',
      'pty.deleted',
      'pty.exited',
      'pty.updated',
      'shell.created',
      'shell.deleted',
      'shell.exited',
    ],
  },
  {
    id: 'tui',
    label: 'TUI 界面事件',
    desc: '终端界面执行命令、追加提示、切换会话或显示提示消息',
    hooks: ['tui.command.execute', 'tui.prompt.append', 'tui.session.select', 'tui.toast.show'],
  },
  {
    id: 'experimental',
    label: '实验性功能事件',
    desc: '实验性的任务、MCP、推送与空间同步事件',
    hooks: [
      'experimental.job.updated',
      'experimental.mcp.event',
      'experimental.push.updated',
      'experimental.space.deleted',
      'experimental.space.resync',
      'experimental.space.updated',
    ],
  },
  {
    id: 'server_lifecycle',
    label: '服务运行日志 / 位置关闭',
    desc: '日志同步或位置关闭；不影响会话状态',
    hooks: ['log.synced', 'location.shutdown'],
  },
];

// 压缩同前缀（至少两级，如 session.reasoning.*）的连续事件，避免设置页状态卡片过长。
export function formatHookSummary(hooks) {
  const list = (Array.isArray(hooks) ? hooks : []).filter((hook) => typeof hook === 'string' && hook);
  const groups = new Map();
  for (const hook of list) {
    if (hook.includes(':') || hook.startsWith('/')) continue;
    const idx = hook.lastIndexOf('.');
    if (idx <= 0) continue;
    const prefix = hook.slice(0, idx);
    // 只合并至少两级的子域（如 session.tool.input），不把 session.created/deleted 合并成 session.*。
    if (prefix.split('.').length < 2) continue;
    if (!groups.has(prefix)) groups.set(prefix, []);
    groups.get(prefix).push(hook);
  }
  const collapsed = new Map();
  for (const [prefix, items] of groups) {
    if (items.length >= 3) collapsed.set(prefix, `${prefix}.*`);
  }
  const seen = new Set();
  const out = [];
  for (const hook of list) {
    const idx = hook.lastIndexOf('.');
    const prefix = idx > 0 ? hook.slice(0, idx) : '';
    if (!hook.includes(':') && !hook.startsWith('/') && collapsed.has(prefix)) {
      if (seen.has(prefix)) continue;
      seen.add(prefix);
      out.push(collapsed.get(prefix));
    } else {
      out.push(hook);
    }
  }
  return out.join(' · ');
}

// 内置 DeepSeek 形象（动画素材来自 dsh-pet，详见 assets/skins/deepseek/NOTICE.txt）
export const BUILTIN_SKIN = {
  id: BUILTIN_SKIN_ID,
  name: 'DeepSeek 大肥鱼',
  builtin: true,
  description: '内置形象，使用 dsh-pet 的 DeepSeek 透明动画，按状态播放不同动作',
  preview: './assets/skins/deepseek/preview.png',
  assets: {
    idle: './assets/skins/deepseek/idle.webm',
    // “工作中”使用忙碌点按动画（原 busy 素材已改名为 working）。
    working: './assets/skins/deepseek/working.webm',
    thinking: './assets/skins/deepseek/thinking.webm',
    coding: './assets/skins/deepseek/coding.webm',
    terminal: './assets/skins/deepseek/terminal.webm',
    researching: './assets/skins/deepseek/researching.webm',
    tool: './assets/skins/deepseek/tool.webm',
    waiting: './assets/skins/deepseek/waiting.webm',
    error: './assets/skins/deepseek/error.webm',
    // 高优先级交互状态与“动作”目录共用 dsh-pet 素材
    drag: './assets/skins/deepseek/action-drag.webm',
    wave: './assets/skins/deepseek/action-wave.webm',
    disconnected: './assets/skins/deepseek/disconnected.webm',
  },
  // WebM 无法播放时的 GIF 动画回退（例如部分 Linux WebKitGTK 环境缺少 VP9 解码器）
  fallbackGifs: {
    idle: './assets/skins/deepseek/idle.gif',
    working: './assets/skins/deepseek/working.gif',
    thinking: './assets/skins/deepseek/thinking.gif',
    coding: './assets/skins/deepseek/coding.gif',
    terminal: './assets/skins/deepseek/terminal.gif',
    researching: './assets/skins/deepseek/researching.gif',
    tool: './assets/skins/deepseek/tool.gif',
    waiting: './assets/skins/deepseek/waiting.gif',
    error: './assets/skins/deepseek/error.gif',
    drag: './assets/skins/deepseek/action-drag.gif',
    wave: './assets/skins/deepseek/action-wave.gif',
    disconnected: './assets/skins/deepseek/disconnected.gif',
  },
};

// 校验图片 data URL：仅接受本地内嵌的 PNG/JPEG/WebP/GIF base64 数据，拒绝外链与 SVG。
export function isSafeSkinImageDataUrl(value) {
  if (typeof value !== 'string') return false;
  const match = /^data:image\/(png|jpeg|jpg|webp|gif);base64,([A-Za-z0-9+/=]+)$/i.exec(value);
  return Boolean(match && match[2].length > 0 && match[2].length <= 8 * 1024 * 1024);
}

// 自定义形象某个状态要显示的图片：优先精确状态，其次空闲，再退回任意一张已上传图片。
export function skinImageForState(skin, state) {
  if (!skin || skin.builtin) return '';
  const images = skin.images || {};
  const valid = (value) => (isSafeSkinImageDataUrl(value) ? value : '');
  if (valid(images[state])) return images[state];
  if (valid(images.idle)) return images.idle;
  for (const { id } of SKIN_STATES) {
    if (valid(images[id])) return images[id];
  }
  return '';
}

export function customSkinPreview(skin) {
  return skinImageForState(skin, 'idle') || './assets/deepseek.webp';
}
