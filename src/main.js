import { invoke } from 'https://esm.sh/@tauri-apps/api@2';

const statusEl = document.getElementById('status');
const activeEl = document.getElementById('stat-active');
const totalEl = document.getElementById('stat-total');
const serverEl = document.getElementById('stat-server');
const petFaceEl = document.getElementById('pet-face');
const petMoodEl = document.getElementById('pet-mood');
const petEl = document.getElementById('pet');
const btnRefresh = document.getElementById('btn-refresh');

// 轮询间隔（毫秒），越低延迟越小
const POLL_INTERVAL_MS = 3000;
let pollTimer = null;

async function update() {
  try {
    const state = await invoke('monitor_init');
    statusEl.textContent = '已连接';
    statusEl.className = 'status-indicator connected';
    activeEl.textContent = state.active_conversations;
    totalEl.textContent = state.total_conversations;
    serverEl.textContent = state.server_url || '-';
    updatePet(state);
  } catch (e) {
    statusEl.textContent = '未连接';
    statusEl.className = 'status-indicator disconnected';
    console.error('monitor_init failed:', e);
  }
}

function petForState(state) {
  const conversations = state.conversations || [];
  const active = state.active_conversations || 0;
  const hasError = conversations.some((c) => c.status === 'error');
  const hasWaiting = conversations.some((c) => c.status === 'waiting_input');
  const hasToolCalling = conversations.some((c) => c.status === 'tool_calling');

  if (hasError) {
    return { face: '😰', mood: '压力', color: '#ef4444', cls: 'pet stressed' };
  }
  if (active >= 3) {
    return { face: '😵‍💫', mood: '忙碌', color: '#f59e0b', cls: 'pet busy' };
  }
  if (hasToolCalling) {
    return { face: '🛠️', mood: '调用中', color: '#3b82f6', cls: 'pet' };
  }
  if (active >= 1 || hasWaiting) {
    return { face: '😺', mood: '活跃', color: '#22c55e', cls: 'pet' };
  }
  return { face: '😴', mood: '空闲', color: '#94a3b8', cls: 'pet idle' };
}

function updatePet(state) {
  const { face, mood, color, cls } = petForState(state);
  petFaceEl.textContent = face;
  petMoodEl.textContent = mood;
  petMoodEl.style.color = color;
  petEl.className = cls;
}

function startPoll() {
  if (pollTimer) clearInterval(pollTimer);
  update();
  // 时间监听机制：后台定时轮询，即使用户不操作也实时更新宠物状态
  pollTimer = setInterval(update, POLL_INTERVAL_MS);
}

function stopPoll() {
  if (pollTimer) {
    clearInterval(pollTimer);
    pollTimer = null;
  }
}

btnRefresh.addEventListener('click', update);

// 页面可见性监听：切回标签页时立即刷新一次
document.addEventListener('visibilitychange', () => {
  if (!document.hidden) {
    update();
  }
});

// 初始化
startPoll();

// 卸载时停止轮询
window.addEventListener('beforeunload', stopPoll);
