// 主题工具：支持“跟随系统 / 亮色 / 暗色”，写入 <html data-theme="light|dark">

const media = window.matchMedia('(prefers-color-scheme: light)');
let preference = 'system';

function resolve(pref) {
  if (pref === 'light' || pref === 'dark') return pref;
  return media.matches ? 'light' : 'dark';
}

/** 应用主题偏好（'system' | 'light' | 'dark'），立即生效并持续跟随系统变化。 */
export function applyTheme(pref) {
  preference = pref === 'light' || pref === 'dark' ? pref : 'system';
  const resolved = resolve(preference);
  document.documentElement.dataset.theme = resolved;
  document.documentElement.style.colorScheme = resolved;
}

/** 当前主题偏好。 */
export function getThemePreference() {
  return preference;
}

/** 从后端配置读取并应用主题；失败时保持默认（跟随系统）。 */
export async function loadTheme(invoke) {
  if (!invoke) return;
  try {
    const cfg = await invoke('monitor_get_config');
    applyTheme(cfg?.theme || 'system');
  } catch {
    // 忽略，保持当前主题
  }
}

media.addEventListener('change', () => {
  if (preference === 'system') {
    applyTheme('system');
  }
});
