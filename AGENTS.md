# AGENTS.md — OpenCode Pets AI Development Constraints

This document constrains AI Agents making code changes in this repository. Shared architectural rules live in `ARCHITECTURE.md` and are not repeated here.

Repository: `/home/ubuntu/Workspace/opencode_pets`

## Role

Implement `opencode_monitor` as a read-only client terminal for an already-running OpenCode background server, and connect it to a Tauri desktop frontend that renders a floating electronic pet driven by monitor state.

## Constraints

- `opencode_monitor` connects only to an already-running OpenCode background server (runtime state file / `opencode service status` / user-configured profile URL). Never start/stop/restart/proxy the OpenCode background server from the monitor crate or backend. The explicit “打开 OpenCode” action may only spawn the user-facing Desktop client or a terminal running the CLI as a client.
- All data via OpenCode API. Never read `~/.local/share/opencode/opencode.db` directly.
- Read-only monitoring. Never send control commands to the OpenCode server.
- Frontend must not bypass Tauri commands to access the OpenCode server directly.
- Auto-discovered port is dynamic. Never hardcode the OpenCode server port.
- The always-visible UI is the floating pet body only (frameless, transparent, always-on-top window). Do not reintroduce dashboards, headers, backgrounds, or settings controls into the pet page; auxiliary UI belongs in the settings or logs windows opened from the right-click menu. The right-click menu is its own transparent `menu` popup window (`menu.html`), not a native popup menu.
- Keep multi-server awareness: config stores a server list with stable IDs; monitoring commands take optional `serverId`, SSE payloads carry `server_id`. Do not collapse config back to a single hardcoded endpoint.
- Settings are persisted in `$XDG_CONFIG_HOME/opencode-pets/config.json` (default `~/.config/opencode-pets/config.json`); never log passwords.

## Coding Standards

- Rust edition 2024.
- Public APIs need doc comments (`///`). Complex logic needs inline comments explaining **why**.
- Error handling: `thiserror` for dedicated error types (e.g. `MonitorError`). No `.unwrap()` / `.expect()` in library code.
- Logging: `tracing` in `opencode_monitor`; `crate::logging` in `src-tauri`. No `println!` debugging in commits.
- Run `cargo fmt --all` before commit; run `cargo clippy --all-targets -- -D warnings` before build.
- Tauri command names use `monitor_` or `pet_` prefix (`monitor_init`, `pet_open_settings`).
- Frontend styles self-contained, no external CDN (offline-first); no inline scripts (CSP `default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; img-src 'self' data:; media-src 'self'`). `'wasm-unsafe-eval'` exists solely for the bundled libav.js WebM decoder; do not add remote scripts, `unsafe-eval`, or network-loaded WASM/decoders.
- Always-on-top under WSLg: Linux X11/Wayland always-on-top hints do not reach the Windows host, so `always_on_top.rs` starts a hidden Windows PowerShell watcher (`wslg_topmost.ps1`) that applies `WS_EX_TOPMOST` to the `msrdc.exe` `RAIL_WINDOW`s titled `OpenCode Pets` / `OpenCode Pets Menu`. Keep that script ASCII-only (Windows PowerShell 5.1 reads BOM-less scripts as ANSI), never let it activate/steal focus, and clear topmost when the setting is disabled or the app exits.
- Pet animations: only the built-in WebM/GIF assets drive state motion — do not add aura/glow, emoji badges, `z Z`, or CSS-simulated motion effects to the pet body; state color belongs only to the status bubble edge. The built-in DeepSeek skin plays its bundled VP9+alpha WebM animations through `src/webm-player.js` + `src/vendor/libav/` (libav.js 6.11.9, LGPL-2.1) on a `<canvas>` driven by the backend's `pet-anim-tick` events (`anim.rs`); do not revert to native `<video>` (Range/alpha issues) or CDN decoders. Keep the GIF fallback working, and keep libav.js notices/licenses updated when upgrading. The pet character art lives in `src/assets/` and decoder files in `src/vendor/` as bundled local assets.
- `打开 OpenCode` (menu item and double-clicking the pet) is Desktop-first with CLI-in-terminal fallback only (see `launcher.rs`); do not turn it back into opening the web UI in a browser, and do not report failure unless both paths fail. Left-button drag starts only after a small pointer movement threshold so double-click remains reliable.
- Pet behavior must stay a mutually exclusive big-state machine (`behavior-*` classes derived by `behaviorForState`); do not split into overlapping state flags.
- Commit messages: `<type>: <description>` in Chinese, e.g. `feat(monitor): add server discovery module`.

## OpenCode Server Interaction

- Discovery: read `$XDG_STATE_HOME/opencode/service.json` `url`; fallback to `opencode service status` stdout. A configured server profile with non-empty `url` overrides discovery.
- Auth: password from selected profile, else read `"password"` from `~/.config/opencode/service.json`.
- Fetch: only read conversation list/status and best-effort latest active-session messages via OpenCode v2 API. HTTP polling as fallback; SSE (`GET /api/event`) for realtime. Message-detail failures must degrade to coarse state, never disconnect the pet.
- Degradation: on network error, auth failure, or server not running, show `disconnected` pet behavior and keep polling. Never crash or block the Tauri main thread.

## Documentation Consistency (Enforced)

When an implementation change affects **architecture**, the agent must update `ARCHITECTURE.md` and the relevant file under `doc/` in the same change set. Architecture-affecting changes include:

- Adding, removing, or renaming a component (e.g. new sub-module in `opencode_monitor`, new Tauri command, new window/page).
- Changing the communication protocol or path between components (e.g. HTTP polling to WebSocket, new Tauri event, native menu IDs).
- Changing how `opencode_monitor` integrates with the OpenCode server (e.g. new discovery method, new auth mechanism, new API endpoint).
- Changing the data model boundary (e.g. new field in `Conversation`/`MonitorState`/`AppConfig`, new direction of data flow).
- Adding or removing a security boundary or red line.

Non-architecture changes (e.g. fixing a bug inside one function, adjusting CSS colors) do not require document updates, but if unsure, prefer updating the document.

## Prohibited

1. Do not start an OpenCode server subprocess inside `opencode_monitor`.
2. Do not directly open/read `~/.local/share/opencode/opencode.db`.
3. Do not let frontend bypass Tauri commands to access the OpenCode server.
4. Do not use `.unwrap()` / `.expect()` in library code.
5. Do not hardcode the OpenCode server port.
6. Do not expand architecture boundaries (e.g. bidirectional control, remote monitoring) without first updating `ARCHITECTURE.md` and syncing `doc/`.
