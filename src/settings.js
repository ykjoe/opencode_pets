// 设置窗口逻辑：OpenCode 服务器列表（含自动发现的本地服务器）+ 打开 OpenCode 路径 + 窗口置顶 + 主题 + 宠物形象

import { getTauriAPI } from './tauri.js';
import { applyTheme } from './theme.js';
import {
  BUILTIN_SKIN,
  BUILTIN_SKIN_ID,
  CLIENT_RUNTIME_STATES,
  OPENCODE_MATCHED_STATES,
  OPENCODE_UNMAPPED_STATES,
  SKIN_ACTION_ANIMATIONS,
  SKIN_PLAY_ACTIONS,
  SKIN_STATES,
  customSkinPreview,
  formatHookSummary,
} from './skins.js';

const { invoke, listen } = getTauriAPI();

const listEl = document.getElementById('server-list');
const addBtn = document.getElementById('btn-add');
const probeBtn = document.getElementById('btn-probe');
const saveBtn = document.getElementById('btn-save');
const statusEl = document.getElementById('save-status');
const alwaysOnTopEl = document.getElementById('opt-always-on-top');
const alwaysOnTopAppearanceEl = document.getElementById('opt-always-on-top-appearance');
const autostartEl = document.getElementById('opt-autostart');
const petScaleEl = document.getElementById('opt-pet-scale');
const petScaleValueEl = document.getElementById('pet-scale-value');
const petBubbleFontEl = document.getElementById('opt-pet-bubble-font');
const petBubbleFontValueEl = document.getElementById('pet-bubble-font-value');
const petHoverFontEl = document.getElementById('opt-pet-hover-font');
const petHoverFontValueEl = document.getElementById('pet-hover-font-value');
const idlePlaySecsEl = document.getElementById('opt-idle-play-secs');
const idlePlaySecsValueEl = document.getElementById('idle-play-secs-value');
const petBubbleEl = document.getElementById('opt-pet-bubble');
const petHoverEl = document.getElementById('opt-pet-hover');
const themeEl = document.getElementById('opt-theme');
const desktopPathEl = document.getElementById('opt-desktop-path');
const cliPathEl = document.getElementById('opt-cli-path');

// 版本与更新
const appVersionEl = document.getElementById('app-version');
const updateStatusEl = document.getElementById('update-status');
const checkUpdateBtn = document.getElementById('btn-check-update');
const updateDetailsEl = document.getElementById('update-details');
const updateVersionLineEl = document.getElementById('update-version-line');
const updateHintEl = document.getElementById('update-hint');
const updateNotesEl = document.getElementById('update-notes');
const installUpdateBtn = document.getElementById('btn-install-update');
const openReleaseBtn = document.getElementById('btn-open-release');
const updateProgressEl = document.getElementById('update-progress');
const updateProgressBarEl = document.getElementById('update-progress-bar');
const updateProgressTextEl = document.getElementById('update-progress-text');

const tabButtons = document.querySelectorAll('.tab-btn');
const tabGeneralEl = document.getElementById('tab-general');
const tabAppearanceEl = document.getElementById('tab-appearance');
const skinListEl = document.getElementById('skin-list');
const addSkinBtn = document.getElementById('btn-add-skin');

const skinEditorEl = document.getElementById('skin-editor');
const skinEditorTitleEl = document.getElementById('skin-editor-title');
const skinNameInputEl = document.getElementById('skin-name-input');
const skinStateGridEl = document.getElementById('skin-state-grid');
const skinEditorStatusEl = document.getElementById('skin-editor-status');
const skinEditorSaveBtn = document.getElementById('skin-editor-save');
const skinEditorCancelBtn = document.getElementById('skin-editor-cancel');
const skinEditorCloseBtn = document.getElementById('skin-editor-close');
const skinEditorDeleteBtn = document.getElementById('skin-editor-delete');

const AUTO_VALUE = '__auto__';

// 本地编辑状态
let state = {
  servers: [],
  active_server_id: null,
  always_on_top: true,
  autostart: false,
  theme: 'system',
  opencode_desktop_path: '',
  opencode_cli_path: '',
  pet_skin_id: BUILTIN_SKIN_ID,
  pet_scale: 1,
  pet_show_bubble: true,
  pet_show_hover: true,
  pet_bubble_font_size: 12,
  pet_hover_font_size: 12,
  pet_idle_play_secs: 300,
};

// 用户自定义形象列表（来自后端 skins.json）
let customSkins = [];

// 自动发现的本地 OpenCode 探测结果
let autoProbe = null;
let probing = false;

// 版本与更新状态（info 来自后端缓存 / 手动检查，progress 来自下载安装事件）
let updateInfo = null;
let updateChecking = false;
let updateInstalling = false;
let updateProgress = null;
let updateError = '';

