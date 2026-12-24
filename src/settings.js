// 设置窗口逻辑：管理 OpenCode 服务器列表与当前监控的服务器

import { getTauriAPI } from './tauri.js';

const { invoke } = getTauriAPI();

const listEl = document.getElementById('server-list');
const addBtn = document.getElementById('btn-add');
const saveBtn = document.getElementById('btn-save');
const statusEl = document.getElementById('save-status');

const AUTO_VALUE = '__auto__';

// 本地编辑状态
let state = {
  servers: [],
  active_server_id: null,
};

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

function render() {
  const parts = [];

  // 自动发现选项
  parts.push(`
    <div class="server-card auto${isAutoActive() ? ' selected' : ''}" data-kind="auto">
      <div class="server-top">
        <input type="radio" name="active-server" value="${AUTO_VALUE}" ${isAutoActive() ? 'checked' : ''} />
        <span class="server-title">自动发现本地 OpenCode（推荐）</span>
      </div>
      <div class="server-desc">
        自动读取 OpenCode 运行时状态文件（失败时回退到 opencode service status），无需填写地址和端口；
        密码自动读取 ~/.config/opencode/service.json。
      </div>
    </div>
  `);

  // 用户配置的服务器
  state.servers.forEach((server, index) => {
    const selected = state.active_server_id === server.id;
    parts.push(`
      <div class="server-card${selected ? ' selected' : ''}" data-kind="profile" data-index="${index}">
        <div class="server-top">
          <input
            type="radio"
            name="active-server"
            value="${escapeHtml(server.id || `__new_${index}`)}"
            ${selected ? 'checked' : ''}
          />
          <input
            class="server-name"
            type="text"
            data-field="name"
            value="${escapeHtml(server.name)}"
            placeholder="服务器名称"
            aria-label="服务器名称"
          />
          <button class="btn danger" data-action="delete" title="删除此服务器">删除</button>
        </div>
        <div class="server-fields">
          <div class="field">
            <label>服务器地址</label>
            <input
              type="text"
              data-field="url"
              value="${escapeHtml(server.url)}"
              placeholder="留空 = 自动发现；例如 http://127.0.0.1:4096"
              spellcheck="false"
            />
          </div>
          <div class="field">
            <label>密码</label>
            <input
              type="password"
              data-field="password"
              value="${escapeHtml(server.password)}"
              placeholder="留空 = 读取 ~/.config/opencode/service.json"
              autocomplete="off"
            />
          </div>
        </div>
      </div>
    `);
  });

  listEl.innerHTML = parts.join('');
}

async function load() {
  try {
    const cfg = await invoke('monitor_get_config');
    state = {
      servers: Array.isArray(cfg?.servers) ? cfg.servers : [],
      active_server_id: cfg?.active_server_id || null,
    };
    render();
  } catch (e) {
    setStatus(`读取配置失败：${e}`, 'err');
  }
}

// 输入框内容变化：仅更新本地状态，不重绘（避免输入时失去焦点）
listEl.addEventListener('input', (e) => {
  const target = e.target;
  const field = target.dataset?.field;
  if (!field) return;
  const card = target.closest('.server-card');
  const index = Number(card?.dataset.index);
  if (!Number.isInteger(index) || !state.servers[index]) return;
  state.servers[index][field] = target.value;
});

// 选择当前服务器 / 删除服务器
listEl.addEventListener('change', (e) => {
  const target = e.target;
  if (target.name === 'active-server') {
    state.active_server_id = target.value === AUTO_VALUE ? null : target.value;
    render();
  }
});

listEl.addEventListener('click', (e) => {
  const btn = e.target.closest('[data-action="delete"]');
  if (!btn) return;
  const card = btn.closest('.server-card');
  const index = Number(card?.dataset.index);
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
  // 聚焦新建卡片的地址输入框
  const cards = listEl.querySelectorAll('.server-card[data-kind="profile"]');
  const last = cards[cards.length - 1];
  last?.querySelector('input[data-field="url"]')?.focus();
  setStatus('已添加服务器（记得保存）', '');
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
    };
    const saved = await invoke('monitor_save_config', { config: payload });
    state = {
      servers: Array.isArray(saved?.servers) ? saved.servers : [],
      active_server_id: saved?.active_server_id || null,
    };
    render();
    setStatus('已保存，宠物正在重新连接…', 'ok');
  } catch (e) {
    setStatus(`保存失败：${e}`, 'err');
  } finally {
    saveBtn.disabled = false;
  }
});

load();
