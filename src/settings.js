// 设置窗口逻辑：OpenCode 服务器列表（含自动发现的本地服务器）+ 打开 OpenCode 路径 + 窗口置顶 + 主题

import { getTauriAPI } from './tauri.js';
import { applyTheme } from './theme.js';

const { invoke } = getTauriAPI();

const listEl = document.getElementById('server-list');
const addBtn = document.getElementById('btn-add');
const probeBtn = document.getElementById('btn-probe');
const saveBtn = document.getElementById('btn-save');
const statusEl = document.getElementById('save-status');
const alwaysOnTopEl = document.getElementById('opt-always-on-top');
const themeEl = document.getElementById('opt-theme');
const desktopPathEl = document.getElementById('opt-desktop-path');
const cliPathEl = document.getElementById('opt-cli-path');

const AUTO_VALUE = '__auto__';

// 本地编辑状态
let state = {
  servers: [],
  active_server_id: null,
  always_on_top: true,
  theme: 'system',
  opencode_desktop_path: '',
  opencode_cli_path: '',
};

// 自动发现的本地 OpenCode 探测结果
let autoProbe = null;
let probing = false;

function setStatus(message, kind) {
  statusEl.textContent = message || '';
  statusEl.className = 'status-text' + (kind ? ` ${kind}` : '');
}

function escapeHtml(value) {
  return String(value ?? '')
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&#39;');
}

function isAutoActive() {
  return !state.active_server_id;
}

function probeStatusHtml() {
  if (probing && !autoProbe) {
    return '<span class="status-dot"></span><span>探测中…</span>';
  }
  if (!autoProbe) {
    return '<span class="status-dot"></span><span>未探测</span>';
  }
  if (autoProbe.connected) {
    const version = autoProbe.server_version ? ` · v${escapeHtml(autoProbe.server_version)}` : '';
    return `<span class="status-dot ok"></span><span title="已连接">已连接${version}</span>`;
  }
  const reason = autoProbe.error ? `：${escapeHtml(autoProbe.error)}` : '';
  return `<span class="status-dot bad"></span><span title="未连接${reason}">未连接</span>`;
}

function render() {
  const parts = [];

  // 自动发现的本地 OpenCode：作为真实服务器行显示探测到的地址、版本与状态
  const autoUrl = autoProbe?.server_url ? escapeHtml(autoProbe.server_url) : '未发现服务';
  parts.push(`
    <div class="server-row auto${isAutoActive() ? ' selected' : ''}" data-kind="auto">
      <input type="radio" name="active-server" value="${AUTO_VALUE}" ${isAutoActive() ? 'checked' : ''} />
      <div class="cell-name">
        <span class="server-title">本地 OpenCode</span>
        <span class="tag">自动发现</span>
      </div>
      <div class="cell-url mono${autoProbe?.server_url ? '' : ' muted'}" title="${autoUrl}">${autoUrl}</div>
      <div class="cell-pass mono">service.json</div>
      <div class="cell-status${autoProbe?.connected ? ' connect-ok' : ''}">${probeStatusHtml()}</div>
      <div class="cell-actions"></div>
    </div>
  `);

  // 用户配置的服务器
  state.servers.forEach((server, index) => {
    const selected = state.active_server_id === server.id;
    const urlHint = server.url ? '自定义地址' : '自动发现';
    parts.push(`
      <div class="server-row${selected ? ' selected' : ''}" data-kind="profile" data-index="${index}">
        <input
          type="radio"
          name="active-server"
          value="${escapeHtml(server.id || `__new_${index}`)}"
          ${selected ? 'checked' : ''}
        />
        <input
          class="cell-input"
          type="text"
          data-field="name"
          value="${escapeHtml(server.name)}"
          placeholder="名称"
          aria-label="服务器名称"
        />
        <input
          class="cell-input mono"
          type="text"
          data-field="url"
          value="${escapeHtml(server.url)}"
          placeholder="留空 = 自动发现"
          aria-label="服务器地址"
          spellcheck="false"
        />
        <input
          class="cell-input"
          type="password"
          data-field="password"
          value="${escapeHtml(server.password)}"
          placeholder="留空 = service.json"
          aria-label="密码"
          autocomplete="off"
        />
        <div class="cell-status" title="${urlHint}">${urlHint}</div>
        <div class="cell-actions">
          <button class="btn danger" data-action="delete" title="删除此服务器">删除</button>
        </div>
      </div>
    `);
  });

  listEl.innerHTML = parts.join('');
}

async function probeAuto() {
  probing = true;
  probeBtn.disabled = true;
  render();
  try {
    autoProbe = await invoke('monitor_probe_server', { serverId: null });
  } catch (e) {
    autoProbe = { server_url: '', server_version: null, connected: false, error: String(e) };
  } finally {
    probing = false;
    probeBtn.disabled = false;
    render();
  }
}

