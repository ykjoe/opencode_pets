# Design Details

## Product Shape

- The only always-visible UI is the floating pet stage inside a frameless, transparent, taskbar-less window: a one-line status bubble directly above the pet (hidden by default, shown for 5 seconds every 60 seconds), the pet body itself, and a hover info popup directly below the pet. No header, dashboard, panels, or background decoration. The pet has no taskbar entry; only the tray icon represents the app. Settings/logs windows are normal taskbar windows.
- Window layout is computed by `pet_layout.rs` and mirrored in CSS: top bubble area `ceil(bubble_font × 1.5 + 14)` (0 when hidden) + pet body `152px × pet_scale` + bottom hover area `ceil(hover_font × 4.35 + 26)` (only when enabled and currently visible; the hover popup adds this height on mouseenter and removes it on mouseleave); width `max(260, round(body + 72))`. With default 12px fonts at scale 1.0 the window is 260×184 without the hover popup and 260×263 with it. Font sizes do not scale with the pet. Resizing preserves the pet body's screen center and clamps the window to the monitor work area.
- All actions are in a right-click popup menu on the pet: 打开 OpenCode, 查看日志, 刷新状态, 置顶 / 取消置顶, 设置…, 隐藏宠物, 退出. Double-clicking the pet also opens OpenCode (same Desktop-first / CLI-in-terminal fallback). Left-button dragging starts only after the pointer moves ≥4px so it does not swallow double-clicks; dragging runs through `pet_drag_begin` / `pet_drag_move` / `pet_drag_end`: X11/Windows/macOS move the window via `set_position`, while Wayland/WSLg uses compositor-native `start_dragging()` (the backend detects `GdkWaylandDisplay` and returns `true` from `pet_drag_begin` so manual moves are skipped), triggering the high-priority `drag` (悬空反馈) state; a single click triggers the high-priority `wave` (点击回应) state for one animation cycle.
- The context menu is its own pre-created hidden transparent window (`menu`, `menu.html`, 210×266, always-on-top, no decorations/taskbar), shown at the actual click point and clamped only when necessary to the work area of the monitor containing that point. It is NOT a native popup menu (GTK closed native popups on right-button release and misplaced them under scaling). It hides on blur (250 ms post-show guard), Esc, clicking the transparent margin, right-click, or any action click.
- Settings and logs open as separate normal decorated windows (`settings.html`, `logs.html`) created lazily by the Rust backend.
- Hiding the pet hides the main window; the system tray icon's left click restores it, and its right-click menu is identical to the pet context menu: 打开 OpenCode / 查看日志 / 刷新状态 / 置顶 or 取消置顶 / 设置… / 隐藏宠物 / 退出.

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
    "autostart": false,
    "theme": "system",
    "opencode_desktop_path": "",
    "opencode_cli_path": "",
    "pet_skin_id": "deepseek",
    "pet_scale": 1.0,
    "pet_show_bubble": true,
    "pet_show_hover": true,
    "pet_bubble_font_size": 12,
    "pet_hover_font_size": 12
  }
  ```
- `pet_skin_id` selects the active skin: `deepseek` (built-in) or a custom skin ID from `skins.json`; blank/missing defaults to `deepseek`, and unknown IDs fall back to the built-in skin in the frontend.
- `pet_scale` (default `1.0`, clamped to `0.5–2.0`, rounded to 2 decimals) scales the pet body and the window layout. `pet_show_bubble` / `pet_show_hover` (default `true`) toggle the top single-line status bubble and the bottom hover info popup. `pet_bubble_font_size` / `pet_hover_font_size` (default `12`, clamped to `8–28` and rounded to integer px) independently set those two text areas' font sizes; they are not multiplied by `pet_scale`.
- Custom skins are stored separately in `$XDG_CONFIG_HOME/opencode-pets/skins.json` as an array of `{ "id": "custom-<millis>", "name": "...", "images": { "idle": "data:image/png;base64,...", ... } }` (`0600` on Unix). Keys must be among the fixed states `idle|working|thinking|coding|terminal|researching|tool|waiting|error|disconnected`; images must be PNG/JPEG/WebP/GIF data URLs and a skin must contain at least one image. Built-in `deepseek` is never stored there.
- `active_server_id = null` (or referencing a deleted server) means the auto-discovered local OpenCode is selected.
- `always_on_top` (default `true`) is applied to the main pet window via `set_always_on_top` on startup, on save, and when toggled from the right-click/tray menu (`toggle_topmost`), and gates the periodic topmost watchdog (`always_on_top.rs`, 600 ms, Windows `SetWindowPos(HWND_TOPMOST, SWP_NOACTIVATE)`, Linux GTK `keep_above` + `raise`, macOS `set_always_on_top`) that re-asserts topmost above other windows without stealing focus. Inside WSLg (Weston XWM has no `_NET_WM_STATE_ABOVE`, and WSLg windows are Windows-hosted `RAIL_WINDOW`s of `msrdc.exe`), enabling the toggle also spawns a hidden Windows PowerShell watcher (`wslg_topmost.ps1`, embedded in the binary) that calls `SetWindowPos(HWND_TOPMOST)` on the `RAIL_WINDOW`s titled `OpenCode Pets` / `OpenCode Pets Menu` (with the ` (Ubuntu-…)` suffix) every 250 ms, menu after main, without activating them; disabling kills the watcher and runs a one-shot `HWND_NOTOPMOST` clear, exit kills the watcher, and showing a hidden pet restarts it. Menu/tray toggling persists the new value, rebuilds the tray menu label, emits `topmost-changed` and does not trigger a reconnect.
- `autostart` (default `false`) controls login autostart and is synchronized immediately by `monitor_save_config` (and reconciled in the background on app startup): native Linux writes `$XDG_CONFIG_HOME/autostart/opencode-pets.desktop` (AppImage registers the stable `APPIMAGE` path when available); native Windows writes the `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value `OpenCodePets`; macOS writes `~/Library/LaunchAgents/com.opencodepets.app.plist`; under WSL/WSLg a per-user Windows Task Scheduler logon task (`OpenCodePets`, 5 s delay) runs `wsl.exe -d <distro> --exec "<current exe>"` via the embedded ASCII-only `wslg_autostart.ps1` because Linux XDG autostart does not run at Windows logon. Registration failure is returned to the settings UI without overwriting the saved config; disabling removes the entry and is idempotent.
- `theme` is `system | light | dark` (default `system`); applied via CSS `data-theme` on menu/settings/logs pages and `window.set_theme` for native decorations.
- `opencode_desktop_path` / `opencode_cli_path` are trimmed; blank means auto-guess on `打开 OpenCode`. Desktop path may be an executable, an install directory, or a `.app` bundle / Windows shortcut; CLI path may be a full path or a command name resolved through `PATH`.
- Blank `url` inside a profile uses auto-discovery; blank `password` reads `~/.config/opencode/service.json`.
- `normalize_config`: trims fields, defaults empty name to `OpenCode`, generates unique `srv-<millis>` IDs, strips trailing `/` from URL, rejects non-`http(s)://` URLs, resets dangling `active_server_id` to `null`, defaults blank `pet_skin_id` to `deepseek`, and clamps/normalizes `pet_scale` to `0.5–2.0`.
- Deserialization is tolerant per field: wrong-typed numbers/booleans/strings/theme/server entries fall back to defaults (or are dropped) instead of discarding the whole config file, so a single corrupted field does not lose the server list.
- `skins.json` entries are sanitized on load: invalid/reserved (`deepseek`)/duplicate IDs and unsafe or oversized image data URLs are dropped, names are trimmed/clamped, and empty skins are omitted.