// 自定义形象编辑界面状态
let editorSkinId = null;
let editorImages = {};
let editorReadonly = false;
let editorTab = 'opencode';

function setStatus(message, kind) {
  statusEl.textContent = message || '';
  statusEl.className = 'status-text' + (kind ? ` ${kind}` : '');
}

function setEditorStatus(message, kind) {
  skinEditorStatusEl.textContent = message || '';
  skinEditorStatusEl.className = 'status-text' + (kind ? ` ${kind}` : '');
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

function formatScalePercent(scale) {
  const value = Number(scale);
  return `${Math.round((Number.isFinite(value) ? value : 1) * 100)}%`;
}

function normalizeFontSize(value) {
  const size = Number(value);
  if (!Number.isFinite(size)) return 12;
  return Math.round(Math.min(28, Math.max(8, size)));
}

// 空闲玩耍间隔（秒）：10–3600，默认 300，与后端 normalize 规则一致
function normalizeIdlePlaySecs(value) {
  const secs = Number(value);
  if (!Number.isFinite(secs)) return 300;
  return Math.round(Math.min(3600, Math.max(10, secs)));
}

function formatIdlePlaySecs(secs) {
  return `${Math.round(secs)}s`;
}

// 高优先级动作在名称后展示 *（设置页约定：* = 会打断当前动作的高优先级动作）
function actionLabel(item) {
  return `${item.label}${item.highPriority ? '*' : ''}`;
}

// 把 state 中的显示配置同步到各个控件（加载、保存成功、菜单切换置顶后调用）
function syncDisplayControls() {
  const scale = Number(state.pet_scale) || 1;
  petScaleEl.value = String(scale);
  petScaleValueEl.textContent = formatScalePercent(scale);
  const bubbleFont = normalizeFontSize(state.pet_bubble_font_size);
  const hoverFont = normalizeFontSize(state.pet_hover_font_size);
  petBubbleFontEl.value = String(bubbleFont);
  petBubbleFontValueEl.textContent = `${bubbleFont}px`;
  petHoverFontEl.value = String(hoverFont);
  petHoverFontValueEl.textContent = `${hoverFont}px`;
  petBubbleEl.checked = state.pet_show_bubble !== false;
  petHoverEl.checked = state.pet_show_hover !== false;
  const idleSecs = normalizeIdlePlaySecs(state.pet_idle_play_secs);
  idlePlaySecsEl.value = String(idleSecs);
  idlePlaySecsValueEl.textContent = formatIdlePlaySecs(idleSecs);
  alwaysOnTopEl.checked = Boolean(state.always_on_top);
  alwaysOnTopAppearanceEl.checked = Boolean(state.always_on_top);
  autostartEl.checked = state.autostart === true;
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

// ---------- 宠物形象 ----------

function uploadedCount(skin) {
  if (!skin || !skin.images) return 0;
  return SKIN_STATES.filter(({ id }) => Boolean(skin.images[id])).length;
}

function renderSkins() {
  if (
    state.pet_skin_id !== BUILTIN_SKIN_ID &&
    !customSkins.some((skin) => skin.id === state.pet_skin_id)
  ) {
    state.pet_skin_id = BUILTIN_SKIN_ID;
  }
  const activeId = state.pet_skin_id || BUILTIN_SKIN_ID;
  const skins = [
    BUILTIN_SKIN,
    ...customSkins.map((skin) => ({
      ...skin,
      builtin: false,
      description: '自定义形象，使用你上传的图片',
    })),
  ];

  skinListEl.innerHTML = skins
    .map((skin) => {
      const selected = skin.id === activeId;
      const previewSrc = skin.builtin ? skin.preview : customSkinPreview(skin);
      const tag = skin.builtin ? '内置' : '自定义';
      const meta = skin.builtin
        ? `固定状态机 · ${SKIN_STATES.length} 个状态 · ${SKIN_PLAY_ACTIONS.length + SKIN_ACTION_ANIMATIONS.length} 个玩耍/动作动画 · Opencode hooks`
        : `固定状态机 · 已上传 ${uploadedCount(skin)}/${SKIN_STATES.length} 个状态图片`;
      const actions = skin.builtin
        ? `<div class="skin-actions">
             <button class="btn small" type="button" data-skin-action="preview" data-skin-id="${escapeHtml(skin.id)}">查看</button>
           </div>`
        : `<div class="skin-actions">
             <button class="btn small" type="button" data-skin-action="edit" data-skin-id="${escapeHtml(skin.id)}">编辑</button>
           </div>`;
      return `
        <div class="skin-card${selected ? ' selected' : ''}" data-skin-id="${escapeHtml(skin.id)}">
          <input
            type="radio"
            name="active-skin"
            value="${escapeHtml(skin.id)}"
            ${selected ? 'checked' : ''}
            aria-label="使用形象 ${escapeHtml(skin.name)}"
          />
          <div class="skin-preview">
            <img class="skin-preview-img" src="${escapeHtml(previewSrc)}" alt="" />
          </div>
          <div class="skin-info">
            <div class="skin-name-row">
              <span class="skin-name">${escapeHtml(skin.name)}</span>
              <span class="tag">${tag}</span>
            </div>
            <div class="skin-desc">${escapeHtml(skin.description || '')}</div>
            <div class="skin-meta">${escapeHtml(meta)}</div>
          </div>
          ${actions}
        </div>
      `;
    })
    .join('');
}

function renderCatalogCards(actions, tagText) {
  return actions
    .map(
      (st) => `
      <div class="skin-state-card catalog" data-animation="${escapeHtml(st.id)}">
        <div class="state-preview">
          <img class="state-preview-img" src="${escapeHtml(st.gif)}" alt="" />
        </div>
        <div class="state-info">
          <div class="option-title">${escapeHtml(actionLabel(st))}</div>
          <div class="option-desc">${escapeHtml(st.desc)}</div>
        </div>
        <span class="tag state-catalog-tag">${escapeHtml(tagText)}</span>
      </div>
    `,
    )
    .join('');
}

function stateCardHtml(st, { readonly, isBuiltin }) {
  let preview = '';
  let data = '';
  if (isBuiltin) {
    // 内置形象只读预览：展示打包的 GIF 动画（WebM 无法播放时的回退素材，同为本地资源）
    const gifSrc = BUILTIN_SKIN.fallbackGifs?.[st.id] || BUILTIN_SKIN.assets?.[st.id];
    preview = gifSrc
      ? `<img class="state-preview-img" src="${escapeHtml(gifSrc)}" alt="" />`
      : '<span class="state-preview-empty">无预览</span>';
  } else {
    data = editorImages[st.id] || '';
    preview = data
      ? `<img class="state-preview-img" src="${escapeHtml(data)}" alt="" />`
      : '<span class="state-preview-empty">未上传</span>';
  }
  const clearBtn = !readonly && data
    ? `<button class="btn small" type="button" data-state-clear="${st.id}">清除</button>`
    : '';
  const uploadBtn = !readonly
    ? `<label class="btn small state-upload-btn">
           选择图片
           <input
             type="file"
             accept="image/png,image/jpeg,image/webp,image/gif"
             data-state-upload="${st.id}"
             hidden
           />
         </label>`
    : '';
  const hooks = st.hooks && st.hooks.length
    ? `<div class="state-hooks">${escapeHtml(formatHookSummary(st.hooks))}</div>`
    : '';
  return `
      <div class="skin-state-card${!readonly && data ? ' has-image' : ''}" data-state="${st.id}">
        <div class="state-preview">${preview}</div>
        <div class="state-info">
          <div class="option-title">${escapeHtml(actionLabel(st))}</div>
          <div class="option-desc">${escapeHtml(st.desc)}</div>
          ${hooks}
        </div>
        <div class="state-actions">${uploadBtn}${clearBtn}</div>
      </div>
    `;
}

function renderEditorStates() {
  document.querySelectorAll('.skin-editor-tab').forEach((btn) => {
    const active = btn.dataset.editorTab === editorTab;
    btn.classList.toggle('active', active);
    btn.setAttribute('aria-selected', active ? 'true' : 'false');
  });

  if (editorTab === 'play' || editorTab === 'action') {
    const isPlay = editorTab === 'play';
    const actions = isPlay ? SKIN_PLAY_ACTIONS : SKIN_ACTION_ANIMATIONS;
    skinStateGridEl.innerHTML = `
      <div class="state-section-divider">
        <span>${isPlay ? '玩耍动画' : '动作动画'}</span>
      </div>
      ${renderCatalogCards(actions, '内置')}
    `;
    return;
  }

  const isBuiltin = editorSkinId === BUILTIN_SKIN_ID;
  const readonly = editorReadonly || isBuiltin;
  const mappedCards = OPENCODE_MATCHED_STATES.map((st) =>
    stateCardHtml(st, { readonly, isBuiltin }),
  ).join('');
  const interactionStates = CLIENT_RUNTIME_STATES.filter((st) => st.kind === 'interaction');
  const connectionStates = CLIENT_RUNTIME_STATES.filter((st) => st.kind !== 'interaction');
  const interactionCards = interactionStates.map((st) =>
    stateCardHtml(st, { readonly, isBuiltin }),
  ).join('');
  const connectionCards = connectionStates.map((st) =>
    stateCardHtml(st, { readonly, isBuiltin }),
  ).join('');
  // OpenCode 其余状态只读列出：没有合适动作时不进入固定状态机，也不能上传自定义图片。
  const unmappedCards = OPENCODE_UNMAPPED_STATES.map(
    (st) => `
      <div class="skin-state-card unmapped" data-state="${escapeHtml(st.id)}">
        <div class="state-preview"><span class="state-preview-empty">未匹配</span></div>
        <div class="state-info">
          <div class="option-title">${escapeHtml(st.label)}</div>
          <div class="option-desc">${escapeHtml(st.desc)}</div>
          <div class="state-hooks">${escapeHtml(formatHookSummary(st.hooks))}</div>
        </div>
        <span class="tag state-unmapped-tag">暂无动作</span>
      </div>
    `,
  ).join('');
  skinStateGridEl.innerHTML = `
    <div class="state-section-divider"><span>OpenCode 原生状态（${OPENCODE_MATCHED_STATES.length}）</span></div>
    ${mappedCards}
    <div class="state-section-divider"><span>客户端交互状态（高优先级 *，${interactionStates.length}）</span></div>
    ${interactionCards}
    <div class="state-section-divider"><span>客户端连接状态（${connectionStates.length}）</span></div>
    ${connectionCards}
    <div class="state-section-divider"><span>Opencode hooks（未匹配动作的 OpenCode hook：${OPENCODE_UNMAPPED_STATES.length} 组，仅列出）</span></div>
    ${unmappedCards}
  `;
}
function openSkinEditor(skin, { readonly = false } = {}) {
  editorSkinId = skin?.id || null;
  editorReadonly = readonly;
  editorImages = { ...(skin?.images || {}) };
  editorTab = 'opencode';
  skinEditorTitleEl.textContent = readonly
    ? `查看形象 · ${skin?.name || ''}`
    : skin ? '编辑宠物形象' : '新建自定义形象';
  skinNameInputEl.value = skin?.name || '我的形象';
  skinNameInputEl.disabled = readonly;
  skinEditorDeleteBtn.hidden = readonly || !skin;
  skinEditorSaveBtn.hidden = readonly;
  setEditorStatus('', '');
  renderEditorStates();
  skinEditorEl.hidden = false;
  if (!readonly) {
    skinNameInputEl.focus();
    skinNameInputEl.select();
  }
}

function closeSkinEditor() {
  skinEditorEl.hidden = true;
  editorSkinId = null;
  editorReadonly = false;
  editorImages = {};
  setEditorStatus('', '');
}

function switchTab(tab) {
  tabButtons.forEach((btn) => {
    const active = btn.dataset.tab === tab;
    btn.classList.toggle('active', active);
    btn.setAttribute('aria-selected', active ? 'true' : 'false');
  });
  const showGeneral = tab === 'general';
  tabGeneralEl.hidden = !showGeneral;
  tabGeneralEl.classList.toggle('active', showGeneral);
  tabAppearanceEl.hidden = showGeneral;
  tabAppearanceEl.classList.toggle('active', !showGeneral);
}

// 读取图片并转为 data URL；过大的位图会按比例缩小到 512px 以内再转成 WebP/PNG。
function readFileAsDataUrl(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result));
    reader.onerror = () => reject(new Error('读取图片失败'));
    reader.readAsDataURL(file);
  });
}

