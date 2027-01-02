# Architecture Overview

OpenCode Pets is a Tauri-based desktop electronic pet application for OpenCode. Its core, the `opencode_monitor` Rust crate, acts as a client-side terminal connecting to an already-running OpenCode (2.x) background server. It only reads/monitors conversation state (how many conversations are active, per-conversation status, etc.) and drives the electronic pet's behavior and expressions based on that state.

Core tenet: `opencode_monitor` is a client terminal, not a manager. It never starts, stops, restarts, or proxies the OpenCode process.

The user-facing product is a **floating pet**, not a normal application window: a frameless, transparent window showing the pet body, a single-line status bubble directly above it (shown periodically for 5 seconds every 60 seconds instead of staying visible), and a hover info popup directly below it. It has no taskbar entry; only the tray icon represents the app. All controls live in a right-click popup menu on the pet (open OpenCode, logs, refresh, topmost toggle, settings, hide, quit). The system tray restores the pet after it is hidden and its right-click menu offers the exact same entries/actions; left-clicking the tray shows the pet.

---

## 1. Project Structure

```
opencode_pets/
├── .github/
│   └── workflows/
│       └── build.yml           # GitHub Actions: on v* tags, build Linux/Windows x86_64 binaries + installers and publish them to the GitHub Release (ARM64 best-effort)
├── Cargo.toml                  # Virtual workspace manifest (members: opencode_monitor + src-tauri; only binary is the Tauri app, so `cargo run` launches it)
├── Cargo.lock
├── ARCHITECTURE.md             # This document (system architecture)
├── AGENTS.md                   # AI agent development constraints
├── doc/
│   ├── design.md               # Data model and runtime design (detailed, not architecture)
│   └── plan.md                 # Milestones and plan (planning, not architecture)
├── tests/
│   ├── state.test.mjs          # Node regression tests: behavior/text matrix, refresh coalescing/sequence, skin image validation
│   └── webm-player.test.mjs    # Node regression tests: bundled WebM WASM decode, alpha crop conversion, tick-driven playback/looping
├── crates/
│   └── opencode_monitor/       # Core monitoring crate (read-only client)
│       ├── Cargo.toml
│       └── src/
│           ├── lib.rs          # Public API re-exports
│           ├── discovery.rs    # Server discovery via runtime state file + CLI fallback
│           ├── auth.rs         # Auth credential handling from service.json
│           ├── client.rs       # HTTP + SSE client to OpenCode server
│           ├── error.rs        # MonitorError
│           └── model.rs        # Conversation / MonitorState data models
├── src-tauri/
│   ├── Cargo.toml              # Tauri backend crate manifest (tray-icon + image-png features)
│   ├── capabilities/
│   │   └── default.json        # Capability for main/menu/settings/logs windows (core IPC + events)
│   ├── tauri.conf.json         # Transparent frameless always-on-top pet window config
│   └── src/
│       ├── main.rs             # Tauri boot, tray setup, global menu event dispatch, command registration
│       ├── commands.rs         # Tauri commands over opencode_monitor + window helpers
│       ├── config.rs           # Persistent config (servers, window/theme, Desktop/CLI paths, active skin, pet display scale/toggles)
│       ├── pet_layout.rs       # Pet window geometry for status bubble + scaled pet + hover popup; resize preserving body center
│       ├── pet_position.rs     # Startup placement (last exit position / bottom-right) + window.json persistence + WSLg bridge
│       ├── wslg_position.ps1   # Windows-side RAIL_WINDOW position query/move helper for WSLg (ASCII-only)
│       ├── skins.rs            # Custom pet-skin storage (skins.json, fixed-state image validation)
│       ├── launcher.rs         # OpenCode Desktop launch + CLI-in-terminal fallback
│       ├── menu.rs             # Right-click menu popup window, system tray, menu event handling
│       ├── always_on_top.rs    # Periodic topmost re-assertion watchdog (no focus stealing; WSLg bridge below)
│       ├── wslg_topmost.ps1    # Windows-side RAIL_WINDOW topmost helper for WSLg (ASCII-only)
│       ├── autostart.rs        # Cross-platform login autostart sync (XDG .desktop / HKCU Run / LaunchAgent / WSLg task)
│       ├── wslg_autostart.ps1  # Windows-side logon scheduled-task helper for WSLg autostart (ASCII-only)
│       ├── updater.rs          # GitHub Releases update check, SHA-256 verified download, platform install/restart helpers
│       ├── updater_replace.ps1 # Windows update helper: replace portable exe after exit (ASCII-only)
│       ├── updater_installer.ps1 # Windows update helper: silent MSI/NSIS install then restart (ASCII-only)
│       ├── anim.rs             # Event-driven ~30Hz `pet-anim-tick` thread, active only while built-in WebM animation plays
│       └── logging.rs          # In-memory + file log sink for diagnostics
└── src/                        # Web frontend (offline-first static files)
    ├── index.html              # Floating pet page (top status bubble + pet body + bottom hover popup)
    ├── assets/deepseek.webp    # Fallback static DeepSeek 大肥鱼 art (offline asset)
    ├── assets/skins/deepseek/  # Built-in DeepSeek skin: 12 state WebM animations (incl. drag/wave) + GIF fallbacks, play/action WebM/GIF catalog, preview.png + NOTICE.txt (MIT, dsh-pet)
    ├── vendor/libav/           # Bundled @libav.js/variant-webm-vp9 6.11.9 (WASM VP9+alpha decoder, LGPL-2.1) + NOTICE.txt + license texts
    ├── style.css               # Pet styles, scaled character/canvas sizing, status bubble colors, hover popup, transparent page
    ├── state.js                # Pure behavior/text mapping and refresh coalescing/sequence helpers (DOM/Tauri-free, node-testable)
    ├── skins.js                # Fixed state list, built-in DeepSeek skin metadata, custom-skin image fallback/validation
    ├── webm-player.js          # Embedded WebM(VP9+alpha) player: lazy libav.js load, demux cache, batched decode, YUVA420P→RGBA crop, tick-driven canvas drawing/looping, bounded frame queue, GIF fallback errors
    ├── main.js                 # Pet logic: monitor polling/SSE, behavior mapping, high-priority drag/wave interactions, idle play scheduler, skin switching, status bubble, hover popup, display scale/font sizes/WebM player lifecycle, double-click open, right-click trigger
    ├── theme.js                # Shared theme helper (system/light/dark → data-theme)
    ├── tauri.js                # Shared Tauri global API lookup helper
    ├── menu.html               # Context menu popup window markup (transparent, borderless)
    ├── menu.css                # Context menu popup window styles
    ├── menu.js                 # Context menu actions + blur/Esc/outside-click dismissal
    ├── settings.html           # Settings window markup (基本设置 / 宠物形象 tabs + skin editor modal)
    ├── settings.js             # Server-list, launch-path, window settings and skin editor logic
    ├── logs.html               # Log viewer window markup
    ├── logs.js                 # Live log viewer logic
    └── panel.css               # Shared styles for settings and logs windows
```

---

## 2. System Diagram

