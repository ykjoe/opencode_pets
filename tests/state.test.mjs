import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  BEHAVIORS,
  behaviorForState,
  createRefresher,
  currentConversation,
  hoverCardLines,
  normalizeFontSize,
  statusBubbleText,
  shortenText,
} from '../src/state.js';
import { existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import {
  BUILTIN_SKIN,
  CLIENT_RUNTIME_STATES,
  OPENCODE_MATCHED_STATES,
  OPENCODE_UNMAPPED_STATES,
  SKIN_ACTION_ANIMATIONS,
  SKIN_PLAY_ACTIONS,
  SKIN_STATES,
  formatHookSummary,
  isSafeSkinImageDataUrl,
  skinImageForState,
} from '../src/skins.js';

const assetPath = (url) => fileURLToPath(new URL(`../src/${url.replace(/^\.\//, '')}`, import.meta.url));

const conv = (status, title = '') => ({ status, title });

test('behaviorForState handles disconnected and empty states', () => {
  assert.equal(behaviorForState(null), 'disconnected');
  assert.equal(behaviorForState({ connected: false }), 'disconnected');
  assert.equal(behaviorForState({ connected: true, conversations: [], active_conversations: 0 }), 'idle');
  assert.equal(behaviorForState({ connected: true }), 'idle');
});

test('behaviorForState enforces priority error > tool > waiting > working > idle', () => {
  const base = { connected: true };
  assert.equal(
    behaviorForState({
      ...base,
      active_conversations: 3,
      conversations: [conv('error'), conv('tool_calling'), conv('waiting_input')],
    }),
    'error',
  );
  // “忙碌”不是 OpenCode 原生状态，已从状态机删除；并发多个会话时按实际动作归类。
  assert.equal(
    behaviorForState({
      ...base,
      active_conversations: 3,
      conversations: [conv('tool_calling'), conv('waiting_input')],
    }),
    'tool',
  );
  assert.equal(
    behaviorForState({
      ...base,
      active_conversations: 1,
      conversations: [conv('tool_calling'), conv('waiting_input')],
    }),
    'tool',
  );
  assert.equal(
    behaviorForState({
      ...base,
      active_conversations: 1,
      conversations: [conv('waiting_input')],
    }),
    'waiting',
  );
  assert.equal(
    behaviorForState({ ...base, active_conversations: 1, conversations: [conv('running')] }),
    'working',
  );
  assert.equal(
    behaviorForState({ ...base, active_conversations: 0, conversations: [conv('unknown')] }),
    'idle',
  );
});

test('high-priority interactions override the OpenCode state machine (drag > wave)', () => {
  // 拖拽 / 点击回应是客户端高优先级交互：即使断连或任务出错也要立刻打断当前动作
  assert.equal(behaviorForState(null, 'drag'), 'drag');
  assert.equal(behaviorForState({ connected: false }, 'wave'), 'wave');
  assert.equal(
    behaviorForState({ connected: true, conversations: [conv('error')] }, 'wave'),
    'wave',
  );
  // drag > wave：拖拽可以打断进行中的点击回应
  assert.equal(behaviorForState({ connected: true }, 'drag'), 'drag');
  // 无效 / 未触发交互时不影响 OpenCode 状态推导
  assert.equal(behaviorForState({ connected: true }, 'poke'), 'idle');
  assert.equal(behaviorForState({ connected: true }, null), 'idle');
  assert.equal(behaviorForState({ connected: true }), 'idle');
});

test('statusBubbleText covers high-priority interaction states', () => {
  assert.equal(statusBubbleText('drag', null), '被拖拽中');
  assert.equal(statusBubbleText('wave', null), '点击回应');
});

test('behaviorForState selects finer activities with coding > terminal > researching > thinking', () => {
  const base = { connected: true, active_conversations: 1 };
  assert.equal(
    behaviorForState({
      ...base,
      conversations: [
        conv('running', 'a'),
        { status: 'running', activity: 'terminal' },
        { status: 'running', activity: 'coding' },
      ],
    }),
    'coding',
  );
  assert.equal(
    behaviorForState({
      ...base,
      conversations: [
        { status: 'running', activity: 'terminal' },
        { status: 'running', activity: 'researching' },
        { status: 'running', activity: 'thinking' },
      ],
    }),
    'terminal',
  );
  assert.equal(
    behaviorForState({
      ...base,
      conversations: [
        { status: 'running', activity: 'researching' },
        { status: 'running', activity: 'thinking' },
      ],
    }),
    'researching',
  );
  assert.equal(
    behaviorForState({
      ...base,
      conversations: [{ status: 'running', activity: 'thinking' }],
    }),
    'thinking',
  );
  // 错误优先于细分动作；细分动作优先于通用工具与等待（并发会话不再聚合为“忙碌”）。
  assert.equal(
    behaviorForState({
      connected: true,
      active_conversations: 3,
      conversations: [{ status: 'running', activity: 'coding' }],
    }),
    'coding',
  );
  assert.equal(
    behaviorForState({
      ...base,
      conversations: [
        { status: 'running', activity: 'coding' },
        conv('tool_calling'),
        conv('waiting_input'),
      ],
    }),
    'coding',
  );
});

test('statusBubbleText reflects fine activity titles and fallbacks', () => {
  const state = {
    connected: true,
    active_conversations: 1,
    conversations: [{ status: 'running', activity: 'coding', title: '重构状态机' }],
  };
  assert.equal(statusBubbleText('coding', state), '重构状态机');
  assert.equal(statusBubbleText('terminal', { ...state, conversations: [] }), '执行命令中');
  assert.equal(
    statusBubbleText('researching', {
      ...state,
      conversations: [{ status: 'running', activity: 'researching', title: '查 API 文档' }],
    }),
    '查 API 文档',
  );
  assert.equal(
    statusBubbleText('thinking', {
      ...state,
      conversations: [{ status: 'running', activity: 'thinking', title: '设计方案' }],
    }),
    '设计方案',
  );
});

test('shortenText truncates by unicode code points', () => {
  assert.equal(shortenText('  hello  '), 'hello');
  assert.equal(shortenText('一二三四五六', 4), '一二三四…');
});

test('statusBubbleText reflects behavior and conversation titles', () => {
  const state = {
    connected: true,
    active_conversations: 2,
    total_conversations: 5,
    conversations: [
      conv('error', '修复构建'),
      conv('running', '写文档'),
      conv('tool_calling', ''),
    ],
  };
  assert.equal(statusBubbleText('disconnected', null), '未连接 OpenCode');
  assert.equal(statusBubbleText('error', state), '修复构建');
  assert.equal(statusBubbleText('error', { ...state, conversations: [conv('error')] }), '任务出错了');
  assert.equal(statusBubbleText('tool', state), '调用工具中');
  assert.equal(statusBubbleText('waiting', state), '等你回复');
  assert.equal(statusBubbleText('working', state), '写文档');
  // 顶部气泡不再显示会话总数
  assert.equal(statusBubbleText('idle', state), '空闲中');
  assert.equal(statusBubbleText('idle', { ...state, total_conversations: 0 }), '空闲中');
});

test('currentConversation selects the conversation matching the active behavior', () => {
  const state = {
    connected: true,
    active_conversations: 2,
    conversations: [
      { status: 'error', title: '修复构建' },
      { status: 'running', activity: 'coding', title: '重构状态机', model: 'anthropic/claude-sonnet' },
    ],
  };
  assert.equal(currentConversation(state, 'coding')?.title, '重构状态机');
  assert.equal(currentConversation(state, 'error')?.title, '修复构建');
  assert.equal(currentConversation(state, 'idle'), null);
  assert.equal(currentConversation({ connected: false }, 'coding'), null);
});

test('hoverCardLines renders status/active, model and device without totals', () => {
  const state = {
    connected: true,
    active_conversations: 2,
    total_conversations: 5,
    device_name: 'Ubuntu-22.04',
    conversations: [
      { status: 'error', title: '修复构建' },
      { status: 'running', activity: 'coding', title: '重构状态机', model: 'anthropic/claude-sonnet' },
    ],
  };
  const lines = hoverCardLines('coding', state);
  assert.deepEqual(lines, {
    status: '写代码中 · 活跃 2',
    model: 'anthropic/claude-sonnet',
    device: 'Ubuntu-22.04',
  });
  const joined = Object.values(lines).join(' ');
  assert.ok(!joined.includes('活跃对话'));
  assert.ok(!joined.includes('模型：'));
  assert.ok(!joined.includes('设备：'));
  assert.ok(!joined.includes('共'));
  const codingOnly = { ...state, conversations: [state.conversations[1]] };
  assert.equal(hoverCardLines('drag', codingOnly).model, 'anthropic/claude-sonnet');
  assert.equal(
    hoverCardLines('idle', {
      ...state,
      active_conversations: 0,
      conversations: [{ status: 'idle', title: '旧会话', model: 'old/model' }],
    }).model,
    '—',
  );
  assert.deepEqual(hoverCardLines('disconnected', null), {
    status: '找不到 OpenCode · 活跃 0',
    model: '—',
    device: '—',
  });
});

test('normalizeFontSize clamps and rounds', () => {
  assert.equal(normalizeFontSize(4), 8);
  assert.equal(normalizeFontSize(99), 28);
  assert.equal(normalizeFontSize(14.6), 15);
  assert.equal(normalizeFontSize('x'), 12);
  assert.equal(normalizeFontSize(undefined, 16), 16);
});

test('skinImageForState validates data URLs and falls back', () => {
  const png = 'data:image/png;base64,AAAA';
  const gif = 'data:image/gif;base64,BBBB';
  assert.ok(isSafeSkinImageDataUrl(png));
  assert.ok(!isSafeSkinImageDataUrl('https://example.com/x.png'));
  assert.ok(!isSafeSkinImageDataUrl('data:image/svg+xml;base64,AAAA'));
  assert.ok(!isSafeSkinImageDataUrl('data:text/html;base64,AAAA'));

  const skin = {
    builtin: false,
    images: {
      working: 'javascript:alert(1)',
      tool: gif,
    },
  };
  assert.equal(skinImageForState(skin, 'working'), gif);
  assert.equal(skinImageForState({ builtin: false, images: { idle: png } }, 'working'), png);
  assert.equal(skinImageForState({ builtin: false, images: { idle: 'https://evil' } }, 'working'), '');
  assert.equal(skinImageForState({ builtin: true, images: { idle: png } }, 'idle'), '');
});

// OpenCode 2.4.x OpenAPI 里的全部事件类型（含 session.*、permission.*、form.* 及系统/扩展事件）。
const OPENCODE_EVENT_HOOKS = [
  'session.agent.selected',
  'session.archived',
  'session.compaction.delta',
  'session.compaction.ended',
  'session.compaction.failed',
  'session.compaction.started',
  'session.created',
  'session.deleted',
  'session.execution.failed',
  'session.execution.interrupted',
  'session.execution.started',
  'session.execution.succeeded',
  'session.forked',
  'session.idle',
  'session.inbox.cancelled',
  'session.inbox.delivered',
  'session.inbox.delivery.changed',
  'session.inbox.enqueued',
  'session.instructions.updated',
  'session.message.content.updated',
  'session.metadata.updated',
  'session.model.selected',
  'session.moved',
  'session.permissions',
  'session.reasoning.delta',
  'session.reasoning.ended',
  'session.reasoning.started',
  'session.renamed',
  'session.retry.scheduled',
  'session.revert.cleared',
  'session.revert.committed',
  'session.revert.staged',
  'session.shell.ended',
  'session.shell.started',
  'session.skill.activated',
  'session.status',
  'session.step.ended',
  'session.step.failed',
  'session.step.first-token',
  'session.step.started',
  'session.step.streamed',
  'session.synthetic',
  'session.text.delta',
  'session.text.ended',
  'session.text.started',
  'session.tool.called',
  'session.tool.durable',
  'session.tool.failed',
  'session.tool.input.delta',
  'session.tool.input.ended',
  'session.tool.input.started',
  'session.tool.progress',
  'session.tool.success',
  'session.unarchived',
  'session.usage.recorded',
  'session.usage.updated',
  'session.viewed',
  'permission.asked',
  'permission.replied',
  'form.created',
  'form.replied',
  'form.cancelled',
  'server.connected',
  'agent.updated',
  'artifact.updated',
  'command.updated',
  'config.updated',
  'credential.switched',
  'credential.updated',
  'experimental.job.updated',
  'experimental.mcp.event',
  'experimental.push.updated',
  'experimental.space.deleted',
  'experimental.space.resync',
  'experimental.space.updated',
  'filesystem.changed',
  'installation.update-available',
  'installation.updated',
  'integration.updated',
  'location.shutdown',
  'log.synced',
  'mcp.resources.changed',
  'mcp.status.changed',
  'model.updated',
  'models-dev.refreshed',
  'persistent-pty.added',
  'persistent-pty.removed',
  'persistent-pty.updated',
  'plugin.updated',
  'project.updated',
  'provider.updated',
  'pty.created',
  'pty.deleted',
  'pty.exited',
  'pty.updated',
  'reference.updated',
  'shell.created',
  'shell.deleted',
  'shell.exited',
  'skill.updated',
  'tui.command.execute',
  'tui.prompt.append',
  'tui.session.select',
  'tui.toast.show',
  'vcs.branch.updated',
  'websearch.updated',
  'worktree.resolved',
  'worktree.updated',
];

test('settings state catalog lists every OpenCode event hook and hides non-native states', () => {
  const normalize = (hook) => hook.split(':')[0];
  const mappedBehaviors = OPENCODE_MATCHED_STATES.map((state) => state.id);
  const unmappedIds = OPENCODE_UNMAPPED_STATES.map((state) => state.id);
  assert.equal(new Set(mappedBehaviors).size, mappedBehaviors.length);
  assert.equal(new Set(unmappedIds).size, unmappedIds.length);
  assert.ok(mappedBehaviors.every((id) => Boolean(BEHAVIORS[id])));
  assert.ok(unmappedIds.every((id) => !BEHAVIORS[id]));
  // 状态机与设置里的状态图片严格同步：busy 已从状态机和设置中一并删除；
  // drag / wave 是高优先级客户端交互状态（设置页名称带 *），disconnected 是连接降级状态。
  assert.ok(!SKIN_STATES.some((state) => state.id === 'busy'));
  assert.ok(!Object.hasOwn(BEHAVIORS, 'busy'));
  assert.equal(SKIN_STATES.length, 12);
  assert.deepEqual(
    SKIN_STATES.map((state) => state.id).sort(),
    Object.keys(BEHAVIORS).sort(),
  );
  assert.ok(SKIN_STATES.some((state) => state.id === 'disconnected'));
  assert.deepEqual(CLIENT_RUNTIME_STATES.map((state) => state.id), ['drag', 'wave', 'disconnected']);
  assert.ok(SKIN_STATES.some((state) => state.id === 'drag' && state.highPriority === true));
  assert.ok(SKIN_STATES.some((state) => state.id === 'wave' && state.highPriority === true));
  assert.ok(!mappedBehaviors.includes('busy'));
  assert.ok(!mappedBehaviors.includes('drag'));
  assert.ok(!mappedBehaviors.includes('wave'));
  assert.ok(!mappedBehaviors.includes('disconnected'));

  const mappedHooks = OPENCODE_MATCHED_STATES.flatMap((state) => state.hooks || []);
  const unmappedHooks = OPENCODE_UNMAPPED_STATES.flatMap((state) => state.hooks || []);
  const mappedBases = new Set(mappedHooks.map(normalize));
  const unmappedBases = new Set(unmappedHooks.map(normalize));
  const reference = new Set(OPENCODE_EVENT_HOOKS);

  assert.ok(
    OPENCODE_MATCHED_STATES.every((state) => Array.isArray(state.hooks) && state.hooks.length > 0),
    'every displayed matched state must have at least one native OpenCode hook',
  );
  for (const hook of OPENCODE_EVENT_HOOKS) {
    assert.ok(
      mappedBases.has(hook) || unmappedBases.has(hook),
      `OpenCode hook ${hook} is missing from the settings state catalog`,
    );
  }
  for (const hook of unmappedHooks) {
    assert.ok(reference.has(normalize(hook)), `unmapped hook ${hook} is not a known OpenCode event`);
  }
  for (const hook of mappedHooks) {
    assert.ok(reference.has(normalize(hook)), `mapped hook ${hook} is not a known native OpenCode event`);
  }
  // 同一事件类型不能既被标为已匹配又被标为未匹配（session.status 按 idle/busy/retry 变体区分）。
  for (const hook of OPENCODE_EVENT_HOOKS) {
    if (hook === 'session.status') continue;
    assert.ok(!(mappedBases.has(hook) && unmappedBases.has(hook)), `${hook} is both mapped and unmapped`);
  }
});

test('built-in state animations and play/action catalogs are complete', () => {
  // working 使用忙碌点按动画；busy 已从状态机与素材映射中删除。
  assert.match(BUILTIN_SKIN.assets.working, /\/working\.webm$/);
  assert.match(BUILTIN_SKIN.fallbackGifs.working, /\/working\.gif$/);
  assert.ok(!Object.hasOwn(BUILTIN_SKIN.assets, 'busy'));
  assert.ok(!Object.hasOwn(BUILTIN_SKIN.fallbackGifs, 'busy'));
  for (const state of SKIN_STATES) {
    assert.ok(existsSync(assetPath(BUILTIN_SKIN.assets[state.id])), `missing state webm ${state.id}`);
    assert.ok(
      existsSync(assetPath(BUILTIN_SKIN.fallbackGifs[state.id])),
      `missing state gif ${state.id}`,
    );
  }
  // 高优先级交互状态复用“动作”目录的 dsh-pet 素材
  assert.match(BUILTIN_SKIN.assets.drag, /\/action-drag\.webm$/);
  assert.match(BUILTIN_SKIN.assets.wave, /\/action-wave\.webm$/);
  assert.match(BUILTIN_SKIN.fallbackGifs.drag, /\/action-drag\.gif$/);
  assert.match(BUILTIN_SKIN.fallbackGifs.wave, /\/action-wave\.gif$/);
  const catalogIds = [...SKIN_PLAY_ACTIONS, ...SKIN_ACTION_ANIMATIONS].map((item) => item.id);
  assert.equal(new Set(catalogIds).size, catalogIds.length);
  assert.ok(SKIN_PLAY_ACTIONS.length > 0);
  assert.ok(SKIN_ACTION_ANIMATIONS.length > 0);
  for (const item of [...SKIN_PLAY_ACTIONS, ...SKIN_ACTION_ANIMATIONS]) {
    assert.ok(!Object.hasOwn(BEHAVIORS, item.id));
    assert.ok(existsSync(assetPath(item.webm)), `missing catalog webm ${item.id}`);
    assert.ok(existsSync(assetPath(item.gif)), `missing catalog gif ${item.id}`);
  }
  // 玩耍动画没有高优先级动作；拖拽与点击回应是高优先级（设置页名称带 *）
  assert.ok(SKIN_PLAY_ACTIONS.every((item) => item.highPriority !== true));
  const priorityActions = SKIN_ACTION_ANIMATIONS.filter((item) => item.highPriority === true);
  assert.deepEqual(
    priorityActions.map((item) => item.id).sort(),
    ['action-drag', 'action-wave'],
  );
  // 拧魔方从 working 状态移入玩耍动画。
  assert.ok(SKIN_PLAY_ACTIONS.some((item) => item.id === 'play-mofang'));
});

test('formatHookSummary collapses nested event families only', () => {
  assert.equal(
    formatHookSummary([
      'session.reasoning.started',
      'session.reasoning.delta',
      'session.reasoning.ended',
    ]),
    'session.reasoning.*',
  );
  assert.equal(
    formatHookSummary(['session.created', 'session.deleted', 'session.archived']),
    'session.created · session.deleted · session.archived',
  );
  assert.equal(
    formatHookSummary(['session.tool.called: edit/write', 'session.tool.input.started']),
    'session.tool.called: edit/write · session.tool.input.started',
  );
});

test('createRefresher coalesces triggers while a refresh is in flight', async () => {
  let releaseFirst;
  let releaseSecond;
  const first = new Promise((resolve) => {
    releaseFirst = resolve;
  });
  const second = new Promise((resolve) => {
    releaseSecond = resolve;
  });
  let calls = 0;
  const refresher = createRefresher(
    async () => {
      calls += 1;
      if (calls === 1) await first;
      else await second;
    },
    { trailingDelayMs: 0 },
  );

  const done = refresher.trigger();
  refresher.trigger();
  refresher.trigger();
  assert.equal(calls, 1);

  releaseFirst();
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(calls, 2);

  releaseSecond();
  await done;
  assert.equal(calls, 2);
});

test('createRefresher invalidates stale in-flight refreshes', async () => {
  const checks = [];
  const releases = [];
  const refresher = createRefresher(
    async (isCurrent) => {
      checks.push(isCurrent);
      await new Promise((resolve) => releases.push(resolve));
    },
    { trailingDelayMs: 0 },
  );

  const done = refresher.trigger();
  refresher.invalidate();
  refresher.trigger();
  assert.equal(checks.length, 1);
  assert.equal(checks[0](), false);

  releases[0]();
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(checks.length, 2);
  assert.equal(checks[0](), false);
  assert.equal(checks[1](), true);

  releases[1]();
  await done;
  assert.equal(checks[1](), true);
});
