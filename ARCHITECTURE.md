# Architecture Overview

OpenCode Pets is a Tauri-based desktop electronic pet application for OpenCode. Its core, the `opencode_monitor` Rust crate, acts as a client-side terminal connecting to an already-running OpenCode (2.x) background server. It only reads/monitors conversation state (how many conversations are active, per-conversation status, etc.) and drives the electronic pet's behavior and expressions based on that state.

Core tenet: `opencode_monitor` is a client terminal, not a manager. It never starts, stops, restarts, or proxies the OpenCode process.

---

## 1. Project Structure

```
opencode_pets/
├── Cargo.toml                  # Root crate manifest
├── Cargo.lock
├── ARCHITECTURE.md             # This document (system architecture)
├── AGENT.md                    # AI agent development constraints
├── doc/
│   ├── design.md               # Data model design (detailed, not architecture)
│   └── plan.md                 # Milestones and plan (planning, not architecture)
├── src/main.rs                 # Tauri application entry point
├── src-tauri/
│   ├── Cargo.toml              # Tauri backend crate manifest
│   ├── capabilities/
│   │   └── default.json        # Main-window capability (core IPC + events)
│   ├── tauri.conf.json         # Tauri config (withGlobalTauri enabled)
│   └── src/
│       ├── main.rs             # Tauri boot, logging init, command registration
│       ├── commands.rs         # Thin Tauri command wrappers over opencode_monitor
│       └── logging.rs          # In-memory + file log sink for diagnostics
├── crates/
│   └── opencode_monitor/       # Core monitoring crate
│       ├── Cargo.toml
│       └── src/
│           ├── lib.rs          # Public API re-exports
│           ├── discovery.rs    # Server discovery via `opencode service status`
│           ├── auth.rs         # Auth credential handling from service.json
│           ├── client.rs       # HTTP + SSE client to OpenCode server
│           └── model.rs        # Conversation / MonitorState data models
└── src/                        # Web frontend
    ├── index.html
    ├── style.css
    └── main.js
```

---

## 2. System Diagram

```mermaid
flowchart TD
    User[User] <-->|Interaction| Frontend[Tauri Web Frontend<br/>Electronic Pet UI]
    Frontend <-->|Tauri IPC<br/>commands / events| Backend[Tauri Rust Backend]
    Backend <-->|Rust function call| Monitor[opencode_monitor crate<br/>Rust core]
    Monitor <-->|HTTP + SSE<br/>local 127.0.0.1:<dynamic port>| OCSS[OpenCode Background Server<br/>opencode service]

    subgraph ClientSide [OpenCode Pets Client]
        User
        Frontend
        Backend
        Monitor
    end

    subgraph ServerSide [OpenCode 2.x Background Service]
        OCSS
    end

    style ClientSide fill:#e1f5fe,stroke:#01579b,stroke-width:2px
    style ServerSide fill:#fff3e0,stroke:#e65100,stroke-width:2px
```

Data flows from the user through the Tauri frontend and backend into `opencode_monitor`, which talks read-only to the already-running OpenCode background server on `127.0.0.1` via a dynamically assigned port.

---

## 3. Component Details

### 3.1. `opencode_monitor` crate

**Location:** `crates/opencode_monitor/`

**Responsibility:** Discovers, authenticates to, polls, and subscribes to real-time events from an already-running OpenCode background server. Exposes conversation list and monitor state to the Tauri backend via Rust function calls. This crate is a **client terminal**, not a server or manager — it never starts, stops, restarts, or proxies the OpenCode process.

**Sub-modules:**
- `discovery.rs` — Automatically finds the server URL without any hardcoded port. First reads OpenCode's runtime state file `$XDG_STATE_HOME/opencode/service.json` (default `~/.local/state/opencode/service.json`), which OpenCode writes with `url`, `pid`, `version` fields. If that file is missing or invalid, falls back to executing `opencode service status` and parsing the URL from stdout (e.g. `http://127.0.0.1:49374`).
- `auth.rs` — Reads the `"password"` field from `~/.config/opencode/service.json`. Requests use HTTP Basic Auth with username `opencode` and that password.
- `client.rs` — `reqwest` blocking client that fetches conversation list/active state over HTTP and consumes the `GET /api/event` Server-Sent Events stream for real-time `ServerEvent` delivery.
- `model.rs` — Defines `Conversation`, `ConversationStatus`, `MonitorState` data structures. Detailed schema is in `doc/design.md`.

**Inputs:** OpenCode server URL (discovered), auth password (from service.json).
**Outputs:** `MonitorState` struct, `Vec<Conversation>`, connection status.

### 3.2. Tauri backend

**Location:** `src-tauri/src/`

**Responsibility:** Hosts the desktop window, registers Tauri commands, and calls into `opencode_monitor`. Acts as the bridge between the Rust monitoring core and the Web frontend.

**Files:**
- `main.rs` — Tauri application boot, logging initialization, command registration.
- `commands.rs` — Thin wrapper functions that call `opencode_monitor` and return data to the frontend. Command names use `monitor_` prefix: `monitor_init`, `monitor_poll_state`, `monitor_get_conversations`, `monitor_subscribe_events`, `monitor_unsubscribe_events`, `monitor_log`, `monitor_get_logs`, `monitor_get_log_path`. Each connection step is logged for diagnosis.
- `logging.rs` — Runtime log sink that appends timestamped lines to an in-memory ring buffer and to `~/.local/state/opencode-pets/pets.log`, deduplicating repeated polling errors. Never logs secrets.
- `capabilities/default.json` — Main-window capability granting `core:default` so frontend `invoke`/`listen` work.
- `tauri.conf.json` — Enables `app.withGlobalTauri` so the frontend can use `window.__TAURI__.core.invoke` and `window.__TAURI__.event.listen` without any CDN.

