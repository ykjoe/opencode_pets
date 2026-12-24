# Design Details

## Connection Channel

- Discovery (dynamic port, never hardcoded):
  1. Read `$XDG_STATE_HOME/opencode/service.json` (default `~/.local/state/opencode/service.json`) field `url`.
  2. Fallback: parse stdout of `opencode service status`.
  - Both failing returns a combined `Discovery` error listing both causes.
- Auth: HTTP Basic Auth, username `opencode`, password from `~/.config/opencode/service.json`.
- Polling endpoints: `GET /api/info`, `GET /api/session`, `GET /api/session/active`.
- Realtime endpoint: `GET /api/event` (SSE). Lines prefixed with `data: ` carry a `ServerEvent` JSON object `{id, type, data}`; `: heartbeat` comments are ignored.

## Status Mapping

- Session present in `/api/session/active` with type `running` -> `ConversationStatus::Running`.
- Otherwise `outcome` of `succeeded`/empty -> `Idle`; `error`/`failed` -> `Error`; anything else -> `Idle`.
- `token_count = input + output`; `last_message_at` from `time.updated` milliseconds.

## Backend Commands

- `monitor_init` / `monitor_poll_state`: discover, authenticate, poll full state. Every step is logged.
- `monitor_get_conversations`: poll and return conversations.
- `monitor_subscribe_events`: background thread consuming SSE and emitting Tauri event `monitor-event`; reconnects every 5 seconds.
- `monitor_unsubscribe_events`: reserved; thread stops on process exit.
- `monitor_log` / `monitor_get_logs` / `monitor_get_log_path`: frontend-to-backend logging and log viewer support.

## Logging

- File: `~/.local/state/opencode-pets/pets.log` (respects `XDG_STATE_HOME`).
- In-memory ring buffer: last 2000 lines.
- Repeated identical poll errors are deduplicated to avoid flooding.
- Passwords are never logged.

## Frontend Runtime

- Tauri global API enabled via `app.withGlobalTauri: true`; scripts use `window.__TAURI__.core.invoke` and `window.__TAURI__.event.listen`.
- Capability `core:default` permits core event listening.
- 5-second polling fallback plus immediate refresh on `visibilitychange`.
- Right-click context menu: open log viewer, refresh state.
- Blossoms are generated in `main.js` so no inline script is needed under CSP.
