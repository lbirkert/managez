# mangez

Self-hostable control plane for monitoring and managing **standalone machines**, **Docker** hosts/containers, and **Proxmox VE** from one place.

The first milestone is deliberately small:

1. Basic monitoring — RAM, disk, CPU usage
2. Power / lifecycle control — start / stop / restart
3. Console & VNC access
4. Integrations — Proxmox VE, Docker, standalone machines

The current focus is **agent-first standalone host management**: an easy-to-install outbound agent that gives mangez a durable foothold on a machine, with Docker and Proxmox integrations built on top later.

## Status

Implemented in the current scaffold:

- **mangez-agent** — small Rust binary for Linux/macOS (x86_64/aarch64/armv7 targets) that enrolls with a one-time token, opens an outbound WebSocket to the server, and reports CPU, RAM, and disk usage heartbeats. Config is stored with `0600` permissions.
- **One-line installer** — served at `/api/agent/install.sh`; downloads the agent binary for the host OS/arch, enrolls it, and installs a systemd service with automatic restart.
- **Agent management API + UI** — create enrollment tokens, copy a ready-to-run install command, view machines with live/offline status and CPU/RAM/disk bars, a Cockpit-style fleet overview (online machines, average CPU, aggregate memory/disk), and remove machines. The UI auto-refreshes every 5 seconds.
- **Web terminal over the agent tunnel** — browser xterm.js terminal relayed through the server WebSocket to the agent, backed by a native PTY (`portable-pty`); supports input, resize, multiple concurrent sessions per agent, and role-gated access (`console.access`).
- **Rust workspace API** — Axum + PostgreSQL + SeaORM migrations, Argon2id passwords, cookie sessions, multi-tenant organizations, RBAC, audit events.
- **SvelteKit 3 + Svelte 5 frontend** and a Docker Compose stack for PostgreSQL, API, and web UI.
- **Provider abstraction** (`ProxmoxProvider`, `DockerProvider`, `StandaloneProvider`) is modelled; provider endpoints still return `501` until implemented.
- **SSH bootstrap** (install or restart a failed agent over SSH) is planned.

## Design inspiration

### Cockpit

