# mangez

Minimal, self-hostable control plane for monitoring and managing **Proxmox VE**, **Docker** hosts/containers, and **standalone machines** from one place.

The first milestone is deliberately small:

1. Basic monitoring — RAM, disk, CPU usage
2. Power control — start / stop / restart
3. Console & VNC access
4. Integrations — Proxmox VE, Docker, standalone machines

## Status

This repository currently contains the **foundation scaffold**:

- Rust workspace API with PostgreSQL + SeaORM migrations
- Argon2id password hashing, cookie sessions, RBAC, multi-tenant organizations, audit log table
- Provider abstraction with Proxmox, Docker, and Standalone implementations stubbed (API returns `501` until providers are implemented)
- SvelteKit 3 + Svelte 5 frontend with login/register flow
- Docker Compose stack for PostgreSQL, API, and web UI

## Design inspiration

### cfcenter

[cfcenter](https://github.com/PyKestrel/cfcenter) informed the initial Proxmox-centric feature set:

- Host/resource inventory built from Proxmox `/cluster/resources` (CPU, memory, disk)
- VM lifecycle actions (start / stop / reboot)
- Browser console access: xterm.js for serial/terminal, noVNC for VNC, WebSocket proxy between browser and hypervisor

### OpenRPort

[OpenRPort](https://github.com/openrport/openrport) is the reference model for **standalone machines behind NAT/firewalls**:

- A small native agent on each machine opens an **outbound** secure tunnel to the server; no inbound ports or VPN required
- Tunnels can be **on-demand**: agent stays in standby, server requests a tunnel when a user opens a console or action
- Single self-hosted server manages many clients with users, permissions, and auditing

For mangez, this means the Standalone provider should eventually be backed by a `mangez-agent` binary rather than requiring inbound SSH. The agent is the transport for metrics, process/service control, shell/serial console, and VNC bridging; direct SSH can remain an optional provider mode.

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
                             ├── ProxmoxProvider ──▶ Proxmox VE API / VNC / termproxy
                             ├── DockerProvider  ──▶ Docker Engine API (socket/TCP/TLS)
                             └── StandaloneProvider
                                        │ outbound tunnel (planned)
                                        ▼
                                  mangez-agent on host
```

- **Server**: `crates/server` — Axum HTTP API, cookie auth, RBAC, provider routes, audit events
- **Core**: `crates/core` — shared domain types, permissions/roles, `Provider` trait, SSO extension point
- **Providers**: `crates/providers` — `ProxmoxProvider`, `DockerProvider`, `StandaloneProvider`
- **Database**: `crates/db` + `crates/migration` — SeaORM entities and PostgreSQL migrations
- **Auth**: `crates/auth` — Argon2id, session token hashing, email normalization
- **Web**: `apps/web` — SvelteKit 3 / Svelte 5 UI
- **Roadmap**: `crates/agent` — single static-ish binary per OS/arch, outbound WebSocket/TLS tunnel (OpenRPort-inspired)

## Quick start (Docker Compose)

```bash
cp .env.example .env
docker compose up --build
```

- Web UI: <http://localhost:3000>
- API: <http://localhost:8080>

Create an account from the UI; registration creates a user, a personal organization, and an `owner` membership.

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
| GET | `/api/organizations/{id}/audit` | Audit events |

Planned routes: resource metrics, start/stop/restart actions, console/VNC WebSocket sessions, and agent enrollment.

## Roles & permissions

| Role | Permissions |
| --- | --- |
| `owner` | All permissions, including organization management |
| `admin` | Members, providers, resources, console, audit |
| `operator` | Resource read/control and console access |
| `viewer` | Resource and provider read access |

Permissions are enforced server-side on every route; the frontend is not trusted for authorization.

## Security notes

- Passwords hashed with Argon2id; minimum length 12
- Session tokens are random 32-byte values stored only as SHA-256 hashes; cookie is `HttpOnly`, `SameSite=Lax`, optional `Secure`
- Multi-tenant row-level checks via organization memberships
- Provider credential encryption (`credentials_encrypted`) is modelled in the schema but encryption/decryption is **not implemented yet** — do not store real production credentials until the master-key envelope encryption lands
- CSRF protection, rate limiting, email verification/password reset, and OIDC/SSO are planned

## Roadmap

1. **Foundation** (current) — workspace, schema, auth/RBAC, provider interfaces, UI shell, compose stack
2. **Providers** — Proxmox API token support + resource listing + lifecycle, Docker Engine API, standalone agent enrollment and tunnel
3. **Monitoring** — CPU/RAM/disk polling, per-resource metrics endpoints, live updates
4. **Control** — start/stop/restart on all providers with audit events
5. **Console & VNC** — WebSocket proxy, xterm.js shell/serial, noVNC, short-lived session tokens
6. **Hardening** — credential envelope encryption, CSRF, rate limits, password reset, OIDC/SSO, fuller tests

## Open questions

- Standalone connectivity: OpenRPort-style outbound agent only, SSH-only, or both?
- Proxmox authentication: API tokens preferred, or username/password?
- Docker connection: local socket via agent, remote TCP/TLS, or both?
- Console scope at MVP: Proxmox shell/VNC only, or Docker exec and standalone shell too?
- Auth priority: local accounts only for MVP, or OIDC/SSO now?

## License

MIT — see [LICENSE](./LICENSE).