## Connection Channel

- Auto-discovery (dynamic port, never hardcoded):
  1. Read `$XDG_STATE_HOME/opencode/service.json` (default `~/.local/state/opencode/service.json`) field `url`.
  2. Fallback: parse stdout of `opencode service status` (3-second timeout; the child is killed if it hangs).
  - Both failing returns a combined `Discovery` error listing both causes.
- Auth: HTTP Basic Auth, username `opencode`, password from profile or `~/.config/opencode/service.json`.
- Polling endpoints: `GET /api/info`, `GET /api/session`, `GET /api/session/active`, plus best-effort `GET /api/session/{sessionID}/message?limit=5&order=desc` for active running/tool-calling sessions to derive finer activities. A failure of `/api/session/active` is propagated as a connection/API error rather than being treated as "all idle"; `/api/info` failure still degrades gracefully to unknown version/device; message-detail failures only keep the coarse status and never mark the pet disconnected.
- Realtime endpoint: `GET /api/event` (SSE). Lines prefixed with `data:` (with or without a space; multi-line `data:` fields are joined with `\n`) carry a `ServerEvent` JSON object `{id, type, data}`; `: heartbeat` comments and non-data fields are ignored, and malformed JSON is logged and skipped. The SSE request uses a dedicated blocking client with a 10-second connect timeout and a 30-second per-operation read/idle timeout so stale subscription threads still exit periodically instead of leaking forever on an idle stream.
- `/api/info` also provides `hostname`, used to populate `MonitorState.device_name` for the hover popup. For local loopback connections under WSL, `device_name` prefers `WSL_DISTRO_NAME` (e.g. `Ubuntu-22.04`); remote servers use the API hostname; missing info falls back to `COMPUTERNAME`/`HOSTNAME`. The raw server URL/IP is not displayed in the popup.

## Status Mapping

- Session present in `/api/session/active`: `running` -> `Running`; `waiting`/`waiting_input` -> `WaitingInput`; `tool`/`tool_calling` -> `ToolCalling`; `error` -> `Error`; unknown future active types are logged and conservatively treated as `Running`. (OpenCode 2.4.x currently only emits `running`.)
- Otherwise `outcome`: `error`/`failed` -> `Error` only when `time.updated` is within the last 10 minutes, so historical failures do not pin the pet in `error`; `succeeded`/`interrupted`/empty/unknown or older failures -> `Idle`.
- `token_count = input + output`; `last_message_at` from `time.updated` milliseconds; `model` from the session's top-level `model.id` (optional, trimmed, omitted/empty when absent).
- `Conversation.activity` (optional, `thinking | coding | terminal | researching`) refines active running/tool-calling sessions from their newest messages:
  - A running/streaming tool part or running `shell` message maps by tool name: `shell`/`bash`/`terminal`/`run_command`/`execute` → `Terminal`; `edit`/`write`/`patch`/`apply_patch`/`multiedit`/`create_file` → `Coding`; `read`/`grep`/`glob`/`webfetch`/`websearch`/`find`/`list`/`search` → `Researching`; `question`/`ask_user_question` → conversation status `WaitingInput`; other running tools → `ToolCalling` with no fine activity.
  - With no running tool, an unfinished newest assistant message with no content/first token or whose last part is `reasoning` → `Thinking`; a completed assistant message or streaming text leaves activity unset (generic `Running`/`working`).
  - Message-read errors are logged at debug level and keep the coarse status.