function loadImage(src) {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error('无法解析图片内容'));
    img.src = src;
  });
}

async function fileToSkinDataUrl(file) {
  if (!file || !/^image\/(png|jpeg|webp|gif)$/i.test(file.type || '')) {
    throw new Error('仅支持 PNG / JPEG / WebP / GIF 图片');
  }
  if (file.size > 8 * 1024 * 1024) {
    throw new Error('图片文件过大（最大 8MB）');
  }
  const original = await readFileAsDataUrl(file);
  // GIF 保留动画：体积较小的直接保留原图，过大时明确报错而不是静默转成静态图。
  if (file.type === 'image/gif') {
    if (original.length <= 2.5 * 1024 * 1024) {
      return original;
    }
    throw new Error('GIF 图片过大（最大约 1.8MB），请压缩后再上传');
  }

  const img = await loadImage(original);
  const width = img.naturalWidth || img.width;
  const height = img.naturalHeight || img.height;
  if (!width || !height) {
    throw new Error('图片尺寸无效');
  }
  const maxDim = 512;
  const scale = Math.min(1, maxDim / Math.max(width, height));
  const outW = Math.max(1, Math.round(width * scale));
  const outH = Math.max(1, Math.round(height * scale));
  const canvas = document.createElement('canvas');
  canvas.width = outW;
  canvas.height = outH;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('无法处理图片');
  ctx.clearRect(0, 0, outW, outH);
  ctx.drawImage(img, 0, 0, outW, outH);

  let output = canvas.toDataURL('image/webp', 0.9);
  if (!output.startsWith('data:image/webp')) {
    output = canvas.toDataURL('image/png');
  }
  if (output.length > 5 * 1024 * 1024) {
    throw new Error('图片处理后仍然过大，请换一张更小的图片');
  }
  return output;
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
    const [cfg, skins] = await Promise.all([
      invoke('monitor_get_config'),
      invoke('pet_get_custom_skins').catch(() => []),
    ]);
    customSkins = Array.isArray(skins) ? skins : [];
    state = {
      servers: Array.isArray(cfg?.servers) ? cfg.servers : [],
      active_server_id: cfg?.active_server_id || null,
      always_on_top: cfg?.always_on_top !== false,
      autostart: cfg?.autostart === true,
      theme: cfg?.theme || 'system',
      opencode_desktop_path: cfg?.opencode_desktop_path || '',
      opencode_cli_path: cfg?.opencode_cli_path || '',
      pet_skin_id: cfg?.pet_skin_id || BUILTIN_SKIN_ID,
      pet_scale: Number.isFinite(Number(cfg?.pet_scale)) ? Number(cfg.pet_scale) : 1,
      pet_show_bubble: cfg?.pet_show_bubble !== false,
      pet_show_hover: cfg?.pet_show_hover !== false,
      pet_bubble_font_size: normalizeFontSize(cfg?.pet_bubble_font_size),
      pet_hover_font_size: normalizeFontSize(cfg?.pet_hover_font_size),
      pet_idle_play_secs: normalizeIdlePlaySecs(cfg?.pet_idle_play_secs),
    };
    applyTheme(state.theme);
    syncDisplayControls();
    themeEl.value = state.theme;
    desktopPathEl.value = state.opencode_desktop_path;
    cliPathEl.value = state.opencode_cli_path;
    render();
    renderSkins();
    await refreshUpdateInfo();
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
      desktopPathEl.placeholder = hints.desktop;
      desktopPathEl.title = hints.desktop;
    } else {
      desktopPathEl.placeholder = '未找到，可手动填写路径';
    }
    if (hints?.cli) {
      cliPathEl.placeholder = hints.cli;
      cliPathEl.title = hints.cli;
    } else {
      cliPathEl.placeholder = '未找到，可手动填写路径';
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
  alwaysOnTopAppearanceEl.checked = state.always_on_top;
  setStatus('窗口置顶将在保存设置后生效', '');
});