```mermaid
flowchart TD
    User[User] <-->|Drag / right-click / hover| PetWin[Floating Pet Window<br/>frameless, transparent, always-on-top]
    User <-->|Tray icon| Tray[System Tray]
    User <-->|Edit servers| SettingsWin[Settings Window]
    User <-->|Read live logs| LogsWin[Logs Window]

    PetWin <-->|Tauri IPC<br/>commands / events| Backend[Tauri Rust Backend]
    MenuWin[Context Menu Window<br/>transparent popup at cursor] <-->|Tauri IPC<br/>menu actions| Backend
    SettingsWin <-->|Tauri IPC<br/>config commands| Backend
    LogsWin <-->|Tauri IPC<br/>log commands| Backend

    Backend <-->|Rust function call| Monitor[opencode_monitor crate<br/>Rust core]
    Backend <-->|read/write| ConfigFile[(~/.config/opencode-pets/<br/>config.json + skins.json)]
    Backend -->|tray/menu handlers| Menu[menu.rs]
    Backend -->|explicit user action| Client[OpenCode Desktop<br/>fallback: OpenCode CLI in terminal]
    Monitor <-->|HTTP + SSE<br/>127.0.0.1:<dynamic port>| OCSS[OpenCode Background Server<br/>opencode service]

    subgraph ClientSide [OpenCode Pets Client]
        User
        PetWin
        MenuWin
        SettingsWin
        LogsWin
        Tray
        Menu
        Backend
        Monitor
        ConfigFile
        Client
    end

    subgraph ServerSide [OpenCode 2.x Background Service]
        OCSS
    end

    style ClientSide fill:#e1f5fe,stroke:#01579b,stroke-width:2px
    style ServerSide fill:#fff3e0,stroke:#e65100,stroke-width:2px
```

Data flows from the user through the floating pet UI and Tauri backend into `opencode_monitor`, which talks read-only to the already-running OpenCode background server on `127.0.0.1` via a dynamically assigned port or a user-configured local URL. The pet's behavior reacts to the returned state; no dashboard or persistent background UI is rendered.

---

## 3. Component Details

### 3.1. `opencode_monitor` crate

**Location:** `crates/opencode_monitor/`

**Responsibility:** Discovers, authenticates to, polls, and subscribes to real-time events from an already-running OpenCode background server. Exposes conversation list and monitor state to the Tauri backend via Rust function calls. This crate is a **client terminal**, not a server or manager — it never starts, stops, restarts, or proxies the OpenCode process.

**Sub-modules:**
- `discovery.rs` — Automatically finds the server URL without any hardcoded port. First reads OpenCode's runtime state file `$XDG_STATE_HOME/opencode/service.json` (default `~/.local/state/opencode/service.json`), which OpenCode writes with `url`, `pid`, `version` fields. If that file is missing or invalid, falls back to executing `opencode service status` (3-second timeout, child killed on expiry) and parsing the URL from stdout (e.g. `http://127.0.0.1:49374`).
- `auth.rs` — Reads the `"password"` field from `~/.config/opencode/service.json`. Requests use HTTP Basic Auth with username `opencode` and that password.
- `client.rs` — `reqwest` blocking client that fetches conversation list/active state over HTTP (propagating `/api/session/active` failures instead of silently reporting idle; maps active types and only treats recent failed sessions as `Error`). For active running/tool-calling sessions it best-effort reads the latest 5 messages (`GET /api/session/{sessionID}/message?limit=5&order=desc`), derives a finer `ConversationActivity` from running tool names or the reasoning/streaming phase, and falls back to the coarse status if that read fails. Also consumes the `GET /api/event` Server-Sent Events stream for real-time `ServerEvent` delivery (30-second idle/read timeout on the dedicated client so stale subscriptions cannot block forever; tolerant multi-line `data:` parsing).
- `error.rs` — `MonitorError` variants for discovery, auth, HTTP, JSON, server, and model failures.
- `model.rs` — Defines `Conversation`, `ConversationStatus`, `ConversationActivity`, `MonitorState` data structures. Detailed schema is in `doc/design.md`.

**Inputs:** OpenCode server URL (auto-discovered or supplied by the Tauri backend from user config), auth password.
**Outputs:** `MonitorState` struct, `Vec<Conversation>`, connection status.

### 3.2. Tauri backend

**Location:** `src-tauri/src/`

**Responsibility:** Hosts the pet, menu, settings, and logs webview windows plus the system tray (pet window hidden from taskbar; only settings/logs windows appear there); resolves which server profile to use; registers Tauri commands; dispatches menu/tray actions; calls into `opencode_monitor`; persists configuration; and launches OpenCode Desktop (or falls back to a terminal running OpenCode CLI) on explicit user request. Acts as the bridge between the Rust monitoring core and the Web frontends.

**Files:**
- `main.rs` — Tauri application boot, logging initialization, tray initialization, global menu-event dispatch (`on_menu_event`), command registration, background reconciliation of the login autostart entry from `AppConfig.autostart` (failures only logged), a startup silent update check (`updater::start_startup_check`, once, 1 s after boot; only logs/caches, never interrupts the pet), startup pet placement (`pet_position::load_saved_position` before the first layout, `restore_or_default` after it), and `RunEvent::ExitRequested` → `pet_position::save_on_exit`.
- `commands.rs` — Tauri commands. Monitoring commands accept an optional `server_id` (camelCase arg `serverId`) so one process can address multiple configured servers:
  - `monitor_init`, `monitor_poll_state`, `monitor_get_conversations` — resolve connection (configured URL/password or auto discovery), poll state. Blocking network/process work runs on Tauri's blocking pool (`spawn_blocking`), never the UI thread.
  - `monitor_subscribe_events`, `monitor_unsubscribe_events` — SSE background thread with a generation counter; each subscription gets a new generation, stale threads stop emitting. Events are emitted app-wide as `monitor-event` with payload `{ server_id, event }`.
  - `monitor_get_config`, `monitor_save_config` — read/write `AppConfig`; saving synchronizes the login autostart entry to `autostart` first (if OS registration fails it returns an error without overwriting the saved config; if writing config then fails it rolls the autostart entry back), saves config, applies window settings (always-on-top, pet window layout/scale, native theme), refreshes the tray menu label and emits `config-changed` so the pet reloads its skin and display settings, reconnects and re-subscribes.
  - `monitor_probe_server` — returns `ServerProbe { server_url, server_version, connected, error }` for a server id or `None` (auto-discovered), used by the settings table without treating connection failure as a command error.
  - `monitor_log`, `monitor_get_logs`, `monitor_get_log_path` — frontend-to-backend logging and log viewer support.
  - `pet_get_custom_skins`, `pet_save_custom_skin(skin)`, `pet_delete_custom_skin(id)` — read/upsert/delete user-defined pet skins in `skins.json`. Images are validated as `data:image/(png|jpeg|webp|gif);base64,...` data URLs keyed by the fixed state IDs (`idle|working|thinking|coding|terminal|researching|tool|waiting|error|disconnected`), payloads are size-limited, and loading `skins.json` sanitizes/drops malformed, reserved (`deepseek`), duplicate, or unsafe entries; saving/deleting emits `skins-changed` so the pet reloads its active skin. Deleting the active custom skin resets `pet_skin_id` to `deepseek`.
  - `pet_show_context_menu`, `pet_hide_menu`, `pet_menu_action`, `pet_drag_begin`, `pet_drag_move`, `pet_drag_end`, `pet_hover_set_visible`, `pet_hide`, `pet_quit`, `pet_open_settings`, `pet_open_logs`, `pet_open_opencode`, `pet_open_url`, `pet_get_launch_hints` — pet window lifecycle and actions. `pet_drag_begin` / `pet_drag_move(dx, dy, dpr)` / `pet_drag_end` implement dragging: on X11/Windows/macOS the pet frontend tracks Pointer Events (with pointer capture) and the backend moves the window with `set_position` from the recorded origin (target = origin + accumulated delta × scale, clamped to the work area via `pet_layout::clamp_window_position`), so the webview always receives `pointerup` and the `drag` interaction state can exit reliably. On Wayland (including WSLg) where clients cannot position top-level windows with `set_position`, `pet_drag_begin` detects the `GdkWaylandDisplay` backend, calls the compositor-native `start_dragging()` (`gtk_window_begin_move_drag`), and returns `true` so the frontend skips `pet_drag_move`; `pointerup`/`pointercancel`/window blur or a safety timeout ends the interaction. `pet_drag_end` clears the origin and calls `pet_position::save_after_move` so the moved position survives the next restart. `pet_open_url(url)` opens an allow-listed https URL in the system browser (used by the settings credit link). `pet_hover_set_visible(visible)` tells `pet_layout.rs` whether the bottom hover popup is currently shown so the window grows downward when it appears and shrinks back when it hides, keeping the pet body center fixed. `pet_menu_action("toggle_topmost")` and the matching tray item call `toggle_always_on_top`, which flips `always_on_top`, persists it, re-applies window settings/watchdog, refreshes the tray menu label and emits `topmost-changed`. `pet_show_context_menu(clientX, clientY, dpr)` positions the hidden `menu` window exactly at the click point (clamped only when needed to the work area of the containing monitor) and focuses it; `pet_menu_action` hides it and dispatches the chosen action. Settings and logs sub-windows are created lazily on a separate thread with unique labels (`settings`, `logs`) and keep their taskbar entries; reopening an existing window shows and focuses it. `pet_open_opencode` delegates to `launcher::open_opencode` (Desktop first, CLI-in-terminal fallback); `pet_get_launch_hints` returns the auto-guessed Desktop/CLI paths (lookup only, no process spawn) for settings placeholders.
  - `pet_get_update_info`, `pet_check_update`, `pet_install_update` — update check/download/install commands implemented in `updater.rs` (see the `updater.rs` entry below): cached `UpdateInfo` snapshot, manual GitHub Releases check, and verified download + install + restart; `update-info` carries `UpdateInfo`, `update-progress` carries `{ stage, downloaded, total }`.
  - Connection resolution: if the selected `ServerProfile` has a non-empty `url` it is used (validated `http(s)://`), otherwise `discover_server()` runs; if it has a non-empty `password` it is used, otherwise `~/.config/opencode/service.json` is read. `server_id = None` means auto-discovery mode.