## Pet Behavior Mapping & Skins

The pet has a **fixed, mutually exclusive state machine**: exactly one `behavior-*` class is applied, selecting the active skin's per-state asset and the status bubble's accent color. Skins only customize the images/animations for these states; they never change the state logic or names. The pet body itself has no aura/glow, emoji badge, `z Z`, or CSS-simulated motion — all animation comes from the built-in WebM/GIF assets (custom skins show their uploaded state image statically).

| Behavior | Condition from `MonitorState` | Built-in DeepSeek animation (dsh-pet) |
|----------|------------------------------|---------------------------------------|
| `disconnected` | command failed / `connected == false` | 原地小憩沉眠 |
| `error` | any conversation `status == "error"` | 工作状态-垂头叹气冒汗 |
| `drag` *(高优先级)* | 鼠标按下并移动 ≥4px（拖拽开始） | 悬空挣扎（与“动作”目录共用素材） |
| `wave` *(高优先级)* | 单击宠物（双击仍打开 OpenCode） | 点击回应-元气挥手（与“动作”目录共用素材） |
| `coding` | any conversation `activity == "coding"` | 写代码 |
| `terminal` | any conversation `activity == "terminal"` | 原地敲击桌面互动 |
| `researching` | any conversation `activity == "researching"` | 轻快记录 |
| `thinking` | any conversation `activity == "thinking"` | 工作状态-思考冒泡 |
| `tool` | any conversation `status == "tool_calling"` | 工作状态-清点归档 |
| `waiting` | any conversation `status == "waiting_input"` | 工作状态-原地踱步张望 |
| `working` | `active_conversations >= 1` | 工作状态-忙碌点按 |
| `idle` | otherwise | 待机呼吸休闲 |

