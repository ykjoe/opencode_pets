// 右键菜单窗口逻辑：点击条目执行动作，失焦 / Esc / 点击外部时隐藏

import { getTauriAPI } from './tauri.js';
import { loadTheme } from './theme.js';

const { invoke, listen } = getTauriAPI();

const menuEl = document.getElementById('pet-menu');

// 记录显示时刻，避免窗口刚显示时的偶发 blur 立即关闭菜单
let shownAt = performance.now();

function hideMenu() {
  if (!invoke) return;
  Promise.resolve(invoke('pet_hide_menu')).catch(() => {});
}

loadTheme(invoke);

if (listen) {
  listen('menu-shown', () => {
    shownAt = performance.now();
    // 每次弹出前刷新主题，确保设置修改后立即生效
    loadTheme(invoke);
  }).catch(() => {});
  listen('config-changed', () => loadTheme(invoke)).catch(() => {});
}

menuEl.addEventListener('click', (e) => {
  const item = e.target.closest('[data-action]');
  if (!item) return;
  if (!invoke) {
    hideMenu();
    return;
  }
  invoke('pet_menu_action', { action: item.dataset.action }).catch(() => hideMenu());
});

// 点击菜单卡片外的透明边缘区域关闭
document.addEventListener('mousedown', (e) => {
  if (!menuEl.contains(e.target)) hideMenu();
});

// 失焦（点击了其他窗口/桌面）关闭
window.addEventListener('blur', () => {
  if (performance.now() - shownAt > 250) hideMenu();
});

document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') hideMenu();
});

// 在菜单上再次右键：阻止默认菜单并关闭
document.addEventListener('contextmenu', (e) => {
  e.preventDefault();
  hideMenu();
});

document.addEventListener('wheel', (e) => e.preventDefault(), { passive: false });