- `config.rs` — Persistent configuration (`AppConfig`, `ServerProfile`, `ThemePreference`): load with per-field tolerant parsing (a wrong-typed field falls back without discarding servers), normalize (trim fields, default names, generate stable IDs, validate URL scheme, clear dangling active reference), save with `0600` permissions on Unix. `AppConfig` also holds general app settings: `always_on_top` (default `true`), `autostart` (default `false`), `theme` (`system`/`light`/`dark`, default `system`), `opencode_desktop_path` and `opencode_cli_path` (both blank = auto-guess), `pet_skin_id` (default `deepseek`, otherwise a custom skin ID), `pet_scale` (display scale, default `1.0`, clamped `0.5–2.0`), `pet_show_bubble` and `pet_show_hover` (display toggles, default `true`), `pet_bubble_font_size` and `pet_hover_font_size` (independent font sizes in logical px, default `12`, clamped `8–28`, not scaled by `pet_scale`). Detailed schema is in `doc/design.md`.
- `pet_position.rs` — Startup placement and last-position persistence without any settings UI: stores the window top-left physical coordinates in `window.json` under the state dir (`logging::log_dir()`, next to `pets.log`; never in `config.json` or logs). On startup, restores the last saved position (clamped into its monitor's work area if that monitor is still present) or, when no position is saved or the saved point is off-screen, places the pet at the bottom-right of the primary monitor with a `24 × scale_factor` margin. On X11/Windows/macOS it uses `outer_position`/`set_position`; on WSLg/Wayland, where Wayland clients cannot position top-level windows, it uses the embedded ASCII-only `wslg_position.ps1` (`-Mode move|corner|get`) to query/move the Windows `RAIL_WINDOW` from a background thread after the window is mapped (retrying up to 6 × 250 ms). Other native Wayland environments are skipped (compositor default). Position is saved on drag end (`pet_drag_end`), layout clamping (`save_on_layout_change`), and `RunEvent::ExitRequested` (`save_on_exit`), deduplicated against the last written value so hover-driven layout changes do not churn the file.
- `pet_layout.rs` — Computes the pet window logical size from scale, independent bubble/hover font sizes, visibility toggles, and current hover visibility: height = status bubble area (only when shown, `ceil(font × 1.5 + 14)`) + pet body (`152px × scale`) + hover popup area (only when enabled and visible, `ceil(font × 4.35 + 26)`); width is `max(260, round(body + 72))`. With defaults at scale 1.0 the window is 260×184 without the hover popup and 260×263 with it. On config or hover-visibility changes it resizes the `main` window while preserving the pet body's screen center, clamps the window to the monitor work area, and never alters focus or `skip_taskbar`.
- `skins.rs` — Custom pet-skin persistence: loads/saves `~/.config/opencode-pets/skins.json` next to `config.json`, validates names/IDs and that every image is a supported image data URL for a known state; rejects unknown states, the reserved `deepseek` ID, and empty skin image sets, and sanitizes entries on load. `deepseek` is the packaged built-in skin and is never written to `skins.json`.
- `launcher.rs` — Implements `打开 OpenCode`. Tries OpenCode Desktop first: uses `opencode_desktop_path` if set (file, directory, `.app` bundle, or Windows shortcut), otherwise guesses common install locations per platform (Windows `%LOCALAPPDATA%\Programs\ai.opencode.desktop\opencode-desktop.exe`, macOS `/Applications/OpenCode.app`, Linux PATH/common dirs, WSL `/mnt/c/Users/*/AppData/Local/Programs/...`). If Desktop spawn fails, resolves the CLI from `opencode_cli_path` or guesses common locations/PATH and opens a terminal window running it (`x-terminal-emulator`/`gnome-terminal`/`xterm`… on Linux, `osascript` Terminal on macOS, `cmd /C start … cmd /K` on Windows). Only when both fail does it return an error (logged and surfaced as `pet-notice`).
- `menu.rs` — Right-click menu popup window and system tray:
  - The pet context menu is an independent transparent, borderless, always-on-top, taskbar-less window (`menu`, pre-created hidden from `tauri.conf.json`, page `menu.html`, 210×266 to exactly fit the 7 items + 3 separators). It is shown at the actual click point: the frontend `contextmenu` handler passes `clientX`/`clientY` and `devicePixelRatio` to `pet_show_context_menu`, and the backend computes physical position as main window inner position + click offset × scale (falling back to `app.cursor_position()`), then clamps only if needed to the work area of the monitor containing that point and re-asserts topmost. This replaces native popup menus, which on GTK close on right-button release and misplace under scaling, and gives consistent styling cross-platform.
  - Menu items (in `menu.html`, each with `data-action`, top to bottom): `打开 OpenCode` (`open_opencode`), `查看日志` (`logs`), `刷新状态` (`refresh` → emits `pet-refresh`), dynamic `置顶 / 取消置顶` (`toggle_topmost`, label refreshed from config on `menu-shown` and `topmost-changed`), separator, `设置…` (`settings`), separator, `隐藏宠物` (`hide`), `退出` (`quit`).
  - Dismissal: the menu page hides itself on `blur` (guarded against immediate post-show blur), Esc, clicking the transparent margin, or a right-click; selecting an item calls `pet_menu_action`, which hides the menu and dispatches the action.
  - Tray icon (`pet-tray`, embedded `icons/icon.png`): left click shows/focuses the pet window; its right-click menu provides the exact same entries/actions as the pet context menu — `打开 OpenCode`, `查看日志`, `刷新状态`, `置顶 / 取消置顶`, separator, `设置…`, separator, `隐藏宠物`, `退出`. The tray menu is rebuilt whenever `always_on_top` changes (save or menu toggle) so its topmost label stays in sync. IDs (`pet.action.*`) are dispatched by `handle_menu_event` to the same `perform_action` helper.
  - Errors are logged and surfaced to the pet as a `pet-notice` toast.
- `always_on_top.rs` — Periodic (600 ms) topmost watchdog while `always_on_top` is enabled: on Windows calls `SetWindowPos(HWND_TOPMOST, SWP_NOACTIVATE|…)` on visible pet/menu windows, on Linux calls GTK `set_keep_above(true)` + GDK `raise()`, on macOS re-applies `set_always_on_top(true)`. It never steals focus, respects the settings toggle, and raises the menu above the pet when the menu is visible. This is needed because `set_always_on_top(true)` alone is a no-op once already set and other topmost windows can still cover the pet.
- **WSLg topmost bridge** — Under WSLg each Linux window is a Windows `RAIL_WINDOW` owned by `msrdc.exe` (title `OpenCode Pets (Ubuntu-… )`), while Weston's XWM does not implement `_NET_WM_STATE_ABOVE`, so GTK keep-above/raise cannot lift the pet above active Windows apps. When running under WSLg (`/mnt/wslg` exists and Windows PowerShell is available), enabling always-on-top also starts a long-lived hidden PowerShell watcher (`wslg_topmost.ps1`, embedded via `include_str!` and written to the state dir) that every 250 ms calls `SetWindowPos(HWND_TOPMOST)` on visible `RAIL_WINDOW`s titled `OpenCode Pets` / `OpenCode Pets Menu` (with optional distro suffix), mains first and menu last so the menu stays on top; it never activates or steals focus and stops itself after ~15 s with no visible matching window. Disabling the toggle kills the watcher and runs `-Mode clear` (`HWND_NOTOPMOST`); app exit kills the watcher; showing the pet (`show_pet_window` → `promote`) restarts the watcher if it timed out while hidden. The script must remain ASCII-only because Windows PowerShell 5.1 reads BOM-less scripts as ANSI. A companion script (`wslg_position.ps1`, also ASCII-only) provides `-Mode get|move|corner` to query/move the pet's `RAIL_WINDOW` for startup placement and position saving under WSLg.
- `autostart.rs` — Login autostart synchronization (`sync(enabled)`), idempotent so app startup repairs the registered path/state and saving settings applies changes immediately. Native Linux writes `$XDG_CONFIG_HOME/autostart/opencode-pets.desktop` (default `~/.config/autostart/...`, `Exec` quoting per Desktop Entry spec; AppImage uses the stable `APPIMAGE` path when set); native Windows writes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value `OpenCodePets` via `reg.exe`; macOS writes `~/Library/LaunchAgents/com.opencodepets.app.plist`. Under WSL/WSLg (`WSL_DISTRO_NAME` or a `microsoft` kernel release) Linux XDG autostart is not triggered by Windows logon, so the embedded ASCII-only `wslg_autostart.ps1` (written to the state dir) registers a Windows Task Scheduler `AtLogOn` task `OpenCodePets` for the current user (5 s delay, `LogonType Interactive`, no execution time limit) that runs `wsl.exe -d <distro> --exec "<current exe>"`; it skips re-registration when the existing task already matches, and disabling unregisters the task. Registration failures are returned to the settings UI and logged.
- `updater.rs` — GitHub Releases update check and self-update (no Tauri updater plugin / `latest.json` required):
  - `GET https://api.github.com/repos/ykjoe/opencode_pets/releases/latest` (20 s timeout, no auth) is compared as semver against the running app version (`app.package_info().version`, i.e. `tauri.conf.json` `version`); draft/prerelease releases are rejected. The result is cached in a static `CheckedUpdate` and broadcast via `update-info`; `pet_get_update_info` returns the cached `UpdateInfo` (or an unchecked snapshot with the current version). Startup runs one silent check (1 s delay, logging only); the settings page can trigger `pet_check_update` manually (concurrency-guarded, blocking work on `spawn_blocking`).
  - Asset selection by target platform + run mode: Linux x86_64/aarch64 picks the AppImage asset when `APPIMAGE` is set, otherwise the portable `-bin` asset; Windows x86_64/arm64 picks the portable `-bin.exe` when the install directory is writable, otherwise MSI (preferred) or NSIS setup. Unsupported platforms (macOS), missing assets, debug builds (`cfg!(debug_assertions)`), unwritable install directories and missing SHA-256 digests still report `has_update = true` with a `can_install = false` + `install_hint` (open GitHub release page manually).
  - Security: the download URL must be under `https://github.com/ykjoe/opencode_pets/releases/download/`, the release URL under `https://github.com/ykjoe/opencode_pets/releases/`, asset file names are restricted to `[A-Za-z0-9._-]`, and the Release asset's GitHub `digest` (`sha256:<64 hex>`) is verified while streaming to disk (size mismatch or digest mismatch aborts before install). Progress is pushed as `update-progress` `{ stage, downloaded, total }` (`downloading` / `verifying` / `installing`).
  - Install (`pet_install_update`, concurrency-guarded): Linux/WSL copies the verified asset next to the target, chmods `0755` and atomically `rename`s over the current executable / `$APPIMAGE`, then spawns the new binary and exits the old process; Windows writes the embedded ASCII-only PowerShell helper (`updater_replace.ps1` for portable exe replacement, `updater_installer.ps1` for silent MSI/`msiexec /qn` or NSIS `/S` with `-Verb RunAs` when needed) to `%TEMP%\opencode-pets-update`, starts it hidden (`CREATE_NO_WINDOW`), and exits so the helper can wait for the process to release the exe, apply the update and relaunch it (log: `%TEMP%\opencode-pets-update\apply-update.log`).
- `anim.rs` — Event-driven animation clock for the built-in WebM skin. While the frontend reports an active built-in animation (`pet_anim_set_active(true)`), a Rust thread emits `pet-anim-tick` to the `main` window about every 30 ms; when inactive (`false`, custom skin, GIF fallback, or unload) it blocks on a condition variable and emits nothing. This exists because some Linux WebKitGTK/WSLg environments suspend page timers and `requestAnimationFrame`; tick events keep firing, and the frontend draws time-based frames in the listener. The thread is platform-independent.
- `logging.rs` — Runtime log sink that appends timestamped lines to an in-memory ring buffer and to `~/.local/state/opencode-pets/pets.log` (Windows `%LOCALAPPDATA%\opencode-pets\pets.log`), deduplicating recent errors across a 32-key window. Never logs secrets.
- `capabilities/default.json` — Grants `core:default` to the `main`, `menu`, `settings`, and `logs` windows so frontend `invoke`/`listen` work.
- `tauri.conf.json` — Main window: initial 260×184 (default scale 1.0 with 12px bubble font: 32 top bubble area + 152 pet; the 79px hover area is added dynamically while the popup is visible, for 260×263 total), `decorations: false`, `transparent: true`, `alwaysOnTop: true`, `skipTaskbar: true`, `shadow: false`, non-resizable, non-maximizable, non-minimizable; resized at startup/save by `pet_layout.rs`. Menu window: 210×266, same flags plus `visible: false`, `url: "menu.html"`. `withGlobalTauri: true`; CSP `default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; img-src 'self' data:; media-src 'self'` (restricts scripts to local module files while allowing the bundled offline WebM WASM decoder; `data:` images are user-uploaded skin previews/images; media from local bundled assets). Runtime also enforces `set_skip_taskbar(true)` on `main`/`menu` and `set_skip_taskbar(false)` on lazily created `settings`/`logs`, so the pet has only the tray icon while the settings/logs windows keep their taskbar entries.

**Inputs:** Tauri commands from frontends, native menu/tray events, config file on disk.
**Outputs:** `MonitorState`, conversation list, config, logs, Tauri events (`monitor-event`, `pet-refresh`, `pet-notice`, `pet-anim-tick`, `config-changed`, `skins-changed`, `topmost-changed`), tray menu, sub-windows, Desktop/CLI client launch.

### 3.3. Web frontends

**Location:** `src/`

**Responsibility:** Renders the floating pet and its auxiliary windows. Communicates with the backend exclusively through Tauri commands and events. Never accesses the OpenCode server directly. Fully offline: no CDN, no inline scripts (CSP-safe).

**Floating pet (`index.html`, `style.css`, `main.js`):**
- The page background is fully transparent; only the pet body is visible over a soft drop shadow. No panels, headers, status bar, decorative background, aura/glow, emoji badges, `z Z`, or CSS motion effects are drawn on the pet: all state animation comes solely from the built-in WebM/GIF assets (custom skins simply show their state image). The default built-in skin (`DeepSeek 大肥鱼`, ID `deepseek`) plays bundled 16:9 transparent WebM animations from `assets/skins/deepseek/` (derived from dsh-pet, MIT, see `NOTICE.txt`). Playback does **not** use a native `<video>` element: Tauri's embedded asset protocol has no Range support and Linux WebKitGTK/GStreamer loses the VP9 alpha plane, so `webm-player.js` lazily loads the bundled `@libav.js/variant-webm-vp9` 6.11.9 WASM decoder (`vendor/libav/`, LGPL-2.1, see `NOTICE.txt`), demuxes each WebM once (packets + codecpar cached), stream-decodes `libvpx-vp9` in batches of 16, converts `YUVA420P` (format 33) to RGBA in JS, crops to the shared `{x:152,y:0,w:300,h:338}` character region, and draws frames to `<canvas id="pet-canvas">` (300×338 backing store; CSS scales it with `--pet-size`). The decoded-frame queue is bounded (high-water 48, resume at ≤24) and frames are chosen by elapsed time. A fresh decoder loop is started at end-of-stream for the next loop. If WASM initialization, loading or decoding fails (for example a CSP without `'wasm-unsafe-eval'`), the whole built-in skin falls back to the matching bundled GIF animation, then to static `assets/deepseek.webp` if no GIF is available. Custom skins display the user-uploaded image for each state (falling back to `idle`, then any uploaded image, then static art); switching to a custom skin stops the WebM player and deactivates the animation clock.
- **Animation clock**: because page timers/rAF can be suspended in some WebKitGTK/WSLg setups, `main.js` registers the `pet-anim-tick` listener and calls `WebmPlayer.tick()` on each event. It toggles `pet_anim_set_active` so Rust only emits ticks while a built-in WebM animation is playing; drawing itself uses timestamps, not a page timer.
- The behavior state machine is mutually exclusive and fixed across all skins: `behaviorForState(MonitorState, interaction?)` returns exactly one of `disconnected | error | drag | wave | coding | terminal | researching | thinking | tool | waiting | working | idle` — applied as a single `behavior-*` class on the pet element and as `data-behavior` on the status bubble. `busy` was removed from both the state machine and settings because it is not an OpenCode native hook. `drag` (悬空反馈) and `wave` (点击回应) are client-side high-priority interaction states with priority `drag > wave > (all OpenCode states)`: they interrupt the currently playing action immediately; `wave` exits after one full animation cycle, `drag` exits only after the pointer is released **and** one full cycle has played (while dragging, the clip loops). The state selects the active skin's per-state asset (`skins.js`): built-in WebM maps `idle→待机呼吸休闲`, `working→忙碌点按`, `thinking→工作状态-思考冒泡`, `coding→写代码`, `terminal→原地敲击桌面互动`, `researching→轻快记录`, `tool→清点归档`, `waiting→原地踱步张望`, `error→垂头叹气冒汗`, `drag→悬空挣扎`, `wave→元气挥手`, `disconnected→原地小憩沉眠` (`drag`/`wave` share the action catalog's dsh-pet clips); custom skins use their uploaded image for that state (falling back to `idle`, then any uploaded state image). The 12 state-machine IDs match the settings upload slots one-to-one (`SKIN_STATES` frontend ↔ `src-tauri/src/skins.rs` validation). `skins.js` also keeps a Settings-only catalog: `OPENCODE_MATCHED_STATES` contains the 9 states backed by native OpenCode events (idle, working, thinking, coding, terminal, researching, tool, waiting, error) with their source hooks; `CLIENT_RUNTIME_STATES` contains the client-side states `drag` / `wave` (`highPriority: true`, rendered with a `*` suffix in Settings) and the connection-fallback state `disconnected` (`nativeHook: false`); `OPENCODE_UNMAPPED_STATES` groups all remaining OpenCode v2 event hooks under the “Opencode hooks” section — session retry/compaction/permission/form/inbox/lifecycle/config/revert/usage, `server.connected`, project/config/model/MCP/credential updates, PTY/shell processes, TUI, experimental and server-log events — with no behavior mapping. Unmapped hooks are display-only and never enter `behaviorForState`; custom-skin validation accepts only the 12 state-machine IDs. Built-in-only dsh-pet animations are cataloged in `SKIN_PLAY_ACTIONS` (玩耍) / `SKIN_ACTION_ANIMATIONS` (动作, with `highPriority` flags on `action-drag` / `action-wave`) for the Settings tabs; the idle play pool additionally drives the auto-play scheduler below. A `鸣谢` line at the bottom of the skin editor credits dsh-pet (`https://github.com/PC2005-cloud/dsh-pet`, MIT) and opens via `pet_open_url`. The pet body itself has no CSS state styling (no aura, colored glow, badge emoji, `z Z`, or simulated motion); state color is limited to the status bubble's border/accents:
  - `disconnected` — shown when no server is reachable.
  - `error` — when any conversation status is `error`.
  - `coding` / `terminal` / `researching` / `thinking` — when any conversation carries the matching finer `activity` (`coding` > `terminal` > `researching` > `thinking` when several are active), derived from the active session's latest message/tool.
  - `tool` — when any conversation status is `tool_calling` (running tool not mapped to a finer activity).
  - `waiting` — when any conversation status is `waiting_input` (also set when a running `question` tool is detected).
  - `working` — when `active_conversations >= 1`.
  - `idle` — otherwise.