alwaysOnTopAppearanceEl.addEventListener('change', () => {
  state.always_on_top = alwaysOnTopAppearanceEl.checked;
  alwaysOnTopEl.checked = state.always_on_top;
  setStatus('窗口置顶将在保存设置后生效', '');
});

autostartEl.addEventListener('change', () => {
  state.autostart = autostartEl.checked;
  setStatus('开机自启动将在保存设置后生效', '');
});

// ---------- 版本与更新 ----------

function formatVersion(value) {
  const text = String(value ?? '').trim();
  if (!text) return '—';
  return /^(v|V)/.test(text) ? text : `v${text}`;
}

function formatBytes(bytes) {
  const size = Number(bytes);
  if (!Number.isFinite(size) || size <= 0) return '';
  if (size >= 1024 * 1024) return `${(size / 1024 / 1024).toFixed(1)} MB`;
  if (size >= 1024) return `${(size / 1024).toFixed(1)} KB`;
  return `${Math.round(size)} B`;
}

function setUpdateStatus(message, kind) {
  updateStatusEl.textContent = message || '';
  updateStatusEl.className = 'option-desc' + (kind ? ` ${kind}` : '');
}

// 进度阶段对应的文字（同时用于进度条下方与状态行）
function updateStageText(progress) {
  const stage = progress?.stage || 'downloading';
  if (stage === 'verifying') return '正在校验更新包完整性…';
  if (stage === 'installing') return '正在安装更新，应用即将自动重启…';
  const total = Number(progress?.total) || 0;
  const downloaded = Number(progress?.downloaded) || 0;
  const percent = total > 0 ? Math.min(100, Math.round((downloaded / total) * 100)) : 0;
  const size = total > 0
    ? `${formatBytes(downloaded)} / ${formatBytes(total)}`
    : formatBytes(downloaded);
  return `正在下载更新…${size ? ` ${size}` : ''}${total > 0 ? `（${percent}%）` : ''}`;
}