- Priority is `drag > wave > disconnected > error > coding > terminal > researching > thinking > tool > waiting > working > idle`; the two high-priority interaction states interrupt whichever action is playing, and concrete active actions are chosen before generic tool/waiting so a visible action remains when several sessions run at once. `busy` was removed from both the state machine and Settings because it is not an OpenCode native hook.
- High-priority interactions exit on their own schedules: `wave` exits after one full animation cycle (WebM `onCycleEnd`; GIF fallback / custom static image uses a fixed-duration timer); `drag` loops while dragging and exits only after the pointer is released **and** one full cycle has played. Clicks immediately following a drag are suppressed so they do not re-trigger `wave`.
- **OpenCode state catalog in Settings**: the skin review/editor modal is split into **玩耍 / 动作 / OpenCode 状态** sub-tabs. `SKIN_PLAY_ACTIONS` and `SKIN_ACTION_ANIMATIONS` list bundled dsh-pet play/move/interaction WebM+GIF pairs as preview-only catalog cards (not state-machine behaviors). The **OpenCode 状态** tab shows `OPENCODE_MATCHED_STATES` — the 9 state-machine states backed by native OpenCode events (idle, working, thinking, coding, terminal, researching, tool, waiting, error) with source event names/qualifiers (e.g. `session.status: idle`, `session.reasoning.*`, `session.tool.called: edit/write/patch`) and preview/upload controls — plus `CLIENT_RUNTIME_STATES` split into 客户端交互状态 (`drag` / `wave`, marked `*` = high-priority actions that interrupt the current animation) and the `disconnected` connection-fallback card (all with preview/upload so settings and `SKIN_STATES` stay 1:1). Below them, the **Opencode hooks** section lists all remaining OpenCode v2 events (retry/compaction/permission/form/inbox/lifecycle/config/revert/usage, `server.connected`, plus project/config/model/MCP/credential/PTY/shell/TUI/experimental/log system events) as read-only “暂无动作” cards with no upload slot and no behavior mapping. The fixed `behaviorForState` state machine, `SKIN_STATES`, built-in assets, and custom-skin validation share the same 12 state IDs; `busy` is removed everywhere. 玩耍 / 动作 tabs list bundled clips as preview cards (labels with `*` for the high-priority drag/wave actions), and a 鸣谢 line at the very bottom of the editor credits dsh-pet with a link (`https://github.com/PC2005-cloud/dsh-pet`) that opens in the system browser via `pet_open_url`.
- **Built-in skin `deepseek`**: packaged in `src/assets/skins/deepseek/` as 12 state transparent VP9+alpha WebM clips (including `drag`/`wave`, which reuse the action catalog clips) plus additional play/action WebM+GIF catalog clips (640×360, mostly 24fps, 241 frames ≈ 10.04s; `error` 118 frames ≈ 4.9s), plus matching cropped GIF animations (from `PC2005-cloud/dsh-pet`, MIT, attribution in `NOTICE.txt`) and `preview.png`. Its animations express the state entirely on their own; no aura, badge, colored filter, or CSS motion effects are applied to the pet body.
- **Embedded WebM playback**: native `<video>` was abandoned because Tauri's asset protocol lacks byte-range support and WebKitGTK/GStreamer drops the VP9 alpha plane (rendering an opaque black rectangle). `src/webm-player.js` loads the bundled `@libav.js/variant-webm-vp9` 6.11.9 WASM decoder from `src/vendor/libav/` on first use (LGPL-2.1; `NOTICE.txt`, `LICENSE.md`, `COPYING.LGPL-2.1.txt`), fetches the WebM with same-origin `fetch`, demuxes once per URL into cached packets + copied `codecpar` (closing the demuxer and unlinking the in-memory file), and for each playback loop opens `libvpx-vp9`, sends 16-packet batches with `fin` on the last batch, and converts each decoded `AV_PIX_FMT_YUVA420P` frame (format 33: Y/U/V + full-size alpha) to RGBA using BT.601 limited-range math. The frame is cropped to `{x:152,y:0,w:300,h:338}` (covering the union of all 11 clips' non-transparent areas), so the canvas backing store is 300×338. CSS displays it at `pet-size × 0.9737 × (338/360)` height with preserved aspect ratio. Decoded frames sit in a bounded queue (stop decoding at 48 queued, resume at ≤24); playback is time-based (`Math.floor(elapsed / frameMs)`, stale frames dropped) and loops by resetting the queue and starting a fresh decoder, anchoring the new loop when its first frame is ready. `frameMs` comes from the PTS span (falling back to median delta, then 1000/24). If WASM loading/demuxing/decoding/conversion fails, the player's `onError` switches the whole built-in skin to the matching bundled GIF animation (`fallbackGifs` in `skins.js`), keeping the same state; static `assets/deepseek.webp` remains the final fallback.
- **Animation clock**: page timers (`setTimeout`/`setInterval`) and `requestAnimationFrame` can be suspended in some WebKitGTK/WSLg sessions, while Tauri event callbacks still run. `anim.rs` therefore runs a thread that emits `pet-anim-tick` to the `main` window every ~30 ms only while `pet_anim_set_active(true)` has been requested by the frontend; the `main.js` listener calls `WebmPlayer.tick()`, which computes the frame from `Date.now()` and draws via `putImageData`. Switching to a custom skin, falling back to GIF, or unloading calls `pet_anim_set_active(false)` and stops the player. `WebmPlayer.tick()` is also fully usable when ticks come from a normal event loop. Node regression tests live in `tests/webm-player.test.mjs` (`node --test tests/webm-player.test.mjs`).
- **Custom skins**: `pet_skin_id` points at a `skins.json` entry; each state displays its uploaded image, falling back in order to `idle`, then any uploaded state image, then the static fallback. Custom static images are shown as-is without CSS motion/glow/badge effects. Small GIF uploads (≤2.5 MB data URL) are preserved; oversized GIFs are rejected with an explicit error instead of being silently converted to a still image; larger/animated non-GIF rasters are downscaled to ≤512px and encoded as WebP (or PNG). The frontend validates data URLs again at render time and the backend sanitizes `skins.json` on load.
- **Top status bubble**: hidden by default and shown for 5 seconds every 60 seconds (`TOP_BUBBLE_SHOW_MS = 5000`, `TOP_BUBBLE_INTERVAL_MS = 60000`; also shown for 5 seconds on startup or when toggled on, and while the pointer hovers over the pet together with the bottom popup), unless `pet_show_bubble = false`. One line only with ellipsis, font size `--bubble-font-size` from `pet_bubble_font_size`; the hidden state keeps its layout slot so the pet does not jump. When shown it displays the current in-progress conversation's **title** (truncated to 24 code points) without any prefix; fallbacks when there is no title/active conversation are `未连接 OpenCode`, `任务出错了`, `写代码中`, `执行命令中`, `查资料中`, `思考中`, `调用工具中`, `等你回复`, `工作中`, `空闲中`, `被拖拽中`, `点击回应`. It does not display `total_conversations`. Temporary notices (`pet-notice`, ~3.2s) overlay the same slot. Controlled by `pet_show_bubble`.
- **Bottom hover popup**: shown when the pointer enters the pet body (unless `pet_show_hover = false`), fixed directly below the character rather than following the cursor; three lines with no prefix labels: `状态 · 活跃 N` (behavior + active conversation count), the current conversation's model ID (`Conversation.model`, e.g. `deepseek-v4.1-flash-free`, or `—`), and `device_name` directly (native `title` is not used, no IP/URL line). It does not display `total_conversations`. Hidden on mouse leave. Font size is `--hover-font-size` from `pet_hover_font_size`. Showing it calls `pet_hover_set_visible(true)` so the backend grows the window downward; hiding calls `pet_hover_set_visible(false)` to shrink it back.
- **Idle play animations**: while the OpenCode behavior stays `idle` for `pet_idle_play_secs` seconds (default 300; slider 10–3600s in 宠物显示; built-in skin only) with no interaction active, one random `SKIN_PLAY_ACTIONS` clip plays once (WebM `loop: false` + `onCycleEnd`, GIF fallback 9.6s fixed cycle) and then the idle animation resumes; the timer restarts from the play start. Interactions, state changes, and skin switches cancel the pending/active play action. The scheduler runs on both the `pet-anim-tick` listener and a 1-second `setInterval` fallback.
- `pet_scale` is applied through CSS variable `--pet-scale` on `<html>`; the pet box, built-in WebM canvas, and character images scale together, and the backend resizes the window to match. Bubble and hover font sizes use separate CSS variables and are independent of `pet_scale`.