- **Top status bubble**: a single-line bubble directly above the pet (in a top region sized from `pet_bubble_font_size`) that is hidden most of the time and briefly shown for 5 seconds every 60 seconds (also for 5 seconds after startup/toggling on, and continuously while the pointer hovers over the pet alongside the bottom popup). Its content is derived from the fixed state machine and `MonitorState`: it shows the **title** of the current in-progress conversation (matching the active state and truncated to 24 code points), with status-phrase fallbacks when there is no title or no active conversation: `未连接 OpenCode`, `任务出错了`, `写代码中`, `执行命令中`, `查资料中`, `思考中`, `调用工具中`, `等你回复`, `工作中`, `空闲中`, `被拖拽中`, `点击回应`. It no longer shows `total_conversations`. CSS keeps one line with ellipsis; temporary `pet-notice` messages overlay the same slot for ~3.2s. Controlled by `pet_show_bubble`; its font size is `pet_bubble_font_size` and does not follow pet scale.
- **Bottom hover info popup**: hovering the pet body shows a custom popup whose position is fixed directly below the character (not following the cursor, no native `title` tooltip). It has three lines without prefix labels: (1) behavior text + active count (`状态 · 活跃 N`), (2) the current conversation's model ID (`Conversation.model`, e.g. `deepseek-v4.1-flash-free`, or `—`), (3) the server device name directly (`MonitorState.device_name`: WSL distro name such as `Ubuntu-22.04` for local loopback connections under WSL, otherwise the server's `/api/info` hostname, falling back to hostname env vars, or `—`). It does not show `total_conversations`; the server IP/URL is not shown. It hides on mouse leave. Controlled by `pet_show_hover`; its font size is `pet_hover_font_size` and does not follow pet scale. While hidden no window height is reserved; on hover the backend resizes the window taller and shrinks it back on leave.
- **Display scale & fonts**: `pet_scale` is applied as the CSS variable `--pet-scale` (pet box `152px × scale`, GIF/image character `148px × scale`, cropped WebM canvas about `138px × scale` high with width auto) and matched by `pet_layout.rs`; bubble and hover font sizes are separate CSS variables `--bubble-font-size` / `--hover-font-size` (default 12px, 8–28px) and are never multiplied by pet scale. Toggling display settings comes from `monitor_get_config` on load, `config-changed`, and `skins-changed`.
- Left-button dragging: pointer down → pointer capture → after a ≥4px movement threshold the pet enters the high-priority `drag` state and calls `pet_drag_begin`. On X11/Windows/macOS it records the window origin and the frontend streams `pet_drag_move(dx, dy, dpr)` calls (one in flight, cumulative absolute target, clamped to the work area); because the window is moved by `set_position` instead of the OS drag loop, the webview always receives `pointerup`. On Wayland/WSLg `pet_drag_begin` starts compositor-native `start_dragging()` and returns `true`, so no `pet_drag_move` calls are sent; pointer release/blur (or a safety timeout) ends the drag. Release marks the drag released, `pet_drag_end` clears state and saves the new position (`window.json`), and the state exits once one full action cycle has played. Clicks after a drag do not trigger the click response. On startup the pet is placed at the last saved position, or at the primary monitor's bottom-right corner when none exists (no settings entry; see `pet_position.rs`).
- Single click plays the high-priority `wave` (点击回应) interaction for one animation cycle (WebM `onCycleEnd`, GIF fallback / custom static image via a fixed-duration timer); double-click still opens OpenCode (the first click of a double-click also starts the wave).
- Right-click prevents the web context menu and invokes `pet_show_context_menu` with the click point (`clientX`/`clientY`/`dpr`), which shows the separate `menu` popup window exactly at the click (clamped only when needed to stay inside the monitor work area; not clipped by the small transparent pet window).
- Listens for `monitor-event` (filtered by `server_id`; v2 lifecycle/tool/shell/permission event types plus legacy message/tool events trigger a coalesced refresh), `pet-anim-tick` (advance the WebM canvas), `pet-refresh`, `pet-notice` (temporary bubble), `config-changed` (reload config + active skin → refresh → unsubscribe then resubscribe SSE), and `skins-changed` (reload active skin only, applying edits live without reconnecting). Listeners are saved and unregistered on `beforeunload` together with SSE unsubscribe.
- Refreshes are single-flight: concurrent SSE/polling/manual triggers coalesce into one in-flight refresh plus at most one queued follow-up (with a short trailing debounce), and a sequence guard drops stale responses after a server switch. Skin loads are sequence-guarded so out-of-order responses cannot override a newer skin.
- Initializes by loading the active server ID and active skin (`monitor_get_config` + `pet_get_custom_skins`; unknown skin ID falls back to built-in DeepSeek), refreshing state, subscribing to SSE, and starting a 5-second polling fallback timer.
- **Idle play animations**: while the OpenCode behavior stays `idle` (and no interaction is active) for `pet_idle_play_secs` seconds (default 300, settings slider 10–3600s, built-in skin only), the frontend randomly picks one `SKIN_PLAY_ACTIONS` clip and plays it once (WebM `loop: false` + `onCycleEnd`; GIF fallback uses a 9.6s fixed-cycle timer), then returns to the idle animation and restarts the timer. Any interaction, state change, or skin switch cancels the play action. The check is driven both by the `pet-anim-tick` listener and a 1s `setInterval` fallback.
- **Pet interactions**: left-button dragging starts only after the pointer moves ≥4px so clicks/double-clicks stay clean; double-clicking the pet launches `pet_open_opencode` (same Desktop-first, CLI-terminal-fallback behavior as the menu item), with errors logged and shown as a `pet-notice`. Right-click opens the context menu; mouseenter/mouseleave toggles the hover popup and its dynamic window height.
- `tauri.js` centralizes lookup of `window.__TAURI__.core.invoke` and `window.__TAURI__.event.listen`.