function renderUpdate() {
  const info = updateInfo;
  appVersionEl.textContent = formatVersion(info?.current_version);

  checkUpdateBtn.disabled = updateChecking || updateInstalling || !invoke;
  checkUpdateBtn.textContent = updateChecking ? '检查中…' : '检查更新';

  // 下载/安装进度条
  if (updateInstalling && updateProgress) {
    updateProgressEl.hidden = false;
    const stage = updateProgress.stage || 'downloading';
    const total = Number(updateProgress.total) || 0;
    const downloaded = Number(updateProgress.downloaded) || 0;
    const percent = total > 0 ? Math.min(100, Math.round((downloaded / total) * 100)) : 0;
    updateProgressBarEl.style.width = `${stage === 'downloading' ? percent : 100}%`;
    updateProgressTextEl.textContent = updateStageText(updateProgress);
  } else {
    updateProgressEl.hidden = true;
  }

  // 新版本详情（更新说明用 textContent 渲染，避免 Markdown/HTML 注入）
  const hasUpdate = Boolean(info?.checked && info?.has_update);
  updateDetailsEl.hidden = !hasUpdate;
  if (hasUpdate) {
    const assetName = info.asset_name || '未找到当前平台的更新包';
    const sizeText = formatBytes(info.asset_size);
    updateVersionLineEl.textContent =
      `${formatVersion(info.latest_version)} · ${assetName}${sizeText ? ` · ${sizeText}` : ''}`;
    const hint = info.install_hint || '';
    updateHintEl.hidden = !hint;
    updateHintEl.textContent = hint;
    updateNotesEl.hidden = !info.release_notes;
    updateNotesEl.textContent = info.release_notes || '';
    installUpdateBtn.hidden = !info.can_install;
    installUpdateBtn.disabled = updateInstalling || !invoke;
  }

  // 状态行
  if (updateError) {
    setUpdateStatus(updateError, 'err');
  } else if (updateInstalling) {
    setUpdateStatus(updateProgress ? updateStageText(updateProgress) : '正在准备更新…');
  } else if (updateChecking) {
    setUpdateStatus('正在检查更新…');
  } else if (info?.checked) {
    if (hasUpdate) {
      setUpdateStatus(
        info.can_install
          ? `发现新版本 ${formatVersion(info.latest_version)}，可一键下载安装`
          : `发现新版本 ${formatVersion(info.latest_version)}，当前环境无法自动安装（见下方提示）`,
        'ok',
      );
    } else {
      setUpdateStatus(`已是最新版本（${formatVersion(info.latest_version)}），检查时间：${info.checked_at || '—'}`, 'ok');
    }
  } else {
    setUpdateStatus('应用启动时会静默检查一次更新，也可以在这里手动检查');
  }
}

