# Architecture

managez has four components:

| Component | Location | Responsibility |
| --- | --- | --- |
| `managez-server` | `crates/managez-server` | HTTP API, WebSocket hub, auth/RBAC, persistence, static web serving |
| `managez-agent` | `crates/managez-agent` | Outbound host agent: metrics, PTY/terminal, VNC tunnel, Docker/Proxmox discovery and actions |
| `managez-web` | `apps/web` | Static SvelteKit frontend (TypeScript, Svelte 5) |
| PostgreSQL | external / Compose service | Users, projects, machines, metrics history, avatars, audit log |

Supporting crates:

- `managez-core` — shared protocol types, snowflake IDs, permissions, provider
  trait and error types.
- `managez-db` — SeaORM entities and connection setup.
- `managez-email` — MJML email templates and HTML/plain-text renderers.
- `managez-migration` — versioned database migrations.
- `managez-providers` — provider abstraction and legacy direct provider stubs.

Server-side authentication helpers (Argon2id password hashing, token hashing,
email normalization) live in `crates/managez-server/src/security/`, not in a
separate crate. See [Development](development.md) for the module layout.

## Data flow

```text
Browser (SvelteKit static app)
   │  HTTPS REST + WebSocket (cookie session)
   ▼
managez-server ────── PostgreSQL
   ▲  outbound WebSocket
   │  (machine API key, JSON protocol)
managez-agent (on each host)
   ├─ system metrics (sysinfo)
   ├─ PTY shell / xterm.js
   ├─ RFB/VNC tunnel (local VNC server)
   ├─ Docker Engine API (unix socket / DOCKER_HOST)
   ├─ Proxmox VE (pvesh + /etc/pve)
   └─ host/container/LXC file operations
```

All management traffic is initiated by the agent over an outbound WebSocket to
`/api/agent/connect/{agent_id}`. The server never needs SSH access to managed
hosts. SSH is only useful for initially installing the agent or restarting it
if it failed to start.

## Server

The server is an Axum application. It exposes REST endpoints under `/api`,
WebSocket endpoints for agents and browser consoles, and optionally serves the
built frontend from `WEB_DIR` with SPA fallback to `200.html` / `index.html`.

Key responsibilities:

- Session cookie authentication (`managez_session`, HttpOnly, SameSite=Lax) and
  Argon2id password verification.
- TOTP two-factor authentication and WebAuthn passkeys.
- Project-scoped RBAC with four roles (`owner`, `admin`, `operator`, `viewer`),
  per-user allow/deny permission rule overrides, and optional per-project guest
  access.
- Per-machine API keys (stored hashed) and machine install/uninstall command
  generation.
- Agent hub: tracks live agent connections, routes messages, persists
  heartbeats and metric samples, and relays terminal/VNC traffic.
- Flat machine model: host agents and virtualization resources both have
  snowflake machine IDs and machine pages.
- Avatar storage and generated identicon fallback; audit logging.

## Agent

`managez-agent` is a small Rust binary for Linux, macOS, Windows and BSD. It is
installed by a launcher script that downloads or builds the version matching
the server at every start, then runs it. The agent:

1. Enrolls or re-enrolls using the machine API key from `/api/agent/enroll`.
2. Connects outbound to `/api/agent/connect/{agent_id}`.
3. Sends periodic heartbeats with CPU/RAM/disk metrics, host hardware details
   and (when available) Docker/Proxmox virtualization snapshots.
4. Handles server messages for PTY terminal sessions, VNC tunnels, host power
   actions, virtualization actions and self-updates.

See [Agent](agent.md) for details.

## Flat machine model

Anything that can be operated as an isolated workload is a **machine**:

- a host running `managez-agent`;
- a Docker container reported by an agent;
- a Proxmox QEMU VM or LXC container reported by an agent.

Hosts have snowflake IDs in `agents`; resources have their own snowflake IDs in
`agent_resources`, linked to their parent agent for the connection and
provider identifier. The frontend routes every machine through
`/projects/<project>/machines/<machine-snowflake>`. The Machines tab and
sidebar show one flat list. Renaming a resource changes its dashboard display
name only; the provider's reported name is preserved.

## Identifiers

managez uses 64-bit snowflake IDs instead of UUIDs. IDs are stored as `BIGINT`
in PostgreSQL and serialized as decimal strings in JSON. The default epoch is
2024-01-01 with 10 worker bits and 12 sequence bits; set `MANAGEZ_WORKER_ID`
(0–1023) when running multiple server generators.

## Browser app

The frontend is a static SvelteKit site using Svelte 5 runes, built with
`@sveltejs/adapter-static`. It talks to the API with cookie credentials and
embeds:

- xterm.js using the Ghostty macOS default pairing (JetBrains Mono + Symbols
  Nerd Font) for terminals only; headings and UI use JetBrains Mono / system
  typography without Nerd Font glyphs.
- The official noVNC web UI from vendored assets for VNC sessions.