**Context menu window (`menu.html`, `menu.css`, `menu.js`):**
- Pre-created hidden transparent window (`menu`) with a rounded themed menu card (light/dark via `data-theme`) and 7 action buttons plus separators; sized 210×266 to fit all items with no empty bottom margin. The topmost item label/icon updates from `monitor_get_config` on `menu-shown` and from `topmost-changed`.
- Positioned by the backend at the cursor and clamped to monitor bounds so it never opens off-screen; focused on show so clicking elsewhere triggers `blur` and closes it.
- Clicking an item invokes `pet_menu_action` with the action name; the backend hides the window first, then performs it.

**Settings window (`settings.html`, `settings.js`):**
- Opened from the pet right-click menu or tray (`settings.html`, label `settings`, 760×640), normal decorated resizable window, themed via `data-theme` from the saved `theme` preference. It has two tabs: **基本设置** (all existing sections) and **宠物形象** (pet display settings + skin cards).
- **宠物显示 section** (top of 宠物形象 tab): “宠物大小” slider (`pet_scale`, 50%–200%, step 5%), “顶部状态气泡字号” slider (`pet_bubble_font_size`, 8–28px, step 1), “悬停信息弹窗字号” slider (`pet_hover_font_size`, 8–28px, step 1), “顶部任务状态气泡” toggle (`pet_show_bubble`), “悬停信息弹窗” toggle (`pet_show_hover`), and a second “窗口置顶” toggle (`always_on_top`, synced with the basic-settings toggle and `topmost-changed`).
- **宠物形象 tab**: lists skin cards (a radio selector, preview thumbnail, name, built-in/custom tag, and upload/state summary) for the built-in `DeepSeek 大肥鱼` and every custom skin. Built-in has no edit button; every custom skin has an **编辑** button on the right. “＋ 新建自定义形象” opens the editor modal with a name field and three sub-tabs: **玩耍** (built-in dsh-pet play animation previews such as 玩魔方/三球抛接/下五子棋/撸猫/荡秋千), **动作** (built-in dsh-pet move/interaction previews such as 螃蟹走路/原地漂浮踏步/原地左转奔跑/东张西望/拖拽/点击回应), and **OpenCode 状态** (one upload slot per state-machine state: 9 native OpenCode states plus the `disconnected` connection-fallback card, matching `SKIN_STATES`; also the “Opencode hooks” section listing the remaining read-only unmapped hooks labeled “暂无动作”). Uploaded images are resized to ≤512px (small GIFs kept as-is) and saved as data URLs via `pet_save_custom_skin`. The review/edit modal (both “查看” for built-in and “编辑” for custom) shows bundled GIF previews for built-in states and hook/description cards for unmapped hooks with no upload controls. Custom skins can also be deleted from the editor. Selecting a skin updates local `pet_skin_id` and is persisted by “保存设置”; custom skin edits save immediately and emit `skins-changed`.
- **Server table** (columns: selected radio, 名称, 地址, 密码, 状态/版本, 操作):
  - First row is the auto-discovered local OpenCode (`active_server_id = null`), shown as a real table row with its probed address, version, and connection status from `monitor_probe_server(null)` (no generic “auto discover” option card). A “重新探测” button re-runs the probe.
  - User-defined server rows edit name, URL (blank = auto discovery), password (blank = read `~/.config/opencode/service.json`), can be selected as active via radio, added, or deleted.
  - The checked radio and highlighted row indicate the currently monitored server.