**Inputs:** Tauri commands from frontend.
**Outputs:** `MonitorState`, conversation list, connection status events.

### 3.3. Web frontend

**Location:** `src/` (Tauri frontend directory)

**Responsibility:** Renders the electronic pet UI and the OpenCode monitoring dashboard. Communicates with the backend exclusively through Tauri commands and events. Never accesses the OpenCode server directly.

**Files:**
- `index.html` — Entry HTML, including right-click menu and log panel markup.
- `style.css` — Self-contained styles, no external CDN (offline-first).
- `main.js` — Frontend logic, Tauri invoke/listen calls, pet animation rendering, background blossom generation (CSP-safe, no inline script), SSE event handling, 5-second polling fallback, right-click context menu, and live log viewer.

**Inputs:** Tauri command responses, Tauri events from backend.
**Outputs:** Tauri commands (read-only requests), UI rendering.

### 3.4. OpenCode background server

**Location:** External system, already running on the local machine.

**Responsibility:** Provides conversation list, active-session state, server info, and SSE events via its v2 HTTP API. Discovered via `opencode service status`. Authenticated via HTTP Basic Auth using the password in `~/.config/opencode/service.json`.

**Inputs:** Authenticated HTTP/WebSocket requests from `opencode_monitor`.
**Outputs:** Conversation data, status updates.

---

## 4. Integration with OpenCode Server

### 4.1 Service Discovery

OpenCode provides two local discovery mechanisms, both used by `discovery.rs`:

1. **Runtime state file (primary)** — `$XDG_STATE_HOME/opencode/service.json` (default `~/.local/state/opencode/service.json`), written by the `opencode serve --service` process, contains the live `url`, `pid`, `version`, and `id`. Reading it requires no subprocess and follows the dynamic port immediately.
2. **CLI status command (fallback)** — `opencode service status` prints the server URL to stdout (e.g. `http://127.0.0.1:49374`).

The port is dynamically assigned by OpenCode and must not be hardcoded in any source file.

### 4.2 Authentication

Read the `"password"` field from `~/.config/opencode/service.json`. Requests send `Authorization: Basic base64("opencode:<password>")`.

### 4.3 Data Fetching

Only read conversation list and status via the OpenCode v2 API (no plugin required):
1. **HTTP polling** — `GET /api/info` (server version), `GET /api/session` (sessions list), `GET /api/session/active` (running session map). Used for initial state and as a 5-second fallback.
2. **SSE real-time stream** — `GET /api/event`, consumed in a dedicated background thread on the Tauri backend. Each parsed `ServerEvent` is emitted to the frontend as the `monitor-event` Tauri event; the thread reconnects every 5 seconds if the stream ends or fails.

### 4.4 Degradation

On network error, authentication failure, or server not running: degrade gracefully. Set `connected: false`, return empty conversation list, and let the frontend show "disconnected". Never crash or block the Tauri main thread.

---

## 5. Internal Communication

| Path | Mechanism | Notes |
|------|-----------|-------|
| `opencode_monitor` sub-modules | Rust function calls | Same crate, direct module calls |
| Tauri backend ↔ `opencode_monitor` | Rust function calls | `commands.rs` calls crate functions |
| Tauri backend ↔ Web frontend | Tauri IPC (invoke + listen) | Commands: `monitor_init`, `monitor_poll_state`, `monitor_get_conversations`, `monitor_subscribe_events`, `monitor_unsubscribe_events`, `monitor_log`, `monitor_get_logs`, `monitor_get_log_path`; Events: `monitor-event` (SSE passthrough) |
| Frontend ↔ runtime diagnostics | Tauri IPC | Frontend errors go through `monitor_log`; right-click menu opens a log viewer backed by `monitor_get_logs`/`monitor_get_log_path` |

---

## 6. Data Model Overview

Detailed data model is defined in `doc/design.md`. Summary:

- **`Conversation`**: id, title, status, last_message_at, message_count, token_count.
- **`MonitorState`**: connected, server_url, server_version, active_conversations, total_conversations, conversations, updated_at.
- **`PetState`** (frontend-maintained): mood, animation, conversation_sync — derived from `MonitorState`.

---

## 7. Security & Boundaries

- **Read-only monitoring**: `opencode_monitor` only reads conversation state. Never sends control commands to the OpenCode server.
- **No server management**: Never starts, stops, restarts, or proxies the OpenCode process.
- **No direct database access**: Never reads `~/.local/share/opencode/opencode.db`; all data comes via the OpenCode API.
- **Local-only**: Connections limited to `127.0.0.1`. No remote machines.
- **No secret logging**: Runtime logs never contain the authentication password.

---

## 8. Documentation Consistency

`ARCHITECTURE.md` describes system architecture. `doc/design.md` describes data models. `doc/plan.md` describes milestones. When an implementation change affects architecture (new component, changed communication protocol, changed OpenCode integration, changed data model boundary), `ARCHITECTURE.md` and the relevant `doc/` file must be updated together. This is enforced in `AGENT.md`.
