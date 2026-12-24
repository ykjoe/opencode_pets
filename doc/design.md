# Design Details

## Product Shape

- The only always-visible UI is the pet body inside a frameless, transparent, always-on-top, taskbar-less window (160×160). No header, dashboard, panels, or background decoration. The pet has no taskbar entry; only the tray icon represents the app. Settings/logs windows are normal taskbar windows.
- All actions are in a right-click popup menu on the pet: 设置…, 查看日志, 刷新状态, 打开 OpenCode, 隐藏宠物, 退出.
- The context menu is its own pre-created hidden transparent window (`menu`, `menu.html`, 210×228, always-on-top, no decorations/taskbar), shown at the actual click point and clamped only when necessary to the work area of the monitor containing that point. It is NOT a native popup menu (GTK closed native popups on right-button release and misplaced them under scaling). It hides on blur (250 ms post-show guard), Esc, clicking the transparent margin, right-click, or any action click.
- Settings and logs open as separate normal decorated windows (`settings.html`, `logs.html`) created lazily by the Rust backend.
- Hiding the pet hides the main window; the system tray icon's left click restores it, and its right-click menu is identical to the pet context menu: 设置… / 查看日志 / 刷新状态 / 打开 OpenCode / 隐藏宠物 / 退出.

## Configuration File

- Path: `$XDG_CONFIG_HOME/opencode-pets/config.json` (default `~/.config/opencode-pets/config.json`; Windows uses `%APPDATA%`). Written with `0600` on Unix.
- Schema:
  ```json
  {
    "servers": [
      { "id": "srv-...", "name": "Local", "url": "", "password": "" }
    ],
    "active_server_id": null,
    "always_on_top": true,
    "theme": "system",
    "opencode_desktop_path": "",
    "opencode_cli_path": ""
  }
  ```
- `active_server_id = null` (or referencing a deleted server) means the auto-discovered local OpenCode is selected.
- `always_on_top` (default `true`) is applied to the main pet window via `set_always_on_top` on startup and on save, and gates the periodic topmost watchdog (`always_on_top.rs`, 600 ms, Windows `SetWindowPos(HWND_TOPMOST, SWP_NOACTIVATE)`, Linux GTK `keep_above` + `raise`, macOS `set_always_on_top`) that re-asserts topmost above other windows without stealing focus.
- `theme` is `system | light | dark` (default `system`); applied via CSS `data-theme` on menu/settings/logs pages and `window.set_theme` for native decorations.
- `opencode_desktop_path` / `opencode_cli_path` are trimmed; blank means auto-guess on `打开 OpenCode`. Desktop path may be an executable, an install directory, or a `.app` bundle / Windows shortcut; CLI path may be a full path or a command name resolved through `PATH`.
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

The pet is the stylized “大肥鱼” DeepSeek 娘 fan-art character (blue long hair, whale fin ears and tail, dark-blue/white maid dress) bundled locally as `src/assets/deepseek.webp` (source: `https://xn--pssy23gqgbz2d718b.com/assets/portraits/deepseek.webp`, resized to 450×800 WebP for offline use). The state machine stays mutually exclusive: exactly one `behavior-*` class is applied, switching character animation, glow/aura, badge and filter.

| Behavior | Condition from `MonitorState` | Badge | Motion / visual |
|----------|------------------------------|-------|-----------------|
| `disconnected` | command failed / `connected == false` | — | grey desaturated, slow sway |
| `error` | any conversation `status == "error"` | 💢 | red shake + pulsing red aura/glow |
| `busy` | `active_conversations >= 3` | 💫 | fast wobble + aura pulse |
| `tool` | any conversation `status == "tool_calling"` | rotating 🔧 | tilting |
| `waiting` | any conversation `status == "waiting_input"` | ❓ | hopping + aura pulse |
| `working` | `active_conversations >= 1` | ✨ | bounce + green aura/glow |
| `idle` | otherwise | — | slow float + `z Z` |

Hover tooltip shows behavior text, active/total counts, and server URL. Notices (temporary bubble) are used for menu action failures.

## Backend Commands

Monitoring (all take optional `serverId`; `null` = auto-discovery):
- `monitor_init` / `monitor_poll_state`: resolve, authenticate, poll full state. Every step is logged.
- `monitor_get_conversations`: poll and return conversations.
- `monitor_subscribe_events`: background thread consuming SSE and emitting `monitor-event` with `{ server_id, event }`; reconnects every 5 seconds. Generation counter (`SSE_GENERATION`) invalidates previous threads on re-subscribe.
- `monitor_unsubscribe_events`: increments generation to stop old threads.

Config:
- `monitor_get_config`: returns `AppConfig`.
- `monitor_save_config`: normalizes + saves; applies always-on-top (including watchdog enable/disable), taskbar flags and native theme to windows; emits `config-changed` to all windows.
- `monitor_probe_server(server_id?)`: returns `ServerProbe { server_url, server_version, connected, error }`; never errors on connection failure so the settings table can show status.

