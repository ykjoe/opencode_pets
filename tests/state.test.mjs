import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  BEHAVIORS,
  behaviorForState,
  createRefresher,
  normalizeFontSize,
  statusBubbleText,
  shortenText,
} from '../src/state.js';
import {
  BUILTIN_SKIN,
  OPENCODE_MATCHED_STATES,
  OPENCODE_UNMAPPED_STATES,
  SKIN_STATES,
  formatHookSummary,
  isSafeSkinImageDataUrl,
  skinImageForState,
} from '../src/skins.js';

const conv = (status, title = '') => ({ status, title });

test('behaviorForState handles disconnected and empty states', () => {
  assert.equal(behaviorForState(null), 'disconnected');
  assert.equal(behaviorForState({ connected: false }), 'disconnected');
  assert.equal(behaviorForState({ connected: true, conversations: [], active_conversations: 0 }), 'idle');
  assert.equal(behaviorForState({ connected: true }), 'idle');
});

test('behaviorForState enforces priority error > busy > tool > waiting > working > idle', () => {
  const base = { connected: true };
  assert.equal(
    behaviorForState({
      ...base,
      active_conversations: 3,
      conversations: [conv('error'), conv('tool_calling'), conv('waiting_input')],
    }),
    'error',
  );
  assert.equal(
    behaviorForState({
      ...base,
      active_conversations: 3,
      conversations: [conv('tool_calling'), conv('waiting_input')],
    }),
    'busy',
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
  // 忙碌/错误仍优先于细分动作；细分动作优先于通用工具与等待
  assert.equal(
    behaviorForState({
      connected: true,
      active_conversations: 3,
      conversations: [{ status: 'running', activity: 'coding' }],
    }),
    'busy',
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
  assert.equal(statusBubbleText('coding', state), '写代码：重构状态机');
  assert.equal(statusBubbleText('terminal', { ...state, conversations: [] }), '执行命令中');
  assert.equal(
    statusBubbleText('researching', {
      ...state,
      conversations: [{ status: 'running', activity: 'researching', title: '查 API 文档' }],
    }),
    '查资料：查 API 文档',
  );
  assert.equal(
    statusBubbleText('thinking', {
      ...state,
      conversations: [{ status: 'running', activity: 'thinking', title: '设计方案' }],
    }),
    '思考中：设计方案',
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
  assert.equal(statusBubbleText('error', state), '任务出错：修复构建');
  assert.equal(statusBubbleText('error', { ...state, conversations: [conv('error')] }), '任务出错了');
  assert.equal(statusBubbleText('busy', state), '忙碌中 · 2 个任务同时进行');
  assert.equal(statusBubbleText('tool', state), '调用工具中');
  assert.equal(statusBubbleText('waiting', state), '等你回复');
  assert.equal(statusBubbleText('working', state), '工作中：写文档');
  assert.equal(statusBubbleText('idle', state), '空闲中 · 共 5 个会话');
  assert.equal(statusBubbleText('idle', { ...state, total_conversations: 0 }), '空闲中');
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
      busy: gif,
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
  // busy / disconnected 是应用层聚合与连接降级行为，不属于 OpenCode 原生状态钩子，设置页不列出。
  assert.ok(SKIN_STATES.some((state) => state.id === 'busy'));
  assert.ok(SKIN_STATES.some((state) => state.id === 'disconnected'));
  assert.ok(!mappedBehaviors.includes('busy'));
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

test('built-in busy uses working animation and working uses busy tapping animation', () => {
  assert.match(BUILTIN_SKIN.assets.busy, /\/working\.webm$/);
  assert.match(BUILTIN_SKIN.assets.working, /\/busy\.webm$/);
  assert.match(BUILTIN_SKIN.fallbackGifs.busy, /\/working\.gif$/);
  assert.match(BUILTIN_SKIN.fallbackGifs.working, /\/busy\.gif$/);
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
