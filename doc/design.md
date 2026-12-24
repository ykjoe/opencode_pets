# Design Details

## Product Shape

- The only always-visible UI is the pet body inside a frameless, transparent, always-on-top, taskbar-less window (160×160). No header, dashboard, panels, or background decoration.
- All actions are in a right-click popup menu on the pet: 设置…, 查看日志, 刷新状态, 打开 OpenCode, 隐藏宠物, 退出.
- The context menu is its own pre-created hidden transparent window (`menu`, `menu.html`, 210×276, always-on-top, no decorations/taskbar), shown at the cursor and clamped to the current monitor bounds. It is NOT a native popup menu (GTK closed native popups on right-button release and misplaced them under scaling). It hides on blur (250 ms post-show guard), Esc, clicking the transparent margin, right-click, or any action click.
- Settings and logs open as separate normal decorated windows (`settings.html`, `logs.html`) created lazily by the Rust backend.
- Hiding the pet hides the main window; the system tray icon restores it and offers 显示宠物 / 设置… / 退出.

## Configuration File

- Path: `$XDG_CONFIG_HOME/opencode-pets/config.json` (default `~/.config/opencode-pets/config.json`; Windows uses `%APPDATA%`). Written with `0600` on Unix.
- Schema:
  ```json
  {
    "servers": [
      { "id": "srv-...", "name": "Local", "url": "", "password": "" }
    ],
    "active_server_id": null
  }
  ```
- `active_server_id = null` (or referencing a deleted server) means auto-discovery mode.
- Blank `url` inside a profile uses auto-discovery; blank `password` reads `~/.config/opencode/service.json`.
- `normalize_config`: trims fields, defaults empty name to `OpenCode`, generates unique `srv-<millis>` IDs, strips trailing `/` from URL, rejects non-`http(s)://` URLs, resets dangling `active_server_id` to `null`.

## Connection Channel

- Auto-discovery (dynamic port, never hardcoded):
  1. Read `$XDG_STATE_HOME/opencode/service.json` (default `~/.local/state/opencode/service.json`) field `url`.
  2. Fallback: parse stdout of `opencode service status`.
  - Both failing returns a combined `Discovery` error listing both causes.
- Auth: HTTP Basic Auth, username `opencode`, password from profile or `~/.config/opencode/service.json`.
- Polling endpoints: `GET /api/info`, `GET /api/session`, `GET /api/session/active`.
- Realtime endpoint: `GET /api/event` (SSE). Lines prefixed with `data: ` carry a `ServerEvent` JSON object `{id, type, data}`; `: heartbeat` comments are ignored.

## Status Mapping

- Session present in `/api/session/active` with type `running` -> `ConversationStatus::Running`.
- Otherwise `outcome` of `succeeded`/empty -> `Idle`; `error`/`failed` -> `Error`; anything else -> `Idle`.
- `token_count = input + output`; `last_message_at` from `time.updated` milliseconds.

## Pet Behavior Mapping

| Behavior | Condition from `MonitorState` | Face | Motion |
|----------|------------------------------|------|--------|
| `disconnected` | command failed / `connected == false` | 😢 | grey droop/sway |
| `error` | any conversation `status == "error"` | 😰 | red shake + pulsing aura |
| `busy` | `active_conversations >= 3` | 😵‍💫 | fast wobble + aura pulse |
| `tool` | any conversation `status == "tool_calling"` | 🛠️ | tilting |
| `waiting` | any conversation `status == "waiting_input"` | 🥺 | hopping + aura pulse |
| `working` | `active_conversations >= 1` | 😺 | bounce + green aura |
| `idle` | otherwise | 😴 | slow float + `z Z` |

Hover tooltip shows behavior text, active/total counts, and server URL. Notices (temporary bubble) are used for menu action failures.

## Backend Commands

Monitoring (all take optional `serverId`; `null` = auto-discovery):
- `monitor_init` / `monitor_poll_state`: resolve, authenticate, poll full state. Every step is logged.
- `monitor_get_conversations`: poll and return conversations.
- `monitor_subscribe_events`: background thread consuming SSE and emitting `monitor-event` with `{ server_id, event }`; reconnects every 5 seconds. Generation counter (`SSE_GENERATION`) invalidates previous threads on re-subscribe.
- `monitor_unsubscribe_events`: increments generation to stop old threads.

Config:
- `monitor_get_config`: returns `AppConfig`.
- `monitor_save_config`: normalizes + saves; emits `config-changed` to all windows.

Pet/window:
- `pet_show_context_menu`: positions and focuses the `menu` window at the cursor.
- `pet_hide_menu`: hides the `menu` window.
- `pet_menu_action(action)`: hides the `menu` window and performs `settings` / `logs` / `refresh` / `open_opencode` / `hide` / `quit`.
- `pet_start_dragging`: starts window drag.
- `pet_hide`, `pet_quit`.
- `pet_open_settings`, `pet_open_logs`: show/focus or lazily create `settings`/`logs` windows on a separate thread (avoids Windows WebView2 sync-command deadlock).
- `pet_open_opencode`: resolves current server and opens its web UI in the default browser with Basic Auth userinfo (never logged).

Logging:
- `monitor_log` / `monitor_get_logs` / `monitor_get_log_path`: frontend-to-backend logging and log viewer support.

## Menu & Tray

- Context menu window: label `menu`, page `menu.html`, pre-created hidden via `tauri.conf.json`, shown at cursor (`app.cursor_position()`), clamped by the main window's current monitor size/position, focused, and sent a `menu-shown` event for the blur guard. Triggered by `contextmenu` on the pet → `pet_show_context_menu`.
- Menu actions (frontend `data-action`): `settings`, `logs`, `refresh`, `open_opencode`, `hide`, `quit` → `pet_menu_action`.
- Tray IDs: `pet.show`, `pet.settings`, `pet.quit`; tray left click shows/focuses `main`; dispatched through the same `perform_action` helper.
- `refresh` emits `pet-refresh`; `hide` hides `main`; errors from open actions are logged and emitted as `pet-notice`.

## Logging

- File: `~/.local/state/opencode-pets/pets.log` (respects `XDG_STATE_HOME`).
- In-memory ring buffer: last 2000 lines.
- Repeated identical errors are deduplicated via `log_once`.
- Passwords are never logged.

## Frontend Runtime

- Tauri global API enabled via `app.withGlobalTauri: true`; scripts use `window.__TAURI__.core.invoke` and `window.__TAURI__.event.listen` via shared `tauri.js`.
- Capability `core:default` on windows `main`, `menu`, `settings`, `logs`.
- 5-second polling fallback; SSE events filtered by `server_id` and trigger immediate refresh for relevant types.
- `config-changed` -> reload active server ID, refresh, resubscribe SSE.
- No inline scripts; static module scripts only so CSP `default-src 'self'` holds.

## Future Extension: Multiple Pets in One Floating Window

- Config already stores an ordered `servers` list with stable IDs; commands and SSE payloads are server-ID aware.
- Planned approach when implemented: one pet element per configured server, each with its own polling state and SSE event filter by `server_id`; active/window layout to be designed in this document first.
- Not implemented now.