Pet/window:
- `pet_show_context_menu`: positions and focuses the `menu` window at the cursor.
- `pet_hide_menu`: hides the `menu` window.
- `pet_menu_action(action)`: hides the `menu` window and performs `settings` / `logs` / `refresh` / `open_opencode` / `hide` / `quit`.
- `pet_start_dragging`: starts window drag.
- `pet_hide`, `pet_quit`.
- `pet_open_settings`, `pet_open_logs`: show/focus or lazily create `settings`/`logs` windows on a separate thread (avoids Windows WebView2 sync-command deadlock).
- `pet_get_launch_hints`: returns `{ desktop, cli }` guessed paths for settings placeholders (lookup only, never spawns).
- `pet_open_opencode`: launches OpenCode client: Desktop first (configured `opencode_desktop_path`, else guessed), then CLI in a new terminal window (configured `opencode_cli_path`, else guessed); returns error only if both fail. Does not depend on the monitored server being reachable and does not open a browser.
  - Desktop guesses: Windows `%LOCALAPPDATA%\\Programs\\ai.opencode.desktop\\opencode-desktop.exe` and similar Program Files/`opencode-desktop` paths; macOS `/Applications/OpenCode.app`; Linux `opencode-desktop` in PATH plus common dirs; WSL scans `/mnt/c/Users/*/AppData/Local/Programs/...`.
  - CLI guesses: `~/.opencode/bin/opencode`, `~/.local/bin/opencode`, `~/.bun/bin/opencode`, `/usr/local/bin/opencode`, `/usr/bin/opencode`, PATH; Windows `%USERPROFILE%\\.opencode\\bin\\opencode.exe`, `%APPDATA%\\npm\\opencode.cmd`, PATH with PATHEXT.
  - Terminal launch: Linux uses `$TERMINAL`, then `x-terminal-emulator`, `gnome-terminal`, `kgx`, `konsole`, `xfce4-terminal`, `mate-terminal`, `lxterminal`, `alacritty`, `kitty`, `wezterm`, `xterm`; macOS uses `osascript` Terminal; Windows uses `cmd /C start … cmd /K` to open a console window running the CLI.
  - Logs record Desktop attempt failure (WARN) and final both-failed error (ERROR, menu also shows `pet-notice`).

Logging:
- `monitor_log` / `monitor_get_logs` / `monitor_get_log_path`: frontend-to-backend logging and log viewer support.

## Menu & Tray

- Context menu window: label `menu`, page `menu.html`, pre-created hidden via `tauri.conf.json`, shown at the click point. Triggered by `contextmenu` on the pet → `pet_show_context_menu(clientX, clientY, dpr)`; backend computes `main.inner_position + client * dpr` (falling back to `app.cursor_position()`), clamps to the work area of the monitor containing the point, focuses, re-asserts topmost, and sends a `menu-shown` event for the blur guard. The menu window height is 228 logical px so the card fills it exactly (no transparent dead bottom area).
- Menu actions (frontend `data-action`): `settings`, `logs`, `refresh`, `open_opencode`, `hide`, `quit` → `pet_menu_action`.
- Tray IDs: `pet.action.settings`, `pet.action.logs`, `pet.action.refresh`, `pet.action.open_opencode`, `pet.action.hide`, `pet.action.quit`; tray left click shows/focuses `main`; right-click native tray menu has the same entries as the pet menu and dispatches through the same `perform_action` helper.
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

## Settings Window Layout

- Server table: header row (selection, 名称, 地址, 密码, 状态/版本, 操作). First row is the auto-discovered local OpenCode with probed URL/version/status (no separate “auto discover” description card); following rows are editable configured servers. Checked radio + highlighted row = current server. “重新探测” re-probes local discovery.
- 打开 OpenCode: “OpenCode Desktop 地址” and “OpenCode CLI 地址” inputs (`opencode_desktop_path`, `opencode_cli_path`); blank = auto-guess. Their placeholders are filled with the actual guessed path from `pet_get_launch_hints` (the plain path), or a “not found” hint when no candidate exists. Hint explains Desktop-first, CLI-terminal fallback, failure only when both fail.
- Pet & appearance: “窗口置顶” checkbox (`always_on_top`) and “界面主题” select (`system`/`light`/`dark`, live preview).
- Save persists all fields; settings re-renders from normalized backend response and re-probes local discovery.

## Theme

- `theme.js` resolves `system` via `matchMedia('(prefers-color-scheme: light)')` and sets `<html data-theme="light|dark">`; listens for system changes.
- `panel.css` and `menu.css` define CSS variables for dark (default) and light (`:root[data-theme='light']`).
- Menu refreshes theme on every `menu-shown`; logs refresh on `config-changed`; settings previews immediately on select.
- The pet window stays transparent; its background comes from the desktop.

## Future Extension: Multiple Pets in One Floating Window

- Config already stores an ordered `servers` list with stable IDs; commands and SSE payloads are server-ID aware.
- Planned approach when implemented: one pet element per configured server, each with its own polling state and SSE event filter by `server_id`; active/window layout to be designed in this document first.
- Not implemented now.
