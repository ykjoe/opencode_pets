# AGENT.md — OpenCode Pets AI Development Constraints

This document constrains AI Agents making code changes in this repository. Shared architectural rules live in `ARCHITECTURE.md` and are not repeated here.

Repository: `/home/ubuntu/Workspace/opencode_pets`

## Role

Implement `opencode_monitor` as a read-only client terminal for an already-running OpenCode background server, and connect it to a Tauri desktop frontend that renders an electronic pet driven by monitor state.

## Constraints

- `opencode_monitor` connects only to an already-running OpenCode background server (`opencode service status`). Never start/stop/restart/proxy OpenCode.
- All data via OpenCode API. Never read `~/.local/share/opencode/opencode.db` directly.
- Single-machine local (`127.0.0.1`) only.
- Read-only monitoring. Never send control commands to the OpenCode server.
- Frontend must not bypass Tauri commands to access the OpenCode server directly.
- Port is dynamic. Never hardcode the OpenCode server port.

## Coding Standards

- Rust edition 2024.
- Public APIs need doc comments (`///`). Complex logic needs inline comments explaining **why**.
- Error handling: `thiserror` for dedicated error types (e.g. `MonitorError`). No `.unwrap()` / `.expect()` in library code.
- Logging: `tracing` only. No `println!` debugging in commits.
- Run `cargo fmt --all` before commit; run `cargo clippy --all-targets -- -D warnings` before build.
- Tauri command names use `monitor_` prefix (e.g. `monitor_get_state`).
- Frontend styles self-contained, no external CDN (offline-first).
- Pet animations: CSS / SVG preferred, avoid heavy animation libraries.
- Commit messages: `<type>: <description>` in Chinese, e.g. `feat(monitor): add server discovery module`.

## OpenCode Server Interaction

- Discovery: run `opencode service status`, parse the server URL from stdout.
- Auth: read `"password"` from `~/.config/opencode/service.json`.
- Fetch: only read conversation list/status via OpenCode v2 API or ACP. HTTP polling first; WebSocket/ACP optional later.
- Degradation: on network error, auth failure, or server not running, set `connected: false` and show "disconnected". Never crash or block the Tauri main thread.

## Documentation Consistency (Enforced)

When an implementation change affects **architecture**, the agent must update `ARCHITECTURE.md` and the relevant file under `doc/` in the same change set. Architecture-affecting changes include:

- Adding, removing, or renaming a component (e.g. new sub-module in `opencode_monitor`, new Tauri command).
- Changing the communication protocol or path between components (e.g. HTTP polling to WebSocket, new Tauri event).
- Changing how `opencode_monitor` integrates with the OpenCode server (e.g. new discovery method, new auth mechanism, new API endpoint).
- Changing the data model boundary (e.g. new field in `Conversation`/`MonitorState`, new direction of data flow).
- Adding or removing a security boundary or red line.

Non-architecture changes (e.g. fixing a bug inside one function, adjusting CSS colors) do not require document updates, but if unsure, prefer updating the document.

## Prohibited

1. Do not start an OpenCode server subprocess inside `opencode_monitor`.
2. Do not directly open/read `~/.local/share/opencode/opencode.db`.
3. Do not let frontend bypass Tauri commands to access the OpenCode server.
4. Do not use `.unwrap()` / `.expect()` in library code.
5. Do not hardcode the OpenCode server port.
6. Do not expand architecture boundaries (e.g. bidirectional control, remote monitoring) without first updating `ARCHITECTURE.md` and syncing `doc/`.