async function refreshUpdateInfo() {
  if (!invoke) return;
  try {
    updateInfo = await invoke('pet_get_update_info');
  } catch {
    // 后端不可用时保持初始占位状态
  }
  renderUpdate();
}

checkUpdateBtn.addEventListener('click', async () => {
  if (!invoke || updateChecking || updateInstalling) return;
  updateChecking = true;
  updateError = '';
  renderUpdate();
  try {
    updateInfo = await invoke('pet_check_update');
  } catch (e) {
    updateError = `检查更新失败：${e}`;
  } finally {
    updateChecking = false;
    renderUpdate();
  }
});

installUpdateBtn.addEventListener('click', async () => {
  if (!invoke || updateInstalling || updateChecking) return;
  updateInstalling = true;
  updateError = '';
  updateProgress = {
    stage: 'downloading',
    downloaded: 0,
    total: Number(updateInfo?.asset_size) || 0,
  };
  renderUpdate();
  try {
    await invoke('pet_install_update');
    // 成功后后端会退出并重启应用；保持“正在安装”状态直到窗口随进程关闭
    updateProgress = {
      stage: 'installing',
      downloaded: updateProgress.total,
      total: updateProgress.total,
    };
    renderUpdate();
  } catch (e) {
    updateInstalling = false;
    updateProgress = null;
    updateError = `安装更新失败：${e}`;
    renderUpdate();
  }
});

openReleaseBtn.addEventListener('click', () => {
  const url = updateInfo?.release_url;
  if (!url || !invoke) return;
  invoke('pet_open_url', { url }).catch((e) => {
    updateError = `打开发布页面失败：${e}`;
    renderUpdate();
  });
});

petScaleEl.addEventListener('input', () => {
  const value = Math.min(2, Math.max(0.5, Number(petScaleEl.value) || 1));
  state.pet_scale = value;
  petScaleValueEl.textContent = formatScalePercent(value);
  setStatus('宠物大小预览（保存设置后生效）', '');
});

petBubbleFontEl.addEventListener('input', () => {
  const value = normalizeFontSize(petBubbleFontEl.value);
  state.pet_bubble_font_size = value;
  petBubbleFontValueEl.textContent = `${value}px`;
  setStatus('顶部状态气泡字号预览（保存设置后生效）', '');
});

petHoverFontEl.addEventListener('input', () => {
  const value = normalizeFontSize(petHoverFontEl.value);
  state.pet_hover_font_size = value;
  petHoverFontValueEl.textContent = `${value}px`;
  setStatus('悬停信息弹窗字号预览（保存设置后生效）', '');
});