## Backend Commands

Updates (implemented in `updater.rs`, registered from `main.rs`):
- `pet_get_update_info() -> UpdateInfo`: returns the cached result of the last check (startup silent check or manual check), or an unchecked snapshot containing only `current_version`.
- `pet_check_update() -> UpdateInfo`: requests `GET https://api.github.com/repos/ykjoe/opencode_pets/releases/latest` (20 s timeout, `Accept: application/vnd.github+json`, `User-Agent: OpenCode-Pets/<version>`), compares the `vX.Y.Z` tag as semver with the app version, selects the platform asset, caches the result and emits `update-info` to all windows. Rejects draft/prerelease releases and reports errors (`HTTP 403` GitHub rate limit, network, invalid tag) as a command error; concurrency-guarded with an atomic flag.
- `pet_install_update() -> ()`: downloads and installs the cached update plan. Streams progress via `update-progress` `{ stage: "downloading" | "verifying" | "installing", downloaded, total }`, verifies size + SHA-256 digest before install, replaces/launches the new version and exits the current process. On failure (bad digest, unsupported environment, missing asset, debug build) returns an error string for the settings status line. Concurrency-guarded; the flag is only reset on error because success terminates the process.
- Startup silent check: `main.rs` calls `updater::start_startup_check` once 1 s after boot; failures are logged (`WARN 启动时检查更新失败`) and never surface as toasts.
- Events: `update-info` (payload `UpdateInfo`), `update-progress` (payload above). Both are app-wide events consumed only by `settings.js`.

Monitoring (all take optional `serverId`; `null` = auto-discovery):
- `monitor_init` / `monitor_poll_state`: resolve, authenticate, poll full state. Every step is logged. Blocking work runs on `tauri::async_runtime::spawn_blocking`; commands are async so they never block the UI thread.
- `monitor_get_conversations`: poll and return conversations.
- `monitor_subscribe_events`: background thread consuming SSE on a dedicated client with a 30-second idle read timeout and emitting `monitor-event` with `{ server_id, event }`; reconnects every 5 seconds on failure/EOF. Generation counter (`SSE_GENERATION`) invalidates previous threads on re-subscribe.
- `monitor_unsubscribe_events`: increments generation to stop old threads; the frontend calls it before resubscribing and on `beforeunload`.

Animation:
- `pet_anim_set_active(active)`: toggles the `anim.rs` clock thread. When active, the backend emits `pet-anim-tick` to the `main` window about every 30 ms (24–33 Hz range); when inactive the thread waits on a condition variable and emits nothing. No payload is required because the frontend selects frames from elapsed wall-clock time.

Config:
- `monitor_get_config`: returns `AppConfig`.
- `monitor_save_config`: normalizes + saves; applies always-on-top (including watchdog enable/disable), taskbar flags, pet window layout (`pet_layout::apply_pet_window_layout`) and native theme to windows; refreshes the tray menu; emits `config-changed` to all windows.
- `monitor_probe_server(server_id?)`: returns `ServerProbe { server_url, server_version, connected, error }`; never errors on connection failure so the settings table can show status.