- **打开 OpenCode section**: “OpenCode Desktop 地址” (`opencode_desktop_path`) and “OpenCode CLI 地址” (`opencode_cli_path`) text fields; blank means auto-guess common install locations/PATH. When empty, the placeholder shows the actual guessed path from `pet_get_launch_hints` (the plain `<path>` itself), or a “not found” hint if guessing failed.
- **Pet & appearance section**: “窗口置顶” toggle (`always_on_top`), “开机自启动” toggle (`autostart`; WSL uses the Windows logon scheduled task), and “界面主题” select (`system` / `light` / `dark`, live preview).
- **版本与更新 section** (bottom of 基本设置): shows `当前版本 vX.Y.Z` from `pet_get_update_info` plus a status line (unchecked / checking / 已是最新版本 with check time / 发现新版本 with `can_install` hint), a **检查更新** button (`pet_check_update`), and when a newer release exists a details card with version + selected asset name/size, `install_hint` when auto-install is unavailable, release notes rendered as plain text (`textContent`, truncated to 8000 chars), **下载并安装更新** (`pet_install_update`, only when `can_install`), and **打开发布页面** (`pet_open_url` with the allow-listed GitHub release URL). During install it shows a progress bar + stage text driven by `update-progress` (`update-info` from the startup silent check updates the section live while the settings window is open).
- “保存设置” sends the whole config (including `autostart`, `pet_skin_id`, `pet_scale`, `pet_show_bubble`, `pet_show_hover`, `pet_bubble_font_size`, `pet_hover_font_size`) via `monitor_save_config`; backend synchronizes autostart, normalizes/saves, applies always-on-top (including enabling/disabling the topmost watchdog), taskbar flags, pet window layout and native theme to windows, refreshes the tray menu, and emits `config-changed`, so the pet reloads its skin/display settings, resizes, reconnects, and menu/logs/settings themes refresh without restart.

