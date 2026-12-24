// Tauri v2 全局 API 获取工具（app.withGlobalTauri=true 时注入 window.__TAURI__）
export function getTauriAPI() {
  const tauri = window.__TAURI__;
  if (!tauri) {
    console.error('[OpenCode Pets] window.__TAURI__ 未定义 - 检查 tauri.conf.json 的 app.withGlobalTauri');
    return { invoke: null, listen: null };
  }

  return {
    invoke: tauri.core?.invoke || tauri.invoke || null,
    listen: tauri.event?.listen || tauri.listen || null,
  };
}