[Cockpit](https://cockpit-project.org/) is the UX target for host management:

- Browser-based, immediately useful host dashboard with live CPU/RAM/disk visibility
- Frictionless onboarding: connect a machine and start managing it without a heavy control-panel setup
- Host-centric pages for terminals, services/containers, and system actions

### cfcenter

[cfcenter](https://github.com/PyKestrel/cfcenter) informed the Proxmox-oriented parts:

- Host/resource inventory built from Proxmox `/cluster/resources` (CPU, memory, disk)
- VM lifecycle actions (start / stop / reboot)
- Browser console access: xterm.js for serial/terminal, noVNC for VNC, WebSocket proxy between browser and hypervisor

### OpenRPort

[OpenRPort](https://github.com/openrport/openrport) is the reference model for **standalone machines behind NAT/firewalls**:

- A small native agent opens an **outbound** secure tunnel to the server; no inbound ports, firewall holes, or VPN required
- Tunnels can be **on-demand**: the agent stays connected in standby and the server requests a tunnel when a user opens a console or action
- One self-hosted server manages many clients with users, permissions, and auditing

For mangez, the agent is the transport for metrics, shell/serial console, VNC bridging, and eventually container management. SSH is reserved for bootstrapping — first install, or restarting the agent if it failed to start — rather than regular operations.

## Architecture

```
                     Browser (SvelteKit)
                             │ HTTP + WebSocket
                             ▼
                    mangez-server (Axum)
             ┌───────────────┼────────────────┐
             │               │                │
          Auth/RBAC      Provider          Audit
         (Argon2,       abstraction          log
          sessions)          │
                             ├── ProxmoxProvider ──▶ Proxmox VE API / VNC / termproxy (planned)
                             ├── DockerProvider  ──▶ Docker Engine API (planned, likely via agent)
                             └── StandaloneProvider
                                        │
                                        │ outbound WebSocket (implemented: enrollment, metrics, PTY terminal)
                                        ▼
                                  mangez-agent on host
                                  (implemented: metrics, shell terminal; future: VNC, control, Docker)
```

- **Server**: `crates/mangez-server` — Axum HTTP API, cookie auth, RBAC, agent hub, provider routes, audit events
- **Agent**: `crates/mangez-agent` — `mangez-agent` CLI (`enroll`, `run`, `status`), system metrics collector, PTY terminal manager, outbound WebSocket
- **Core**: `crates/mangez-core` — shared domain types, agent protocol messages, permissions/roles, `Provider` trait, SSO extension point
- **Providers**: `crates/mangez-providers` — `ProxmoxProvider`, `DockerProvider`, `StandaloneProvider`
- **Database**: `crates/mangez-db` + `crates/mangez-migration` — SeaORM entities and PostgreSQL migrations
- **Auth**: `crates/mangez-auth` — Argon2id, opaque/session token hashing, email normalization
- **Web**: `apps/web` — SvelteKit 3 / Svelte 5 UI
- **Installer**: `scripts/install-agent.sh` — served by the API and embedded in the server binary

## Quick start (Docker Compose)

```bash
cp .env.example .env
docker compose up --build
```

- Web UI: <http://localhost:3000>
- API: <http://localhost:8080>

1. Register in the UI; this creates a user, personal organization, and `owner` membership.
2. In **Add a machine**, optionally choose a name and token lifetime, then click **Generate install command**.
3. Copy the command and run it as root on the target machine. Example:

   ```bash
   curl -fsSL 'http://localhost:8080/api/agent/install.sh' | sudo sh -s -- \
     --server 'http://localhost:8080' --token '<one-time-token>' --name 'web-1'
   ```

4. The installer downloads `mangez-agent-<os>-<arch>`, enrolls the machine, writes `/etc/mangez/agent.json`, and starts a systemd service (`Restart=always`).
5. The machine appears in the dashboard with online status and CPU/RAM/disk metrics, refreshing every 5 seconds. Click **Terminal** on an online machine to open a shell from the browser.

For machines that cannot reach `http://localhost:8080`, set `PUBLIC_URL` (API) and `PUBLIC_API_URL` (web) to an address reachable from those machines. Use HTTPS in production; agent traffic carries the agent token.

## Local development

Prerequisites: Rust 1.100+, Node 22+, PostgreSQL.

```bash
cp .env.example .env
# create the database and set DATABASE_URL
cargo run -p mangez-server

cd apps/web
npm install
npm run dev          # proxies /api to http://localhost:8080
```

To test the agent locally without Docker:

```bash
cargo build -p mangez-agent
# serve it through the installer using a local binary:
curl -fsSL http://localhost:8080/api/agent/install.sh | sudo sh -s -- \
  --server http://localhost:8080 --token '<token>' --binary target/debug/mangez-agent
```

Or copy/rename `target/release/mangez-agent` to `agent-bin/mangez-agent-linux-x86_64` so `/api/agent/download/...` can serve it.

Checks:

```bash
cargo test --workspace
cargo check --workspace --all-targets
cd apps/web && npm run check && npm run build
```

## API overview

All responses are JSON. Errors use `{ "error": { "code": "...", "message": "..." } }`.

| Method | Path | Notes |
| --- | --- | --- |
| GET | `/api/health` | Liveness check |
| POST | `/api/auth/register` | Creates user + org + owner membership + session |
| POST | `/api/auth/login` | Email/password login, sets `mangez_session` cookie |
| POST | `/api/auth/logout` | Revokes current session |
| GET | `/api/auth/me` | Current user and memberships |
| GET | `/api/organizations` | Organizations for current user |
| GET | `/api/organizations/{id}/members` | Members and roles |
| GET/POST | `/api/organizations/{id}/providers` | List/create provider connections |
| GET/PATCH/DELETE | `/api/organizations/{id}/providers/{pid}` | Manage provider connection |
| GET | `/api/organizations/{id}/providers/{pid}/resources` | List resources (501 until provider implemented) |
| GET | `/api/organizations/{id}/agents` | List machines with status + latest metrics |
| POST | `/api/organizations/{id}/agents/enrollment-tokens` | Create one-time enrollment token + install command |
| DELETE | `/api/organizations/{id}/agents/{aid}` | Remove a machine and disconnect it |
| GET | `/api/organizations/{id}/agents/{aid}/terminal` | WebSocket: browser terminal session (requires `console.access`) |
| POST | `/api/agent/enroll` | Public: enroll using one-time token, returns agent token |
| GET | `/api/agent/connect/{aid}` | WebSocket: agent connects with `x-mangez-agent-token` (or Bearer) |
| GET | `/api/agent/install.sh` | Public: POSIX installer script |
| GET | `/api/agent/download/{target}` | Public: serve `mangez-agent-<os>-<arch>` binary |
| GET | `/api/organizations/{id}/audit` | Audit events |

Planned routes: VNC WebSocket sessions, host control actions, provider resource actions.

## Roles & permissions

| Role | Permissions |
| --- | --- |
| `owner` | All permissions, including organization management |
| `admin` | Members, providers, agents, resources, console, audit |
| `operator` | Agents read, resource read/control, console access |
| `viewer` | Agents read, resource and provider read access (no console access) |

Agent enrollment token creation and agent removal require `agents.manage` (`owner`/`admin`). All agent management routes are organization-scoped. Permissions are enforced server-side; the frontend is not trusted for authorization.

## Agent protocol

- Enrollment: `POST /api/agent/enroll` with `{ token, name?, hostname, os, arch, agent_version? }`; the one-time token is hashed at rest, marked used, and bound to a new agent row. The response contains `{ agent_id, agent_token, heartbeat_interval_seconds }`.
- Connection: outbound WebSocket to `/api/agent/connect/{agent_id}` using `x-mangez-agent-token`. Token is stored hashed (SHA-256) server-side; agent config is `0600`.
- Heartbeats: JSON messages tagged by `type` (`heartbeat`, `connected`, `heartbeat_ack`, `error`), protocol version `1`, default interval 15 seconds (minimum 5).
- Metrics currently reported: CPU percentage, memory used/total bytes, disk used/total bytes, uptime.
- Presence: the server tracks live connections in memory (`AgentHub`); duplicate connections replace the previous one and only the current connection can mark an agent offline on disconnect.
- Terminal protocol messages (JSON tagged by `type`): server→agent `terminal_open { session_id, cols, rows }`, `terminal_input { session_id, data }`, `terminal_resize { session_id, cols, rows }`, `terminal_close { session_id }`; agent→server `terminal_output { session_id, data }` (base64 bytes) and `terminal_closed { session_id, reason? }`.
- Browser terminal WebSocket: server→browser `{ type: "output", data }` (base64), `{ type: "closed", reason? }`, `{ type: "error", message }`; browser→server `{ type: "input", data }`, `{ type: "resize", cols, rows }`, `{ type: "close" }`. Sizes are clamped to cols 10–500 and rows 5–200; input frames are capped at 64 KiB. When an agent disconnects, its browser terminals are closed cleanly.

## Security notes

- Passwords hashed with Argon2id; minimum length 12
- Session and agent tokens are random opaque values stored only as SHA-256 hashes; session cookie is `HttpOnly`, `SameSite=Lax`, optional `Secure`
- Enrollment tokens are one-time, expiring, and hashed at rest
- Multi-tenant row-level checks via organization memberships; audit events for enroll/token creation/deletion
- Serve the API over HTTPS/TLS in production so agent tokens and sessions are protected in transit
- Provider credential encryption (`credentials_encrypted`) is modelled in the schema but encryption/decryption is **not implemented yet** — do not store real production credentials until master-key envelope encryption lands
- CSRF protection, rate limiting, email verification/password reset, and OIDC/SSO are planned

## Roadmap

1. **Foundation** — workspace, schema, auth/RBAC, agent enrollment + metrics + dashboard, compose stack
2. **Agent shell + live overview** — PTY web terminal over the agent tunnel and Cockpit-style overview/metrics (current)
3. **Agent power** — agent-managed virtual display VNC, start/stop/restart and service control, fuller Cockpit-style host pages
4. **Agent-managed Docker** — list/start/stop/restart containers and exec console via the agent
5. **SSH bootstrap** — first install and restarting a failed agent over SSH, then hand off to the outbound agent
6. **Proxmox VE** — API token support, resource inventory, lifecycle actions, shell/VNC console
7. **Hardening** — credential envelope encryption, CSRF, rate limits, password reset, OIDC/SSO, fuller tests

## License

MIT — see [LICENSE](./LICENSE).