**Logs window (`logs.html`, `logs.js`):**
- Opened from `查看日志` (`logs.html`, label `logs`), normal decorated window, themed via `data-theme`. Shows log file path and live in-memory logs, refreshing every second, with a manual refresh button.

**Theme handling (`theme.js`, CSS variables):**
- Preference stored in config (`system` / `light` / `dark`). `theme.js` listens to `prefers-color-scheme` for `system`, resolves to `light` or `dark`, and sets `<html data-theme>`; `panel.css` and `menu.css` define CSS variables for both themes. Backend also calls `window.set_theme` so native decorations follow the chosen theme. The pet window itself is transparent and has no background to theme.

### 3.4. OpenCode background server

**Location:** External system, already running on the local machine.

**Responsibility:** Provides conversation list, active-session state, server info, SSE events, and the web UI via its v2 HTTP API. Auto-discovered via the runtime state file / `opencode service status`, or addressed by a user-configured local URL. Authenticated via HTTP Basic Auth using the configured password or the password in `~/.config/opencode/service.json`.

**Inputs:** Authenticated HTTP requests from `opencode_monitor`.
**Outputs:** Conversation data, status updates, SSE events, web UI.

### 3.5. OpenCode Desktop / CLI client

**Location:** External software installed on the user's machine, not managed by OpenCode Pets.

**Responsibility:** The user-facing OpenCode client. “打开 OpenCode” tries to launch OpenCode Desktop first; if it cannot be found/started, it opens a terminal window running the OpenCode CLI. The backend only spawns the client executable on explicit user action; it never starts, stops, restarts, proxies, or otherwise manages the OpenCode background server.

---

## 4. Integration with OpenCode Server

### 4.1 Service Discovery and Configured Servers

Server addressing has two modes:

1. **Auto-discovery (`server_id = None`)** — `discovery.rs` first reads OpenCode's runtime state file `$XDG_STATE_HOME/opencode/service.json` (default `~/.local/state/opencode/service.json`), written by the `opencode serve --service` process, containing the live `url`, `pid`, `version`, and `id`. If that file is missing or invalid, it falls back to `opencode service status` and parses the URL from stdout (e.g. `http://127.0.0.1:49374`). The port is dynamically assigned by OpenCode and must not be hardcoded in any source file.
2. **Configured profile (`server_id = Some(id)`)** — the `ServerProfile` stored in `~/.config/opencode-pets/config.json`. A non-empty `url` is used directly; a blank `url` still uses auto-discovery. A non-empty `password` is used directly; a blank `password` falls back to `~/.config/opencode/service.json`.

### 4.2 Authentication

Passwords come from the selected profile or, when left blank, the `"password"` field in `~/.config/opencode/service.json`. Requests send `Authorization: Basic base64("opencode:<password>")`.

### 4.3 Data Fetching

Only read conversation list and status via the OpenCode v2 API (no plugin required):
1. **HTTP polling** — `GET /api/info` (server version), `GET /api/session` (sessions list), `GET /api/session/active` (running session map). Used for initial state and as a 5-second fallback.
2. **SSE real-time stream** — `GET /api/event`, consumed in a dedicated background thread on the Tauri backend using a separate blocking HTTP client with a 10-second connect timeout and a 30-second per-operation idle/read timeout but no total stream timeout (normal HTTP polling keeps its 10-second total timeout; using that client for SSE caused `error decoding response body` disconnects every 10 seconds, while a forever-blocked read leaked old subscription threads). Each parsed `ServerEvent` is emitted to the frontend as the `monitor-event` Tauri event with `{ server_id, event }`; the thread reconnects every 5 seconds if the stream ends or fails. Re-subscribing increments a generation counter so stale threads stop emitting, and the frontend unsubscribes before resubscribing and on unload.

### 4.4 Degradation

On network error, authentication failure, or server not running: degrade gracefully. Return an error from the command, set pet behavior to `disconnected`, and continue polling. Never crash or block the Tauri main thread. Connection steps and failures are written to the log file and visible in the logs window.

---

## 5. Internal Communication