Pet/window:
- `pet_show_context_menu`: positions and focuses the `menu` window at the click point (client coordinates/clamped work area).
- `pet_get_custom_skins() -> Vec<CustomSkin>`: lists custom skins from `skins.json`.
- `pet_save_custom_skin(skin) -> Vec<CustomSkin>`: validates/normalizes and upserts a custom skin, saves `skins.json`, emits `skins-changed`.
- `pet_delete_custom_skin(id) -> Vec<CustomSkin>`: removes a custom skin; if active, resets `pet_skin_id` to `deepseek`, emits `skins-changed`.
- `pet_hide_menu`: hides the `menu` window.
- `pet_menu_action(action)`: hides the `menu` window and performs `open_opencode` / `logs` / `refresh` / `toggle_topmost` / `settings` / `hide` / `quit`. `toggle_topmost` (also used by the tray item) flips `always_on_top` in config, re-applies window settings/watchdog, rebuilds the tray menu label and emits `topmost-changed { always_on_top }`.
- `pet_drag_begin` / `pet_drag_move(dx, dy, dpr)` / `pet_drag_end`: pointer-driven window dragging. The frontend captures the pointer and, after a ≥4px movement threshold, calls `pet_drag_begin`. On X11/Windows/macOS it records the origin and returns `false`, then streams absolute-target moves (origin + accumulated delta × scale, clamped to the monitor work area by `pet_layout::clamp_window_position`) with one IPC in flight; `pet_drag_end` clears the origin and saves the current position via `pet_position::save_after_move`. On Wayland/WSLg (`GdkWaylandDisplay`) it calls `window.start_dragging()` (compositor-native `gtk_window_begin_move_drag`), returns `true`, and the frontend skips `pet_drag_move`; pointerup/pointercancel/blur ends the drag. This keeps the `drag` state observable while making WSLg dragging actually move the window.
- `pet_open_url(url)`: opens an allow-listed https URL (length ≤ 2048, restricted character set) in the system browser; used by the skin editor's dsh-pet credit link.
- `pet_hide`, `pet_quit`.
- `pet_open_settings`, `pet_open_logs`: show/focus or lazily create `settings`/`logs` windows on a separate thread (avoids Windows WebView2 sync-command deadlock).
- `pet_get_launch_hints`: returns `{ desktop, cli }` guessed paths for settings placeholders (lookup only, never spawns).
- `pet_hover_set_visible(visible)`: updates the hover-visible flag used by `pet_layout.rs` and resizes the window (grows when visible, shrinks when hidden) preserving pet center; invoked on mouseenter/mouseleave and when hover is disabled.
- `pet_open_opencode`: launches OpenCode client (menu action and double-click on the pet): Desktop first (configured `opencode_desktop_path`, else guessed), then CLI in a new terminal window (configured `opencode_cli_path`, else guessed); returns error only if both fail. Does not depend on the monitored server being reachable and does not open a browser.
  - Desktop guesses: Windows `%LOCALAPPDATA%\\Programs\\ai.opencode.desktop\\opencode-desktop.exe` and similar Program Files/`opencode-desktop` paths; macOS `/Applications/OpenCode.app`; Linux `opencode-desktop` in PATH plus common dirs; WSL scans `/mnt/c/Users/*/AppData/Local/Programs/...`.
  - CLI guesses: `~/.opencode/bin/opencode`, `~/.local/bin/opencode`, `~/.bun/bin/opencode`, `/usr/local/bin/opencode`, `/usr/bin/opencode`, PATH; Windows `%USERPROFILE%\\.opencode\\bin\\opencode.exe`, `%APPDATA%\\npm\\opencode.cmd`, PATH with PATHEXT.
  - Terminal launch: Linux uses `$TERMINAL`, then `x-terminal-emulator`, `gnome-terminal`, `kgx`, `konsole`, `xfce4-terminal`, `mate-terminal`, `lxterminal`, `alacritty`, `kitty`, `wezterm`, `xterm`; macOS uses `osascript` Terminal; Windows uses `cmd /C start … cmd /K` to open a console window running the CLI.
  - Logs record Desktop attempt failure (WARN) and final both-failed error (ERROR, menu also shows `pet-notice`).

Logging:
- `monitor_log` / `monitor_get_logs` / `monitor_get_log_path`: frontend-to-backend logging and log viewer support.

## Menu & Tray

- Context menu window: label `menu`, page `menu.html`, pre-created hidden via `tauri.conf.json`, shown at the click point. Triggered by `contextmenu` on the pet → `pet_show_context_menu(clientX, clientY, dpr)`; backend computes `main.inner_position + client * dpr` (falling back to `app.cursor_position()`), clamps to the work area of the monitor containing the point, focuses, re-asserts topmost, and sends a `menu-shown` event for the blur guard. The menu window height is 266 logical px so the card fills it exactly (no transparent dead bottom area).
- Menu actions (frontend `data-action`, top to bottom): `open_opencode`, `logs`, `refresh`, `toggle_topmost`, separator, `settings`, separator, `hide`, `quit` → `pet_menu_action`. The topmost entry shows `取消置顶` when `always_on_top` is true and `置顶` otherwise; `menu.js` refreshes the label/icon from `monitor_get_config` on load, on every `menu-shown`, on `config-changed`, and on `topmost-changed`.
- Tray IDs: `pet.action.settings`, `pet.action.logs`, `pet.action.refresh`, `pet.action.toggle_topmost`, `pet.action.open_opencode`, `pet.action.hide`, `pet.action.quit`; tray left click shows/focuses `main`; right-click native tray menu has the same entries (including dynamic `置顶 / 取消置顶`) as the pet menu, is rebuilt on save/toggle so the label stays current, and dispatches through the same `perform_action` helper.
- `refresh` emits `pet-refresh`; `hide` hides `main`; errors from open actions are logged and emitted as `pet-notice`.

## Logging

- File: `~/.local/state/opencode-pets/pets.log` (respects `XDG_STATE_HOME`); Windows uses `%LOCALAPPDATA%\opencode-pets\pets.log`.
- In-memory ring buffer: last 2000 lines.
- Repeated identical errors are deduplicated via `log_once` over the last 32 distinct keys (prevents alternating A/B errors from spamming).
- Passwords are never logged.

## Frontend Runtime