idlePlaySecsEl.addEventListener('input', () => {
  const value = normalizeIdlePlaySecs(idlePlaySecsEl.value);
  state.pet_idle_play_secs = value;
  idlePlaySecsValueEl.textContent = formatIdlePlaySecs(value);
  setStatus('空闲玩耍间隔预览（保存设置后生效）', '');
});

petBubbleEl.addEventListener('change', () => {
  state.pet_show_bubble = petBubbleEl.checked;
  setStatus('顶部状态气泡将在保存设置后生效', '');
});

petHoverEl.addEventListener('change', () => {
  state.pet_show_hover = petHoverEl.checked;
  setStatus('悬停信息弹窗将在保存设置后生效', '');
});

// 右键菜单/托盘切换置顶后，同步已打开设置页的复选框
let unlistenTopmost = null;
// 启动静默检查完成 / 下载安装进度：实时同步设置页的更新区块
let unlistenUpdateInfo = null;
let unlistenUpdateProgress = null;
if (listen) {
  listen('topmost-changed', (event) => {
    const pinned = event.payload?.always_on_top;
    if (typeof pinned === 'boolean') {
      state.always_on_top = pinned;
      syncDisplayControls();
    }
  })
    .then((unlisten) => {
      unlistenTopmost = unlisten;
    })
    .catch(() => {});
  listen('update-info', (event) => {
    const payload = event?.payload;
    if (!payload || typeof payload !== 'object') return;
    updateInfo = payload;
    if (!updateChecking && !updateInstalling) renderUpdate();
  })
    .then((unlisten) => {
      unlistenUpdateInfo = unlisten;
    })
    .catch(() => {});
  listen('update-progress', (event) => {
    const payload = event?.payload;
    if (!payload || typeof payload !== 'object') return;
    updateProgress = payload;
    updateInstalling = true;
    renderUpdate();
  })
    .then((unlisten) => {
      unlistenUpdateProgress = unlisten;
    })
    .catch(() => {});
}
window.addEventListener('beforeunload', () => {
  for (const unlisten of [unlistenTopmost, unlistenUpdateInfo, unlistenUpdateProgress]) {
    try {
      if (typeof unlisten === 'function') unlisten();
    } catch {
      // 忽略卸载阶段的事件注销错误
    }
  }
});

themeEl.addEventListener('change', () => {
  state.theme = themeEl.value;
  // 立即预览主题
  applyTheme(state.theme);
  setStatus('主题预览中（保存后生效）', '');
});

// ---------- 宠物形象交互 ----------

tabButtons.forEach((btn) => {
  btn.addEventListener('click', () => switchTab(btn.dataset.tab));
});

addSkinBtn.addEventListener('click', () => openSkinEditor(null));

skinListEl.addEventListener('change', (e) => {
  const target = e.target;
  if (target.name !== 'active-skin') return;
  state.pet_skin_id = target.value;
  renderSkins();
  setStatus('已切换宠物形象（记得保存）', '');
});

skinListEl.addEventListener('click', (e) => {
  const btn = e.target.closest('[data-skin-action]');
  if (!btn) return;
  const action = btn.dataset.skinAction;
  const skinId = btn.dataset.skinId;
  if (action === 'preview') {
    // 内置形象只读预览；自定义形象若走 preview 也进入只读模式
    const skin =
      skinId === BUILTIN_SKIN_ID
        ? BUILTIN_SKIN
        : customSkins.find((entry) => entry.id === skinId);
    if (skin) openSkinEditor(skin, { readonly: true });
  } else if (action === 'edit') {
    const skin = customSkins.find((entry) => entry.id === btn.dataset.skinId);
    if (skin) openSkinEditor(skin);
  }
});

skinEditorEl.addEventListener('click', (e) => {
  const tab = e.target.closest('[data-editor-tab]');
  if (!tab) return;
  const next = tab.dataset.editorTab;
  if (!next || next === editorTab) return;
  editorTab = next;
  renderEditorStates();
});

skinStateGridEl.addEventListener('change', async (e) => {
  const input = e.target;
  const stateId = input.dataset?.stateUpload;
  if (!stateId) return;
  const file = input.files && input.files[0];
  input.value = '';
  if (!file) return;
  setEditorStatus('正在处理图片…', '');
  try {
    editorImages[stateId] = await fileToSkinDataUrl(file);
    renderEditorStates();
    setEditorStatus('图片已更新，点击“保存形象”生效', '');
  } catch (err) {
    setEditorStatus(`图片处理失败：${err?.message || err}`, 'err');
  }
});

skinStateGridEl.addEventListener('click', (e) => {
  const btn = e.target.closest('[data-state-clear]');
  if (!btn) return;
  const stateId = btn.dataset.stateClear;
  delete editorImages[stateId];
  renderEditorStates();
  setEditorStatus('已清除该状态图片（点击“保存形象”生效）', '');
});

