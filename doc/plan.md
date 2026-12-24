# Milestones and Plan

## Done

- `opencode_monitor` crate: runtime-state-file + CLI discovery, Basic auth, HTTP polling, SSE subscription, integration test against local server.
- Tauri backend commands, SSE forwarding event with generation-based resubscription, config module, logging module.
- Floating pet window: frameless, transparent, always-on-top, skip-taskbar; pet-only UI with behavior animations for idle/working/busy/tool/waiting/error/disconnected; drag support.
- Right-click context menu window at cursor (设置, 查看日志, 刷新状态, 打开 OpenCode, 隐藏宠物, 退出) and system tray (显示宠物, 设置, 退出).
- Settings window: server list config (auto-discovery plus multiple named servers with URL/password overrides, active selection, add/delete/save).
- Logs window: live log viewer.
- Runtime diagnostics: in-memory + file logging with frontend log forwarding.
- Multi-server plumbing (optional `serverId` on monitor commands, `server_id` in SSE payload) prepared for future multi-pet display.

## Next

- Multi-pet display in a single floating window (one pet per configured server, polling/SSE routed by `server_id`).
- Replace emoji pet with a DeepSeek “大肥鱼” animated character (CSS/SVG, offline-first).
- Packaging/installer (`tauri build`) when requested.
- Richer pet reactions driven by additional SSE event types.
- Optional log level filtering and retention.
