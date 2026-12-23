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
│   ├── src/main.rs             # Tauri boot, command registration
│   └── src/commands.rs         # Thin Tauri command wrappers over opencode_monitor
├── crates/
│   └── opencode_monitor/       # Core monitoring crate
│       ├── Cargo.toml
│       └── src/
│           ├── lib.rs          # Public API re-exports
│           ├── discovery.rs    # Server discovery via `opencode service status`
│           ├── auth.rs         # Auth credential handling from service.json
│           ├── client.rs       # HTTP / WebSocket client to OpenCode server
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
    Monitor <-->|HTTP / WebSocket<br/>local 127.0.0.1:<dynamic port>| OCSS[OpenCode Background Server<br/>opencode service]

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

**Responsibility:** Discovers, authenticates to, and polls (or subscribes via WebSocket/ACP) an already-running OpenCode background server. Exposes conversation list and monitor state to the Tauri backend via Rust function calls. This crate is a **client terminal**, not a server or manager — it never starts, stops, restarts, or proxies the OpenCode process.

**Sub-modules:**
- `discovery.rs` — Executes `opencode service status`, parses the server URL from stdout (e.g. `http://127.0.0.1:49374`). Port is dynamic; never hardcode.
- `auth.rs` — Reads the `"password"` field from `~/.config/opencode/service.json` and constructs the authentication header for requests to the OpenCode server.
- `client.rs` — `reqwest`-based HTTP client (and optional WebSocket/ACP client) that fetches conversation list and status from the OpenCode server.
- `model.rs` — Defines `Conversation`, `ConversationStatus`, `MonitorState` data structures. Detailed schema is in `doc/design.md`.
- `tauri_bindings.rs` (optional) — Functions exposed to the Tauri backend for command invocation.

**Inputs:** OpenCode server URL (discovered), auth password (from service.json).
**Outputs:** `MonitorState` struct, `Vec<Conversation>`, connection status.

### 3.2. Tauri backend

**Location:** `src-tauri/src/`

**Responsibility:** Hosts the desktop window, registers Tauri commands, and calls into `opencode_monitor`. Acts as the bridge between the Rust monitoring core and the Web frontend.

**Files:**
- `main.rs` — Tauri application boot, plugin registration, command registration.
- `commands.rs` — Thin wrapper functions that call `opencode_monitor` and return data to the frontend. Command names use `monitor_` prefix (e.g. `monitor_get_state`, `monitor_get_conversations`).

**Inputs:** Tauri commands from frontend.
**Outputs:** `MonitorState`, conversation list, connection status events.

### 3.3. Web frontend

**Location:** `src/` (Tauri frontend directory)

**Responsibility:** Renders the electronic pet UI and the OpenCode monitoring dashboard. Communicates with the backend exclusively through Tauri commands and events. Never accesses the OpenCode server directly.

**Files:**
- `index.html` — Entry HTML.
- `style.css` — Self-contained styles, no external CDN (offline-first).
- `main.js` — Frontend logic, Tauri invoke/listen calls, pet animation rendering.

**Inputs:** Tauri command responses, Tauri events from backend.
**Outputs:** Tauri commands (read-only requests), UI rendering.

### 3.4. OpenCode background server

**Location:** External system, already running on the local machine.

**Responsibility:** Provides conversation list and status via its v2 API or ACP protocol. Discovered via `opencode service status`. Authenticated via `~/.config/opencode/service.json`.

**Inputs:** Authenticated HTTP/WebSocket requests from `opencode_monitor`.
**Outputs:** Conversation data, status updates.

---

## 4. Integration with OpenCode Server

### 4.1 Service Discovery

Execute `opencode service status` as a subprocess. Parse the server URL from stdout (e.g. `http://127.0.0.1:49374`). The port is dynamically assigned by OpenCode and must not be hardcoded in any source file.

### 4.2 Authentication

Read the `"password"` field from `~/.config/opencode/service.json`. Construct the authentication header required by the OpenCode server. The exact header format (Bearer / Basic / custom) is TBD during implementation and will be confirmed via `opencode api` or packet capture.

### 4.3 Data Fetching

Only read conversation list and status via the OpenCode v2 API or ACP protocol. Two transport options:
1. **HTTP polling** (recommended first — simple and reliable).
2. **WebSocket / ACP** real-time event subscription (optional, lower latency).

### 4.4 Degradation

On network error, authentication failure, or server not running: degrade gracefully. Set `connected: false`, return empty conversation list, and let the frontend show "disconnected". Never crash or block the Tauri main thread.

---

## 5. Internal Communication

| Path | Mechanism | Notes |
|------|-----------|-------|
| `opencode_monitor` sub-modules | Rust function calls | Same crate, direct module calls |
| Tauri backend ↔ `opencode_monitor` | Rust function calls | `commands.rs` calls crate functions |
| Tauri backend ↔ Web frontend | Tauri IPC (invoke + listen) | Commands: `monitor_get_state`, `monitor_get_conversations`; Events: `monitor_state_changed`, `monitor_connection_changed` |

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

---

## 8. Documentation Consistency

`ARCHITECTURE.md` describes system architecture. `doc/design.md` describes data models. `doc/plan.md` describes milestones. When an implementation change affects architecture (new component, changed communication protocol, changed OpenCode integration, changed data model boundary), `ARCHITECTURE.md` and the relevant `doc/` file must be updated together. This is enforced in `AGENT.md`.