skinEditorSaveBtn.addEventListener('click', async () => {
  const name = skinNameInputEl.value.trim() || '自定义形象';
  if (Object.keys(editorImages).length === 0) {
    setEditorStatus('请至少上传一个状态的图片', 'err');
    return;
  }
  skinEditorSaveBtn.disabled = true;
  setEditorStatus('正在保存形象…', '');
  try {
    const saved = await invoke('pet_save_custom_skin', {
      skin: {
        id: editorSkinId || '',
        name,
        images: { ...editorImages },
      },
    });
    customSkins = Array.isArray(saved) ? saved : customSkins;
    closeSkinEditor();
    renderSkins();
    setStatus('自定义形象已保存', 'ok');
  } catch (e) {
    setEditorStatus(`保存失败：${e}`, 'err');
  } finally {
    skinEditorSaveBtn.disabled = false;
  }
});

skinEditorDeleteBtn.addEventListener('click', async () => {
  if (!editorSkinId) return;
  if (!window.confirm('确定删除这套自定义形象吗？删除后无法恢复。')) return;
  const deletedId = editorSkinId;
  skinEditorDeleteBtn.disabled = true;
  try {
    const remaining = await invoke('pet_delete_custom_skin', { id: deletedId });
    customSkins = Array.isArray(remaining) ? remaining : customSkins;
    if (state.pet_skin_id === deletedId) {
      state.pet_skin_id = BUILTIN_SKIN_ID;
    }
    closeSkinEditor();
    renderSkins();
    setStatus('已删除自定义形象', 'ok');
  } catch (e) {
    setEditorStatus(`删除失败：${e}`, 'err');
  } finally {
    skinEditorDeleteBtn.disabled = false;
  }
});

// 鸣谢链接：通过后端在系统浏览器打开，避免设置窗口自身导航到外部页面
const creditLinkEl = document.querySelector('.skin-editor-credit a[data-external-link]');
if (creditLinkEl) {
  creditLinkEl.addEventListener('click', (e) => {
    e.preventDefault();
    invoke('pet_open_url', { url: creditLinkEl.href }).catch((err) => {
      setStatus(`打开链接失败：${err}`, 'err');
    });
  });
}

skinEditorCancelBtn.addEventListener('click', closeSkinEditor);
skinEditorCloseBtn.addEventListener('click', closeSkinEditor);
skinEditorEl.addEventListener('mousedown', (e) => {
  if (e.target === skinEditorEl) closeSkinEditor();
});
document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape' && !skinEditorEl.hidden) closeSkinEditor();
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
      autostart: Boolean(state.autostart),
      theme: state.theme || 'system',
      opencode_desktop_path: desktopPathEl.value || '',
      opencode_cli_path: cliPathEl.value || '',
      pet_skin_id: state.pet_skin_id || BUILTIN_SKIN_ID,
      pet_scale: Math.min(2, Math.max(0.5, Number(state.pet_scale) || 1)),
      pet_show_bubble: Boolean(state.pet_show_bubble),
      pet_show_hover: Boolean(state.pet_show_hover),
      pet_bubble_font_size: normalizeFontSize(state.pet_bubble_font_size),
      pet_hover_font_size: normalizeFontSize(state.pet_hover_font_size),
      pet_idle_play_secs: normalizeIdlePlaySecs(state.pet_idle_play_secs),
    };
    const saved = await invoke('monitor_save_config', { config: payload });
    state = {
      servers: Array.isArray(saved?.servers) ? saved.servers : [],
      active_server_id: saved?.active_server_id || null,
      always_on_top: saved?.always_on_top !== false,
      autostart: saved?.autostart === true,
      theme: saved?.theme || 'system',
      opencode_desktop_path: saved?.opencode_desktop_path || '',
      opencode_cli_path: saved?.opencode_cli_path || '',
      pet_skin_id: saved?.pet_skin_id || BUILTIN_SKIN_ID,
      pet_scale: Number.isFinite(Number(saved?.pet_scale)) ? Number(saved.pet_scale) : 1,
      pet_show_bubble: saved?.pet_show_bubble !== false,
      pet_show_hover: saved?.pet_show_hover !== false,
      pet_bubble_font_size: normalizeFontSize(saved?.pet_bubble_font_size),
      pet_hover_font_size: normalizeFontSize(saved?.pet_hover_font_size),
      pet_idle_play_secs: normalizeIdlePlaySecs(saved?.pet_idle_play_secs),
    };
    syncDisplayControls();
    themeEl.value = state.theme;
    desktopPathEl.value = state.opencode_desktop_path;
    cliPathEl.value = state.opencode_cli_path;
    applyTheme(state.theme);
    render();
    renderSkins();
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
