# Milestones and Plan

## Done

- `opencode_monitor` crate: runtime-state-file + CLI discovery, Basic auth, HTTP polling, SSE subscription, integration test against local server.
- Tauri backend commands, SSE forwarding event with generation-based resubscription, config module, logging module.
- Floating pet window: frameless, transparent, skip-taskbar, dynamic always-on-top (toggle via menu/tray/settings); pet-only UI with a fixed mutually exclusive state machine (idle/working/thinking/coding/terminal/researching/busy/tool/waiting/error/disconnected); built-in DeepSeek 大肥鱼 skin using dsh-pet transparent WebM animations per state (GIF animation fallback when WebM is unsupported); persistent one-line task status bubble directly above the pet; fixed hover info popup directly below the pet; configurable pet size 50%–200% with window layout preserving the pet body's screen position; drag support.
- Finer active-action states driven by OpenCode v2 hooks/API: monitor reads the latest messages for active sessions best-effort to classify `thinking` (reasoning/no first token), `coding` (edit/write tools), `terminal` (shell/execute tools), `researching` (read/grep/web tools), and generic tool/question fallbacks; SSE refresh filters include v2 session/execution/step/reasoning/text/tool/shell/permission events. Built-in skin expanded to 11 distinct dsh-pet WebM/GIF animations; custom skins share the fixed 11-state list with idle/any-image fallback; WebM crop widened vertically to 300×338 for the new clips.
- `打开 OpenCode`: launches OpenCode Desktop first, falls back to opening a terminal running OpenCode CLI; settings fields for both paths with auto-guessing; error only when both fail.
- Right-click context menu window at the exact click point (打开 OpenCode, 查看日志, 刷新状态, 置顶 / 取消置顶, 设置, 隐藏宠物, 退出) and system tray with an identical right-click menu (left click restores the pet); pet window has no taskbar entry while settings/logs keep theirs; periodic topmost watchdog keeps the pet above other windows when 窗口置顶 is enabled.
- Settings window: server table with probed auto-discovered local OpenCode row + configurable servers (URL/password overrides, active selection, add/delete/save), OpenCode Desktop/CLI launch path fields, always-on-top toggle, theme select (system/light/dark).
- 宠物形象 tab: **宠物显示** section (pet size slider, top status bubble and bottom hover popup toggles, window-topmost toggle) and skin cards with built-in DeepSeek skin (no edit button) and custom skins (right-side 编辑 button); editor modal uploads one image per fixed state, saves custom skins to `skins.json` as data URLs, supports deletion, and applies the selected `pet_skin_id` after saving settings.
- Logs window: live log viewer.
- Runtime diagnostics: in-memory + file logging with frontend log forwarding.
- Built-in WebM playback fixed without native `<video>`: bundled libav.js WASM VP9+alpha decoder (`src/vendor/libav/`, LGPL-2.1) demuxes/decodes in-page, converts YUVA420P→RGBA, crops each frame to 300×338 and draws to `<canvas>`; a Rust ~30Hz `pet-anim-tick` clock (`anim.rs`, toggled by `pet_anim_set_active`) drives time-based playback/looping so it works even where WebKitGTK page timers/rAF are suspended. CSP adds `'wasm-unsafe-eval'`; any WASM/load/decode failure falls back to the bundled GIF animations. Node regression tests in `tests/webm-player.test.mjs`.
- SSE long-lived stream fixed by using a dedicated HTTP client with a 10s connect timeout and a 30s per-operation idle/read timeout (no total stream timeout, so the stream is not cut at 10s while stale subscriptions still exit instead of leaking).
- Display polish: independent 8–28px font-size settings for top status bubble and bottom hover popup (no longer tied to pet scale), dynamic window height (reserves only visible bubble/hover areas and grows/shrinks on hover), hover popup shows device name (`Ubuntu-22.04` under WSL / server hostname) instead of IP/URL, and double-clicking the pet opens OpenCode.
- Multi-server plumbing (optional `serverId` on monitor commands, `server_id` in SSE payload) prepared for future multi-pet display.
- Review hardening: async/blocking-pool commands and CLI discovery timeout; topmost promotion gated on `always_on_top` with WSLg watcher restart; active-session API errors propagated and statuses mapped (recent-error window); tolerant SSE parsing; refresh coalescing/sequence guard and SSE/listener cleanup; load-time skin sanitization and config tolerant parsing; Windows cmd quoting and `LOCALAPPDATA` logs; initial layout anchor; pure JS state module with node tests and Rust mock HTTP tests.

## Next

- Multi-pet display in a single floating window (one pet per configured server, polling/SSE routed by `server_id`).
- Packaging/installer (`tauri build`) when requested.
- Optional log level filtering and retention.