| Path | Mechanism | Notes |
|------|-----------|-------|
| `opencode_monitor` sub-modules | Rust function calls | Same crate, direct module calls |
| Tauri backend ↔ `opencode_monitor` | Rust function calls | `commands.rs` calls crate functions |
| Tauri backend ↔ pet frontend | Tauri IPC (invoke + listen) | Commands: `monitor_init`, `monitor_poll_state`, `monitor_get_conversations`, `monitor_subscribe_events`, `monitor_unsubscribe_events`, `monitor_get_config`, `monitor_save_config`, `monitor_log`, `monitor_get_logs`, `monitor_get_log_path`, `pet_show_context_menu`, `pet_hide_menu`, `pet_menu_action`, `pet_drag_begin`, `pet_drag_move`, `pet_drag_end`, `pet_hide`, `pet_quit`, `pet_open_settings`, `pet_open_logs`, `pet_open_opencode`, `pet_open_url`, `pet_get_custom_skins`, `pet_save_custom_skin`, `pet_delete_custom_skin`, `pet_hover_set_visible`, `pet_anim_set_active`; Events: `monitor-event`, `pet-refresh`, `pet-notice`, `pet-anim-tick`, `config-changed`, `skins-changed`, `topmost-changed` |
| Tauri backend ↔ context menu window | Tauri IPC (invoke + listen) | Commands: `pet_menu_action`, `pet_hide_menu`, `monitor_get_config` (topmost label); Events: `menu-shown`, `config-changed`, `topmost-changed` |
| Tauri backend ↔ settings/logs frontends | Tauri IPC (invoke) | Settings: `monitor_get_config`, `monitor_save_config`, `monitor_probe_server`, `pet_get_launch_hints`, `pet_get_custom_skins`, `pet_save_custom_skin`, `pet_delete_custom_skin`; listens `topmost-changed`; Logs: `monitor_get_logs`, `monitor_get_log_path` |
| Tray menu ↔ backend | Tauri menu events | Single global handler in `main.rs` dispatches `pet.action.*` tray IDs defined in `menu.rs` to `perform_action` (same actions as the pet popup menu) |
| Backend ↔ config files | Filesystem JSON | `$XDG_CONFIG_HOME/opencode-pets/config.json` (app settings) and `skins.json` (custom skin images as data URLs); default `~/.config/opencode-pets/` |
| Backend ↔ OpenCode Desktop / CLI | Process spawn on user action | User-initiated `打开 OpenCode` only; Desktop first, terminal CLI fallback; error only if both fail |

---

## 6. Data Model Overview

Detailed data model is defined in `doc/design.md`. Summary:

- **`Conversation`**: id, title, status, last_message_at, message_count, token_count, activity (optional), model (optional string from `/api/session` `model.id`).
- **`MonitorState`**: connected, server_url, server_version, device_name, active_conversations, total_conversations, conversations, updated_at.
- **`ServerProfile`**: id, name, url (blank = auto-discover), password (blank = service.json).
- **`AppConfig`**: servers (`Vec<ServerProfile>`), active_server_id (`Option<String>`, `None` = auto-discovered local server), always_on_top (`bool`, default `true`), autostart (`bool`, default `false`), theme (`system | light | dark`, default `system`), opencode_desktop_path (`String`, blank = auto-guess), opencode_cli_path (`String`, blank = auto-guess), pet_skin_id (`String`, default `deepseek`), pet_scale (`f64`, default `1.0`, `0.5–2.0`), pet_show_bubble (`bool`, default `true`), pet_show_hover (`bool`, default `true`), pet_bubble_font_size / pet_hover_font_size (`f64`, default `12`, `8–28`), pet_idle_play_secs (`f64`, default `300`, `10–3600`, idle play-animation interval in seconds).
- **`ServerProbe`**: server_url, server_version, connected, error.
- **`UpdateInfo`**: current_version, latest_version, has_update, checked, checked_at, release_url, release_notes, asset_name, asset_size, can_install, install_hint.
- **`PetBehavior`** (frontend-derived): `disconnected | error | drag | wave | coding | terminal | researching | thinking | tool | waiting | working | idle` — derived from `MonitorState` (including `Conversation.activity`) plus the high-priority client interactions `drag` > `wave`.

### Extension Direction: Single Floating Window, Multiple Pets

The current UI shows one pet driven by the active server profile. The data layer is already prepared for a future multi-pet layout:

- Configuration holds an ordered `servers` list with stable `id`s; each server's connection can be addressed independently by `server_id`.
- All monitoring commands accept an optional `serverId`; SSE events carry `server_id` so the frontend can route pushes to the right pet.
- Evaluating multiple servers will require resolving each configured profile in parallel and binding one pet instance/poll loop per server. That is intentionally not implemented yet; when implemented, `active_server_id` becomes the “primary/first pet” selection (or is replaced by an ordered pet list) and the pet layout must be re-planned in `doc/design.md`.

---

## 7. Security & Boundaries

- **Read-only monitoring**: `opencode_monitor` only reads conversation state. Never sends control commands to the OpenCode server.
- **No server management**: `opencode_monitor` and the backend never start, stop, restart, or proxy the OpenCode background server. `打开 OpenCode` only launches the separately installed OpenCode Desktop app (or, as fallback, a terminal running the OpenCode CLI) on explicit user action; this is launching a client, not managing or monitoring the server, and the backend must not add any server-control endpoints/subcommands.
- **No direct database access**: Never reads `~/.local/share/opencode/opencode.db`; all data comes via the OpenCode API.
- **Local-only**: Auto-discovery connects only to local addresses. User-configured profiles are intended for local OpenCode servers; the backend validates `http(s)://` but otherwise treats the URL as user-supplied.
- **No secret logging**: Runtime logs never contain the authentication password.
- **Credential storage**: The password field in `~/.config/opencode-pets/config.json` is stored in plain text (best-effort `0600` on Unix). Leaving it blank is recommended so credentials stay in `~/.config/opencode/service.json`.
- **CSP**: `default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; img-src 'self' data:; media-src 'self'`; all scripts are local module files, no CDN or inline scripts. `'wasm-unsafe-eval'` is required only to instantiate the bundled offline libav.js WebM decoder; no remote code or eval is allowed. `data:` images are limited to user-uploaded skin previews/images stored by the backend; animations and the decoder are bundled local assets with attribution/license notices in `src/vendor/libav/` and `src/assets/skins/deepseek/`.
- **Menu window bound to monitor**: The popup menu window opens exactly at the click point, is clamped only as needed to the work area of the monitor containing that point, and is hidden on focus loss, so it cannot linger above other applications.
- **Always-on-top durability**: Because OS topmost flags do not prevent other topmost/privileged windows from covering the pet and repeated `set_always_on_top(true)` calls may be no-ops, a low-frequency watchdog re-asserts topmost without stealing focus while the setting is enabled. Under WSLg, where the X11/Wayland hints cannot cross into the Windows host, a Windows-side PowerShell watcher sets `WS_EX_TOPMOST` on the `msrdc.exe` `RAIL_WINDOW`s for the pet and its menu.
- **Login autostart (opt-in)**: Only changes the current user's own login entries when `autostart` is enabled or disabled, never requires administrator privileges, and never launches or manages the OpenCode server. Under WSLg it registers a per-user Windows Task Scheduler logon task that calls `wsl.exe` for the current distro; the task and XDG `.desktop`/registry/LaunchAgent entries are removed when disabled.
- **Self-update**: Update checks only contact `api.github.com` for this repository's latest release; downloads are restricted to `https://github.com/ykjoe/opencode_pets/releases/download/`, file names are sanitized to `[A-Za-z0-9._-]`, and the update is only installed after the GitHub-provided SHA-256 `digest` verifies. Debug builds and unwritable installs never self-replace. On Windows, elevated installers (MSI/NSIS) are only run silently through the helper after the app exits; UAC still applies. The frontend never talks to GitHub directly.

---

## 8. Documentation Consistency

`ARCHITECTURE.md` describes system architecture. `doc/design.md` describes data models and runtime details. `doc/plan.md` describes milestones. When an implementation change affects architecture (new component, changed communication protocol, changed OpenCode integration, changed data model boundary), `ARCHITECTURE.md` and the relevant `doc/` file must be updated together. This is enforced in `AGENT.md`.