- Tauri global API enabled via `app.withGlobalTauri: true`; scripts use `window.__TAURI__.core.invoke` and `window.__TAURI__.event.listen` via shared `tauri.js`.
- Capability `core:default` on windows `main`, `menu`, `settings`, `logs`.
- 5-second polling fallback; SSE events filtered by `server_id` and trigger immediate refresh for relevant types (OpenCode v2 `session.status`/`session.idle`, execution/step/reasoning/text lifecycle, tool/shell calls and permission events, plus legacy message/tool events; high-frequency delta events are intentionally skipped and coalesced refreshes bound the request rate).
- `config-changed` -> reload active server ID + active skin + pet display settings (scale, bubble/hover toggles, independent font sizes), refresh, resubscribe SSE.
- `skins-changed` -> reload active skin and display config (sequence-guarded) so custom skin edits/deletions and display settings apply live without reconnecting. WebM failure state resets only when switching to a different skin.
- Refresh scheduling is single-flight with trailing coalescing (150 ms) and a sequence token so a stale in-flight refresh cannot overwrite state after a server switch. All `listen` unsubscribers, timers, and SSE subscription are cleaned up on `beforeunload`.
- Pure behavior/text/refresh logic lives in `src/state.js` (no DOM/Tauri imports) and is covered by `tests/state.test.mjs` (`node --test tests/state.test.mjs`).
- `topmost-changed` -> logged by the pet; settings updates its window-topmost checkboxes; menu refreshes the topmost label.
- High-priority interaction states (`drag` / `wave`) and the idle play scheduler live in `main.js` on top of the OpenCode state machine: `applyBehavior` stores the base behavior while `renderPet` renders `interaction ? interaction.kind : baseBehavior`, keeping the pet element class, status bubble, hover popup, and media source consistent.
- `pet-anim-tick` -> `WebmPlayer.tick()` draws the current WebM frame to `#pet-canvas` (time-based, tick-driven, independent of page timers/rAF). The pet calls `pet_anim_set_active(true)` when a built-in animation is shown and `false` when switching to a custom skin, falling back to GIF, or unloading.
- No inline scripts; static module scripts only. CSP is `default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; img-src 'self' data:; media-src 'self'` (data URLs for user-uploaded skin images; local bundled assets; `'wasm-unsafe-eval'` is needed only for the bundled libav.js WebM WASM decoder). The frontend remains offline-first: libav.js and the WASM binary are embedded in `src/vendor/libav/`, and no request leaves the app for decoding.

## Settings Window Layout

- Top tabs: **基本设置** and **宠物形象**.
- 宠物形象 tab starts with **宠物显示**: “宠物大小” slider (`pet_scale`, 50%–200%, step 5%, percentage label), “顶部状态气泡字号” slider (`pet_bubble_font_size`, 8–28px, step 1), “悬停信息弹窗字号” slider (`pet_hover_font_size`, 8–28px, step 1), “空闲玩耍间隔” slider (`pet_idle_play_secs`, 10–3600s step 10, default 300s), “顶部任务状态气泡” (`pet_show_bubble`), “悬停信息弹窗” (`pet_show_hover`), and a “窗口置顶” checkbox (`always_on_top`) kept in sync with the basic-settings toggle and `topmost-changed`.
- 宠物形象 tab: skin cards with radio selector, preview, name, built-in/custom tag and meta text. Built-in `DeepSeek 大肥鱼` has no edit button; each custom skin has an **编辑** button on the right. “＋ 新建自定义形象” and “编辑” open a modal with the skin name and sticky **玩耍 / 动作 / OpenCode 状态** sub-tabs (the tab bar stays pinned at the top while the content scrolls), 12 state upload slots (9 native OpenCode matched states + the high-priority `drag`/`wave` interaction cards + the `disconnected` connection-fallback card, with preview/clear), and the **Opencode hooks** section listing remaining OpenCode event hooks as read-only “暂无动作” cards. Labels ending in `*` mark high-priority actions that interrupt the current animation. Built-in “查看” uses the same modal read-only, showing bundled GIF previews for state/play/action catalogs and hook/description cards for unmatched hooks; a 鸣谢 line at the very bottom links to dsh-pet. Images are read locally, resized when needed, and saved as data URLs via `pet_save_custom_skin`; the modal can delete existing custom skins. Active skin selection is persisted by the global “保存设置” (`pet_skin_id`).
- Server table: header row (selection, 名称, 地址, 密码, 状态/版本, 操作). First row is the auto-discovered local OpenCode with probed URL/version/status (no separate “auto discover” description card); following rows are editable configured servers. Checked radio + highlighted row = current server. “重新探测” re-probes local discovery.
- 打开 OpenCode: “OpenCode Desktop 地址” and “OpenCode CLI 地址” inputs (`opencode_desktop_path`, `opencode_cli_path`); blank = auto-guess. Their placeholders are filled with the actual guessed path from `pet_get_launch_hints` (the plain path), or a “not found” hint when no candidate exists. Hint explains Desktop-first, CLI-terminal fallback, failure only when both fail.
- Pet & appearance (基本设置 tab): “窗口置顶” checkbox (`always_on_top`), “开机自启动” toggle (`autostart`), and “界面主题” select (`system`/`light`/`dark`, live preview); 宠物形象 tab also exposes the display section described above.
- 版本与更新 (基本设置 tab): `当前版本` pill, status line, **检查更新** button (`pet_check_update`), and when `has_update` is true a details card with `v<latest> · <asset_name> · <size>`, optional `install_hint`, release notes (plain text via `textContent`), **下载并安装更新** (`pet_install_update`, hidden when `can_install` is false), **打开发布页面** (`pet_open_url`), plus a progress bar/stage text driven by `update-progress`. The section initializes from `pet_get_update_info` on load and listens to `update-info`/`update-progress`, so the startup silent check result appears without pressing anything.
- Save persists all fields; settings re-renders from normalized backend response and re-probes local discovery.

## Startup Placement & Position Persistence

