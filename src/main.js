import { invoke } from 'https://esm.sh/@tauri-apps/api@2';

const statusEl = document.getElementById('status');
const activeEl = document.getElementById('stat-active');
const totalEl = document.getElementById('stat-total');
const serverEl = document.getElementById('stat-server');
const petFaceEl = document.getElementById('pet-face');
const petMoodEl = document.getElementById('pet-mood');
const petEl = document.getElementById('pet');
const btnRefresh = document.getElementById('btn-refresh');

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

function updatePet(state) {
  const conversations = state.conversations || [];
  const active = state.active_conversations || 0;
  const hasError = conversations.some((c) => c.status === 'error');
  const hasWaiting = conversations.some((c) => c.status === 'waiting_input');

  if (hasError) {
    petFaceEl.textContent = '😰';
    petMoodEl.textContent = '压力';
    petMoodEl.style.color = '#ef4444';
    petEl.className = 'pet busy';
  } else if (active >= 3) {
    petFaceEl.textContent = '😵‍💫';
    petMoodEl.textContent = '忙碌';
    petMoodEl.style.color = '#f59e0b';
    petEl.className = 'pet busy';
  } else if (active >= 1 || hasWaiting) {
    petFaceEl.textContent = '😺';
    petMoodEl.textContent = '活跃';
    petMoodEl.style.color = '#22c55e';
    petEl.className = 'pet';
  } else {
    petFaceEl.textContent = '😴';
    petMoodEl.textContent = '空闲';
    petMoodEl.style.color = '#94a3b8';
    petEl.className = 'pet';
  }
}

btnRefresh.addEventListener('click', update);

// 初始化
update();

// 每 10 秒自动轮询
setInterval(update, 10000);