async function load() {
  try {
    const cfg = await invoke('monitor_get_config');
    state = {
      servers: Array.isArray(cfg?.servers) ? cfg.servers : [],
      active_server_id: cfg?.active_server_id || null,
      always_on_top: cfg?.always_on_top !== false,
      theme: cfg?.theme || 'system',
      opencode_desktop_path: cfg?.opencode_desktop_path || '',
      opencode_cli_path: cfg?.opencode_cli_path || '',
    };
    applyTheme(state.theme);
    alwaysOnTopEl.checked = state.always_on_top;
    themeEl.value = state.theme;
    desktopPathEl.value = state.opencode_desktop_path;
    cliPathEl.value = state.opencode_cli_path;
    render();
  } catch (e) {
    setStatus(`读取配置失败：${e}`, 'err');
    return;
  }
  await refreshLaunchHints();
  await probeAuto();
}

// 输入框为空时，用后端实际猜到的地址作为占位提示
async function refreshLaunchHints() {
  try {
    const hints = await invoke('pet_get_launch_hints');
    if (hints?.desktop) {
      desktopPathEl.placeholder = `留空自动使用：${hints.desktop}`;
      desktopPathEl.title = `自动猜测地址：${hints.desktop}`;
    } else {
      desktopPathEl.placeholder = '留空自动查找（未找到已安装的 Desktop，可手动填写路径）';
    }
    if (hints?.cli) {
      cliPathEl.placeholder = `留空自动使用：${hints.cli}`;
      cliPathEl.title = `自动猜测地址：${hints.cli}`;
    } else {
      cliPathEl.placeholder = '留空自动查找 PATH 与常见位置（未找到，可手动填写路径）';
    }
  } catch {
    // 保留静态占位提示
  }
}

// 输入框内容变化：仅更新本地状态，不重绘（避免输入时失去焦点）
listEl.addEventListener('input', (e) => {
  const target = e.target;
  const field = target.dataset?.field;
  if (!field) return;
  const row = target.closest('.server-row');
  const index = Number(row?.dataset.index);
  if (!Number.isInteger(index) || !state.servers[index]) return;
  state.servers[index][field] = target.value;
});

// 选择当前服务器
listEl.addEventListener('change', (e) => {
  const target = e.target;
  if (target.name === 'active-server') {
    state.active_server_id = target.value === AUTO_VALUE ? null : target.value;
    render();
    setStatus('已切换当前服务器（记得保存）', '');
  }
});

// 删除服务器
listEl.addEventListener('click', (e) => {
  const btn = e.target.closest('[data-action="delete"]');
  if (!btn) return;
  const row = btn.closest('.server-row');
  const index = Number(row?.dataset.index);
  if (!Number.isInteger(index) || !state.servers[index]) return;

  const removed = state.servers[index];
  state.servers.splice(index, 1);
  if (state.active_server_id === removed.id) {
    state.active_server_id = null;
  }
  render();
  setStatus('已删除服务器（记得保存）', '');
});

addBtn.addEventListener('click', () => {
  state.servers.push({ id: '', name: 'OpenCode', url: '', password: '' });
  render();
  const rows = listEl.querySelectorAll('.server-row[data-kind="profile"]');
  const last = rows[rows.length - 1];
  last?.querySelector('input[data-field="url"]')?.focus();
  setStatus('已添加服务器（记得保存）', '');
});

probeBtn.addEventListener('click', async () => {
  setStatus('正在探测本地 OpenCode…', '');
  await probeAuto();
  setStatus(autoProbe?.connected ? '本地 OpenCode 连接正常' : '未连接到本地 OpenCode', autoProbe?.connected ? 'ok' : 'err');
});

alwaysOnTopEl.addEventListener('change', () => {
  state.always_on_top = alwaysOnTopEl.checked;
});

themeEl.addEventListener('change', () => {
  state.theme = themeEl.value;
  // 立即预览主题
  applyTheme(state.theme);
  setStatus('主题预览中（保存后生效）', '');
});

saveBtn.addEventListener('click', async () => {
  saveBtn.disabled = true;
  setStatus('正在保存…', '');
  try {
    const payload = {
      servers: state.servers.map((s) => ({
        id: s.id || '',
        name: s.name || '',
        url: s.url || '',
        password: s.password || '',
      })),
      active_server_id: state.active_server_id || null,
      always_on_top: Boolean(state.always_on_top),
      theme: state.theme || 'system',
      opencode_desktop_path: desktopPathEl.value || '',
      opencode_cli_path: cliPathEl.value || '',
    };
    const saved = await invoke('monitor_save_config', { config: payload });
    state = {
      servers: Array.isArray(saved?.servers) ? saved.servers : [],
      active_server_id: saved?.active_server_id || null,
      always_on_top: saved?.always_on_top !== false,
      theme: saved?.theme || 'system',
      opencode_desktop_path: saved?.opencode_desktop_path || '',
      opencode_cli_path: saved?.opencode_cli_path || '',
    };
    alwaysOnTopEl.checked = state.always_on_top;
    themeEl.value = state.theme;
    desktopPathEl.value = state.opencode_desktop_path;
    cliPathEl.value = state.opencode_cli_path;
    applyTheme(state.theme);
    render();
    setStatus('已保存，宠物正在重新连接…', 'ok');
    await refreshLaunchHints();
    await probeAuto();
  } catch (e) {
    setStatus(`保存失败：${e}`, 'err');
  } finally {
    saveBtn.disabled = false;
  }
});

load();