- No settings entry: placement is automatic and stored outside `config.json` in `$XDG_STATE_HOME/opencode-pets/window.json` (Windows `%LOCALAPPDATA%\opencode-pets\window.json`), next to `pets.log`, as `{ "x": <i32>, "y": <i32> }` (window top-left physical pixels).
- `main.rs` calls `pet_position::load_saved_position()` before the first `apply_window_settings` (which would otherwise save the system default), then `restore_or_default(app, saved)` after the layout is applied.
- If a saved point exists and its center lies on a connected monitor, the window is clamped into that monitor's work area and restored there; if no saved point exists or the saved point is off-screen, the pet is placed at the primary monitor's bottom-right corner with a `24 × scale_factor` logical margin.
- Save triggers: `pet_drag_end` (after the user drags), `pet_layout::apply_pet_window_layout` end (native platforms, when clamping/compensation moved the window), and `RunEvent::ExitRequested` (`save_on_exit`). Writes are deduplicated against the last saved value so hover show/hide does not rewrite the file.
- Platform bridging: X11/Windows/macOS use `outer_position` + `set_position`. WSLg/Wayland cannot be positioned by a Wayland client, so the embedded ASCII-only `wslg_position.ps1` (`-Mode get|move|corner`, written to the state dir) queries/moves the Windows `RAIL_WINDOW` titled `OpenCode Pets (...)` on a background thread after startup maps the window (6 retries × 250 ms), clamping to `Screen.WorkingArea`, and also provides the position on drag end and exit. Other native Wayland environments are left at the compositor's default position.

## Update Mechanism

- Source of truth: GitHub Releases for `ykjoe/opencode_pets`, built by `.github/workflows/build.yml` on `v*` tags (assets: `opencode-pets-<ver>-linux-x64-bin`, `...-linux-{amd64,x86_64,aarch64,arm64}-...`, `...-windows-{x64,arm64}-{bin.exe,nsis-setup.exe,msi.msi}`). Release assets carry GitHub `digest: sha256:...`; no `latest.json`/signing keys are needed.
- `UpdateInfo` snapshot (cached from the last check, broadcast as `update-info`): `current_version`, `latest_version`, `has_update`, `checked`, `checked_at` (local `YYYY-MM-DD HH:MM:SS`), `release_url` (this repo's GitHub releases only), `release_notes` (Markdown body, truncated to 8000 chars), `asset_name`, `asset_size`, `can_install`, `install_hint`. Private `InstallPlan` (`asset`, `digest_sha256`, `kind`, `target`, `launch`) stays in the backend cache.
- Asset choice: Linux — AppImage run (`APPIMAGE` env set) selects the AppImage matching the arch; otherwise the `-bin` asset. Windows — writable install directory selects the portable `-bin.exe` (replaced in place by the helper), otherwise MSI (preferred) then NSIS setup. `Unsupported` platforms (e.g. macOS) return `has_update=true, can_install=false` with a hint.
- Refusals: `cfg!(debug_assertions)` builds, unwritable install directories, missing assets, missing/invalid digest, asset URLs outside `https://github.com/ykjoe/opencode_pets/releases/download/` and release URLs outside `https://github.com/ykjoe/opencode_pets/releases/` never auto-install (hint shown, release page still openable). Asset file names must match `[A-Za-z0-9._-]` and not start with `.`.
- Download: reqwest blocking client (10 s connect timeout, 600 s total), 64 KiB chunks, SHA-256 updated per chunk, progress throttled to ~120 ms, partial file `<asset>.part` in the system temp dir `opencode-pets-update/` (Linux `/tmp/opencode-pets-update`, Windows `%TEMP%\opencode-pets-update`); size mismatch or digest mismatch deletes the part file and aborts.
- Linux install: copy verified file to `.<target>.new-<pid>` in the target's directory → chmod `0755` → atomic `rename` over the target (current exe or resolved `$APPIMAGE`) → spawn new process with null stdio → `app.exit(0)`; if spawning fails the old process stays alive and the error is returned.
- Windows install: helper scripts are ASCII-only (PowerShell 5.1 ANSI fallback) and embedded via `include_str!`. Portable mode: wait up to 60 s for the old PID to exit, retry `Copy-Item -Force` over the exe, relaunch. MSI/NSIS mode: wait for exit, run `msiexec /i "<msi>" /qn /norestart` or `Start-Process <setup> -ArgumentList '/S' -Wait` with `-Verb RunAs` (UAC prompt if elevation is needed), then relaunch the current exe. Helper log: `%TEMP%\opencode-pets-update\apply-update.log`.
- Versioning: bump `src-tauri/tauri.conf.json` version (and `src-tauri/Cargo.toml` for consistency) and push a `v*` tag to publish a release; running older builds then discover it.

## Theme

- `theme.js` resolves `system` via `matchMedia('(prefers-color-scheme: light)')` and sets `<html data-theme="light|dark">`; listens for system changes.
- `panel.css` and `menu.css` define CSS variables for dark (default) and light (`:root[data-theme='light']`).
- Menu refreshes theme on every `menu-shown`; logs refresh on `config-changed`; settings previews immediately on select.
- The pet window stays transparent; its background comes from the desktop.

## Future Extension: Multiple Pets in One Floating Window

- Config already stores an ordered `servers` list with stable IDs; commands and SSE payloads are server-ID aware.
- Planned approach when implemented: one pet element per configured server, each with its own polling state and SSE event filter by `server_id`; active/window layout to be designed in this document first.
- Not implemented now.
