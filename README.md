<img src="apps/web/static/logo.svg" width="64" height="64" alt="managez logo" align="right" />

# managez

Self-hostable control plane for monitoring and managing **standalone machines**, **Docker** hosts/containers, and **Proxmox VE** from one place.

The first milestone is deliberately small:

1. Basic monitoring — RAM, disk, CPU usage
2. Power / lifecycle control — start / stop / restart
3. Console & VNC access
4. Integrations — Proxmox VE, Docker, standalone machines

The current focus is **agent-first host management**: an easy-to-install outbound agent that gives managez a durable foothold on a machine. The same agent automatically detects every available virtualization provider on its host — Docker, Proxmox VE, or both in parallel — and reports the VMs/containers beneath each, so virtualization hosts appear in the same machine list and sidebar as standalone boxes.

## Documentation

- Published documentation (mdBook): <https://lbirkert.com/managez/>
- Interactive API reference (Scalar): <https://lbirkert.com/managez/api/>
- OpenAPI specification: [`docs/openapi.yaml`](./docs/openapi.yaml) ([published copy](https://lbirkert.com/managez/api/openapi.yaml))
- Documentation source: [`docs/`](./docs) — the book and API reference are deployed to GitHub Pages by `.github/workflows/docs.yml`

## Status

Implemented in the current scaffold:

- **managez-agent** — small Rust binary for Linux, macOS, Windows and BSD (x86_64/aarch64, plus Linux armv7) that enrolls with the machine's API key, opens an outbound WebSocket to the server, and reports CPU, RAM, and disk usage heartbeats. Config is stored with `0600` permissions on Unix.
- **One-line installer** — served at `/api/agent/install.sh` (Unix) and `/api/agent/install.ps1` (Windows); the API embeds its own public base URL into the served script, so commands need no `--server`/`-Server` or target flag. The installer detects the OS family and machine architecture itself, then obtains the agent from an explicit `--binary`/`--binary-url`, a prebuilt GitHub release, or by building from the agent source archive served at `/api/agent/source.zip` (binaries are never served by or uploaded to the server). The server ships no prebuilt binaries; CI release bundles provide them. Supports four run modes: `system` (root systemd service, launchd daemon, or Windows SYSTEM startup task), `user` (non-root user service, macOS LaunchAgent, or Windows logon task), `transient` (test run with no install or config; the agent is discarded on stop and removed from the dashboard), and `transient-root` (like `transient` but run via sudo/Administrator, enabling automatic host setup such as macOS Screen Sharing or Linux VNC packages). The UI lets you pick **Unix** or **Windows** and the run mode for every install command.
- **Agent management API + UI** — add machines first, then open a machine and click **Install Agent** for the API-key install/uninstall popup with target and run-mode pickers; each machine keeps its own API key so reinstalling the agent preserves machine metadata and history, and the key can be regenerated from the popup. Machines appear in a compact clickable flat list with live/offline status and CPU/RAM/disk usage, a Cockpit-style fleet overview (online machines, average CPU, aggregate memory/disk) below the page heading, and a machine detail page with inline rename, colored line-chart CPU/RAM/disk histograms (absolute + percentage values), an embedded VNC/console panel, shutdown/reboot actions, and machine removal. The machine detail page also reports exact OS version, kernel, machine model, CPU model/cores, RAM type/speed, storage devices, and provider-specific Docker/Proxmox VE details alongside the flat child container/VM list. Names are assigned when adding a machine and edited from the machine page. The UI auto-refreshes every 5 seconds.
- **Automatic agent updates** — the installed `managez-agent` is a small launcher script that asks the server which agent version matches on every start, downloads and builds that version into a temporary directory (no build cache is kept), and runs it. When a connected agent reports a version mismatch with the server, it updates itself automatically: launcher-managed services exit and let the launcher refetch, while agents started directly or in `transient`/`transient-root` mode download the matching release or build from `/api/agent/source.zip` and re-exec the new binary in place (persistent installs replace their installed executable; transient runs keep their enrollment config only in memory). Outdated agents show an **update available** badge and can also be updated remotely from the machine page; builds include the commit hash in their version.
- **Virtualization host auto-detection** — each agent probes its host for all available providers at once: a Proxmox VE node (`/etc/pve` + `pvesh`) reports VMs and LXC containers from `/cluster/resources` plus version/cluster/node details, and Docker reports containers with CPU/memory/disk stats and provider info. A host running both Docker and Proxmox VE reports both providers side by side, with each resource associated with its own provider. Docker endpoints are discovered from `DOCKER_HOST`, per-user Docker Desktop/Colima/OrbStack/Rancher Desktop sockets (including user homes when the agent runs as root), and `/var/run/docker.sock`. Every isolated workload is a first-class machine: the host and each detected Docker container, Proxmox VM, and Proxmox LXC container appear flat in the sidebar and machine list with their own snowflake machine ID, avatar, status, and resource charts. When a host agent goes offline, its virtual children are marked offline in the API and shown as unavailable in the sidebar until the host reconnects. Each machine has its own page at `/projects/<project>/machines/<machine-id>` with inline display-name rename (containers are renamed without changing the underlying container), Start/Stop/Restart for virtual children, and an embedded console for Docker containers and Proxmox LXC containers plus VNC for Proxmox QEMU VMs and LXC containers (via a temporary `vncproxy` with transparent browser authentication). Disk metrics ignore virtual/container filesystems and deduplicate shared devices so container hosts report real storage. Machine details are a compact copyable two-column `Property: Value` list that also includes each detected provider's compact details, and host pages include a network card listing network devices and listening services (host services plus Docker container port mappings). On Docker hosts the machine toolbar's **Create container** action opens a remote application catalog or custom image dialog, and the machine page configures bind mounts, ports, environment variables and command arguments and can edit that configuration later (recreating the container while preserving its machine ID and display name); new containers are created stopped and started with the machine Start button, and containers can be removed from their machine page. Machine pages also include a **Files** panel next to VNC and Console for browsing and editing the host filesystem, a running Docker container's filesystem, or a running Proxmox LXC container's filesystem with a real browser-side VS Code workbench powered by CodinGame's `monaco-vscode-api` and a custom `managez://` filesystem provider; all editing runs in the browser while the server and agent only relay file operations, with no server-side editor runtime. Unsupported hosts stay plain standalone machines.
- **Web terminal over the agent tunnel** — browser xterm.js terminal relayed through the server WebSocket to the agent, backed by a native PTY (`portable-pty`); uses Ghostty's default macOS terminal font pairing (bundled JetBrains Mono + Symbols Nerd Font symbols-only) for the terminal so Nerd Font glyphs render in shells while UI headings stay on a non-Nerd font, supports input, resize, multiple concurrent sessions per agent, and role-gated access (`console.access`).
- **VNC console over the agent tunnel** — the official noVNC v1.7.0 interface embedded directly in the machine page (not a popup), with its standard sidebar (including a **Show local cursor** setting), fullscreen mode and shared clipboard, relayed as raw RFB bytes through the server WebSocket to a VNC server reachable from the agent (default `127.0.0.1:5900`, configurable with `--vnc-target`). The embedded console/VNC panel sits at the bottom of the machine page and preserves the remote aspect ratio; a floating **X** button in its top-right corner disconnects and returns to the VNC/Console chooser. When nothing is listening locally and `vnc_auto` is enabled (default), the agent starts or provisions one on demand: on Linux it launches an existing display's `x11vnc` (installing `x11vnc`/`Xvfb` when running as root, and starting an `Xvfb` virtual display if needed); on macOS (root) it enables Screen Sharing and lets launchd socket-activate it on port 5900 in viewer context (it never `kickstart`s the daemon, which would make ScreenCaptureKit return black frames, and sets `VNCAlwaysStartOnConsole` so noVNC sees the logged-in console); on Windows it tries to start an installed TightVNC/UltraVNC service. Optional `vnc_password` sets a password for managed servers. Proxmox QEMU VMs also get VNC through the agent: it creates a temporary Proxmox `vncproxy`, authenticates with the one-time VNC password, and presents a no-auth RFB endpoint to the browser. Supports VNC password prompts and role-gated access (`console.access`).
- **Projects, permissions, and guest access** — a dedicated **Projects** page lists your projects and projects shared with you (shared projects can be dismissed once or always and restored later). The sidebar has **Back to Projects**, a clickable project name leading to **Project settings**, **Permissions**, and **Machines**. Permissions are managed as a firewall-like list of entity (user, guest, or role), effect (allow/deny), and permission rules, with configurable role defaults (`admin`, `operator`, `viewer`) and per-user rules. Optional guest accounts (enabled in `/config`) can sign in read-only with their permission rules configured on the Permissions tab; guest access itself is server configuration.
- **User management & account security** — users can update their profile, change their password (which signs out other sessions), view active sessions with IP/user-agent/last-used details, revoke individual sessions, or sign out all other sessions. Sign-in supports TOTP two-factor authentication (QR setup, replay protection, one-time recovery codes, disable with password + code) and passkeys/WebAuthn (register, list, remove, passwordless sign-in). The sidebar footer shows the signed-in user with a custom avatar; clicking it opens **User settings**. Invitation links support both new-account registration and existing-account sign-in.
- **Configurable mail and server configuration** — a server-side settings page at `/config` (not tied to any central admin account) is unlocked with a one-time code printed on the server by `/opt/managez/managez-server config-otp`. Codes expire after 5 minutes of inactivity and every authenticated config request resets the timer. The dashboard configures registration, mandatory email verification, public app URL, and the SMTP server (host, port, STARTTLS/TLS/plain, credentials, sender), sends test mail, verifies the settings, and updates the server to the latest stable/nightly release or a specific release tag. When mail is enabled, users get account verification links and password-reset emails (with `/verify-email/<token>`, `/forgot-password`, and `/reset-password/<token>` pages).
- **Custom avatars** — users, projects and machines share one avatar component and can upload a PNG/JPEG/WebP/GIF (up to 1.5 MB), regenerate a deterministic identicon, or reset to the default. Machine avatars appear in the machine list, machine detail page and collapsed sidebar rail; project icons appear in the sidebar project switcher.
- **Dashboard UX** — SvelteKit multi-page routes (sign in/up, invitations, projects, machines, machine detail, settings) with a Proxmox VE/PDM-inspired fixed sidebar shell (drag-resizable/collapsible), project selector, flat machine and workload links, monochrome high-contrast theme, and an animated circuit-pattern sign-in screen.
- **Rust workspace API** — Axum + PostgreSQL + SeaORM migrations, Argon2id passwords, cookie sessions, project-scoped RBAC, audit events. Identifiers are 64-bit time-ordered snowflakes (`managez-core::id`), stored as `BIGINT` and serialized as strings in JSON APIs; set `MANAGEZ_WORKER_ID` (0–1023) when running multiple server instances.
- **SvelteKit 3 + Svelte 5 static frontend** (`@sveltejs/adapter-static`, prerendered shell + `200.html` SPA fallback) served by nginx or directly by `managez-server` via `WEB_DIR`, and a Docker Compose stack for PostgreSQL, API, and web UI.
- **Provider abstraction** (`ProxmoxProvider`, `DockerProvider`, `StandaloneProvider`) is modelled; direct server-side provider endpoints still return `501`, while the agent-first virtualization path (Proxmox VE / Docker host auto-detection) is implemented.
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

For managez, the agent is the transport for metrics, shell/serial console, VNC bridging, and eventually container management. SSH is reserved for bootstrapping — first install, or restarting the agent if it failed to start — rather than regular operations.

## Architecture

```
                     Browser (SvelteKit)
                             │ HTTP + WebSocket
                             ▼
                    managez-server (Axum)
             ┌───────────────┼────────────────┐
             │               │                │
          Auth/RBAC      Provider          Audit
         (Argon2,       abstraction          log
          sessions)          │
                             ├── ProxmoxProvider ──▶ Proxmox VE API / VNC / termproxy (direct mode planned)
                             ├── DockerProvider  ──▶ Docker Engine API (direct mode planned)
                             └── StandaloneProvider
                                        │
                                        │ outbound WebSocket (enrollment, metrics, PTY terminal, VNC, virtualization)
                                        ▼
                                  managez-agent on host
                                  (metrics, shell terminal, VNC, host power control;
                                   auto-detects Proxmox VE or Docker resources + actions)
```

- **Server**: `crates/managez-server` — Axum HTTP API, cookie auth, RBAC, agent hub, provider routes, audit events
- **Agent**: `crates/managez-agent` — `managez-agent` CLI (`enroll`, `run`, `transient`, `status`), system metrics collector, PTY terminal manager, VNC manager, Proxmox VE/Docker virtualization manager, outbound WebSocket
- **Core**: `crates/managez-core` — shared domain types, agent protocol messages, permissions/roles, `Provider` trait, SSO extension point
- **Providers**: `crates/managez-providers` — `ProxmoxProvider`, `DockerProvider`, `StandaloneProvider`
- **Database**: `crates/managez-db` + `crates/managez-migration` — SeaORM entities and PostgreSQL migrations
- **Auth**: `crates/managez-auth` — Argon2id, opaque/session token hashing, email normalization
- **Web**: `apps/web` — SvelteKit 3 / Svelte 5 static UI (adapter-static; output in `apps/web/build` with gzip/brotli assets) with a shared monochrome design system in `apps/web/src/theme.css`
- **Installers**: `scripts/install-agent.sh` (POSIX) and `scripts/install-agent.ps1` (Windows), plus matching uninstall scripts — served by the API and embedded in the server binary; `scripts/install-server.sh` (Linux x86_64) and `scripts/install-server.ps1` (Windows x86_64) install or update the server and bundled web UI

## Quick start (Docker Compose)

```bash
cp .env.example .env
docker compose up --build
```

- Web UI: <http://localhost:3000>
- API: <http://localhost:8080>

1. Register in the UI; this creates a user account. Click **New project** on the **Projects** page to create your first project.
2. In **Machines**, click **Add machine**. This creates a new machine entry and opens its page.
3. On the machine page, click **Install Agent** (left of **All machines**). The popup shows the machine's API key and the ready-to-run install and uninstall commands. Pick **Unix** or **Windows** and the **run mode**, copy the command, and run it on that machine. The OS family is selected explicitly in the UI (never inferred from the browser); the installer detects Linux/macOS/BSD and the machine architecture itself:
   - `system` — root/admin install; systemd system service on Linux, LaunchDaemon on macOS, or SYSTEM startup task on Windows.
   - `user` — non-root install; systemd `--user` service, macOS LaunchAgent, or Windows logon task. On Linux you may need `loginctl enable-linger $USER` to survive logout.
   - `transient` — test mode; no install, package, or config is written. The downloaded/built binary lives only for the run and is discarded on exit, and the machine disappears from the dashboard when the agent stops.
   - `transient-root` — same as `transient`, but runs as root (`sudo sh` / Administrator) so the agent can auto-provision host dependencies such as macOS Screen Sharing or Linux VNC packages.

   Example:

   ```bash
   curl -fsSL 'http://localhost:8080/api/agent/install.sh' | sudo sh -s -- \
     --api-key '<machine-api-key>' --mode system
   ```

   The API rewrites the `{{SERVER_URL}}` placeholder in the served script to the reachable public URL, so the command carries no server or target flags. On Windows run the generated PowerShell command (it loads `/api/agent/install.ps1` and passes `-ApiKey ... -Mode ...`). Reinstalling with the same machine API key keeps the existing machine row, display name, avatar, metrics history, and settings.

4. The installer tries the GitHub release, then falls back to downloading the agent source archive (`/api/agent/source.zip`) and building `managez-agent` locally with Rust if no release binary is available. It enrolls the machine, writes the config (`/etc/managez/agent.json` for `system`, `$HOME/.config/managez/agent.json` for `user`, ProgramData/AppData on Windows; transient modes write no config), and starts the service when applicable. The installed `managez-agent` command is a launcher that checks the server's agent version on every start and downloads or builds the matching version in a fresh temporary directory (no local binary cache).
5. The machine appears in the dashboard with online status and CPU/RAM/disk metrics, refreshing every 5 seconds. Click a machine in the list or sidebar to open its page for inline rename, resource histograms, the embedded **VNC**/**Console** panel, and shutdown/reboot controls. VNC connects to a VNC server reachable from the agent (default `127.0.0.1:5900`; pass `--vnc-target host:port` during install or set `vnc_target` in `agent.json`). The agent automatically starts or provisions a local VNC server on demand; set `"vnc_auto": false` in `agent.json` to disable this, or `"vnc_password": "…"` to protect managed servers. Each install box also includes a ready-to-copy uninstall command (`uninstall-agent.sh` / `uninstall-agent.ps1`).
6. Use **Project settings** (click the project name in the sidebar) to rename/delete a project and change its icon, **Permissions** to add user/guest/role permission rules and configure role defaults, and click your avatar/name in the sidebar footer for **User settings** (profile/avatar, password, 2FA, passkeys, active sessions).

For machines that cannot reach `http://localhost:8080`, set `PUBLIC_URL` (API) and `PUBLIC_API_URL` (web) to an address reachable from those machines. `PUBLIC_URL` is read by the API at runtime; `PUBLIC_API_URL` is baked into the static frontend at build time (Docker Compose passes it as the `PUBLIC_API_URL` build arg, defaulting to `http://localhost:8080`). Rebuild the web image if the browser-facing API URL changes. Use HTTPS in production; agent traffic carries the agent token.

## Production deployment (CI release bundle)

GitHub Actions builds the server and agent for **Linux x86_64** and **Windows x86_64**:

- `.github/workflows/ci.yml` runs `cargo fmt`, the workspace tests, frontend type checks, and a static frontend build on pushes and pull requests.
- `.github/workflows/main-nightly.yml` builds the same Linux/Windows bundles for every push to `main` and replaces the single `main-nightly` prerelease (old main build assets are deleted, so only the latest commit is kept).
- `.github/workflows/release.yml` runs on `v*` tags (or manually via **Run workflow** with a tag such as `v0.1.0`) and publishes these release assets:
  - `managez-server-linux-x86_64.tar.gz` — `managez-server`, the static `web/` UI, license, and README
  - `managez-server-windows-x86_64.zip` — `managez-server.exe`, the static `web/` UI, license, and README
  - `managez-agent-linux-x86_64` — standalone Linux agent binary for the auto-updating agent launcher
  - `managez-agent-windows-x86_64.exe` — standalone Windows agent binary
  - `install-server.sh` — Linux server installer/updater
  - `install-server.ps1` — Windows server installer/updater

Create a release with:

```bash
git tag v0.1.0
git push origin v0.1.0
```

### Linux server install

The installer needs only a base Linux x86_64 system; it does not require Rust, Node, nginx, or a manually installed PostgreSQL server:

```bash
curl -fsSL https://github.com/lbirkert/managez/releases/latest/download/install-server.sh -o /tmp/managez-install-server.sh && sudo sh /tmp/managez-install-server.sh
```

Or pin a version and public URL:

```bash
curl -fsSL https://github.com/lbirkert/managez/releases/download/v0.1.0/install-server.sh -o /tmp/managez-install-server.sh && sudo sh /tmp/managez-install-server.sh \
  --public-url https://managez.example.com
```

What `install-server.sh` does:

- Downloads `managez-server-linux-x86_64.tar.gz` from the matching GitHub release (or use `--archive /path/to/bundle.tar.gz`).
- Installs the binary to `/opt/managez/managez-server` and the static frontend to `/opt/managez/web`, and configures `managez-server` to serve both on port 8080 with SPA fallback.
- Writes `/etc/managez/server.env` (preserving a timestamped backup of any existing file) with `DATABASE_URL`, `BIND_ADDR`, `PUBLIC_URL`, and `WEB_DIR`. `COOKIE_SECURE` is enabled automatically for `https://` public URLs.
- If no `--database-url` (or existing `DATABASE_URL`) is provided, installs and starts local PostgreSQL via `apt-get`, `dnf`/`yum`, or `pacman`, creates the `managez` role/database with a random password, and writes the connection string to the config. Use `--no-postgres` to forbid package installation and supply `--database-url` yourself.
- Creates the `managez` system user and a `managez-server.service` systemd unit (`Restart=always`), enables and starts it. The server runs SeaORM migrations automatically on startup.
- Installs `/usr/local/lib/managez-update` and a narrow sudoers rule so `/config` can update the server directly from the web UI. Run `/opt/managez/managez-server config-otp` on the server to print a 5-minute one-time code for `/config` (the CLI loads `/etc/managez/server.env` automatically when `DATABASE_URL` is unset; override with `MANAGEZ_SERVER_ENV`); there is no central admin account. The updater uses `systemd-run` to survive the server restart and calls the installer with `--update`.
- Use `--no-service` with `--prefix`/`--config-dir` to install files without systemd (e.g. testing or a custom process manager), or `--version`/`--bind-addr` to override defaults.
- Runs the installation inside a transient `systemd-run` unit, so it keeps going even if the SSH connection drops. While connected, the command waits and prints the install log; the log is also at `/var/log/managez-install.log`. Set `MANAGEZ_INSTALL_FOREGROUND=1` to disable detaching for debugging.

Check it with `systemctl status managez-server` and `journalctl -u managez-server -f`, then open the `PUBLIC_URL` (default `http://localhost:8080`). On a real server, put HTTPS in front (reverse proxy) and re-run the installer with the `https://` public URL so cookies and passkeys use the right origin.

### Windows server install

Run PowerShell as Administrator:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -Command "& ([scriptblock]::Create((Invoke-RestMethod -UseBasicParsing 'https://github.com/lbirkert/managez/releases/latest/download/install-server.ps1')))" -DatabaseUrl 'postgres://managez:password@localhost:5432/managez'
```

`install-server.ps1` downloads `managez-server-windows-x86_64.zip`, installs to `%ProgramFiles%\managez`, writes `.env`, and registers the `managez-server` startup scheduled task. It supports `-Version`, `-Archive`, `-PublicUrl`, `-BindAddr`, `-Prefix`, `-Update` (preserving `.env`), and `-NoService`; PostgreSQL must be available and supplied via `-DatabaseUrl` or `$env:DATABASE_URL`.

## Local development

Prerequisites: Rust 1.100+, Node 22+, PostgreSQL.

With [just](https://github.com/casey/just) installed:

```bash
cp .env.example .env
# create the database and set DATABASE_URL
just dev             # builds the agent fresh, runs API on :8080 and web on :5173
just build           # builds the Rust workspace and the web app
```

The dev server embeds the current checkout in its build-time source archive, so generated install commands build `managez-agent` from the local source in a fresh temporary `CARGO_TARGET_DIR` on every install and launcher start (no binary is staged or served by the dev server, and no build cache is kept). Nothing is staged by `just build` or Docker either.

In local development leave `PUBLIC_API_URL` empty so the browser calls the web origin and Vite proxies `/api` (including WebSocket terminal traffic) to `http://127.0.0.1:8080`. Override the target with `API_PROXY_TARGET` if the API runs elsewhere.

The production frontend is a static site: `npm run build` emits `apps/web/build` (`index.html`, `200.html`, hashed `_app/immutable/*` assets, and precompressed `.gz`/`.br` files). Set `PUBLIC_API_URL` at build time when the static site is served from a different origin than the API:

```bash
cd apps/web
PUBLIC_API_URL=https://api.example.com npm run build
```

Serve `apps/web/build` with any static host (the Docker image uses nginx with SPA fallback and caching; see `docker/web.nginx.conf`). Leave `PUBLIC_API_URL` empty when the site and API share an origin through a reverse proxy.

Without `just`:

```bash
cp .env.example .env
# create the database and set DATABASE_URL
cargo run -p managez-server

cd apps/web
npm install
npm run dev          # proxies /api to http://localhost:8080
```

The dev server serves its embedded source archive at `/api/agent/source.zip`, so generated install commands build the agent from local source in a fresh temporary target directory whenever no matching release binary exists (no cache, and the server never serves binaries). To test the agent manually without Docker:

```bash
curl -fsSL http://localhost:8080/api/agent/install.sh | sh -s -- \
  --api-key '<machine-api-key>' --mode transient
```

For a root transient session use `--mode transient-root` under `sudo sh` (or pick **Transient (root)** in the UI).

CI releases provide prebuilt `managez-agent-<os>-<arch>` binaries (including `.exe` for Windows) under `https://github.com/lbirkert/managez/releases/download/v<version>/`. The server never hosts agent binaries; if no release asset exists the installer compiles the embedded source archive locally.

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
| POST | `/api/auth/register` | Creates a user account and session (projects are created separately) |
| POST | `/api/auth/guest` | Sign in as the read-only guest account when guest access is enabled |
| GET | `/api/settings/public` | Public server settings (registration, verification, guest access) |
| POST | `/api/auth/login` | Email/password login, sets `managez_session` cookie |
| POST | `/api/auth/logout` | Revokes current session |
| GET/PATCH | `/api/auth/me` | Current user + projects; update display name |
| POST | `/api/auth/password` | Change password (revokes all sessions, issues a new one) |
| POST | `/api/auth/login/2fa` | Complete a password sign-in with a TOTP or recovery code |
| POST | `/api/auth/2fa/setup` \| `/api/auth/2fa/enable` \| `/api/auth/2fa/disable` | Set up, enable, or disable TOTP two-factor authentication |
| GET/POST | `/api/auth/passkeys` | List / start registering a passkey |
| POST | `/api/auth/passkeys/register/finish` | Finish passkey registration |
| POST | `/api/auth/passkeys/login/start` \| `/api/auth/passkeys/login/finish` | Passwordless passkey sign-in |
| DELETE | `/api/auth/passkeys/{id}` | Remove a passkey |
| GET | `/api/avatars/{kind}/{owner_id}` | Public: uploaded avatar bytes or 302 to default identicon (`user`, `project`, `agent`) |
| POST | `/api/avatars/{kind}/{owner_id}/upload` | Upload a custom avatar image |
| POST | `/api/avatars/{kind}/{owner_id}/regenerate` | Generate a new random identicon seed |
| DELETE | `/api/avatars/{kind}/{owner_id}` | Reset avatar to default |
| GET | `/api/auth/sessions` | List active sessions with IP/user-agent/current/expired |
| POST | `/api/auth/sessions/revoke-others` | Sign out all other sessions |
| DELETE | `/api/auth/sessions/{session_id}` | Revoke one of your sessions |
| GET | `/api/invitations/{token}` | Public: preview a project invitation |
| POST | `/api/invitations/{token}/accept` | Accept invitation as the matching signed-in user |
| POST | `/api/invitations/{token}/register` | Public: create account for invited email and join project |
| GET/POST | `/api/projects` | List your projects / create a project |
| PATCH/DELETE | `/api/projects/{id}` | Rename or delete a project (`owner`) |
| GET | `/api/projects/{id}/members` | Members and roles |
| PATCH/DELETE | `/api/projects/{id}/members/{uid}` | Change role / remove member |
| PATCH | `/api/projects/{id}/members/{uid}/permissions` | Set per-user permission rule overrides |
| GET | `/api/projects/{id}/roles` | List project roles with effective permissions and configured rules |
| PATCH | `/api/projects/{id}/roles/{role}` | Update default permission rules for a role (`admin`, `operator`, `viewer`) |
| POST/DELETE | `/api/projects/{id}/guest` | Set guest permission rules for this project / remove guest membership |
| POST/DELETE | `/api/projects/{id}/dismiss` | Dismiss a shared project once/always or restore it |
| GET/POST | `/api/projects/{id}/invitations` | List pending invitations / create invitation |
| DELETE | `/api/projects/{id}/invitations/{iid}` | Revoke an invitation |
| GET/POST | `/api/projects/{id}/providers` | List/create provider connections |
| GET/PATCH/DELETE | `/api/projects/{id}/providers/{pid}` | Manage provider connection |
| GET | `/api/projects/{id}/providers/{pid}/resources` | List resources (direct provider endpoints are `501`; agent-detected resources are returned by `GET /api/projects/{id}/agents`) |
| GET | `/api/projects/{id}/agents` | List host machines with status, latest metrics, provider kind/version, and flat child machine objects (`id` is the child's snowflake machine ID, `resource_id` is the provider ID) |
| PATCH | `/api/projects/{id}/machines/{mid}` | Rename a host machine or a Docker/Proxmox child machine display name |
| GET | `/api/projects/{id}/machines/{mid}/metrics?minutes=60` | Unified histogram samples for a host or child machine |
| POST | `/api/projects/{id}/machines` | Create a machine entry and return its snowflake ID |
| GET | `/api/projects/{id}/machines/{mid}/install` | Get the machine API key and install/uninstall commands (requires `agents.manage`) |
| POST | `/api/projects/{id}/machines/{mid}/api-key` | Regenerate the machine API key and disconnect the current agent (requires `agents.manage`) |
| DELETE | `/api/projects/{id}/agents/{aid}` | Remove a machine and disconnect it |
| POST | `/api/auth/email/verify` | Verify an email address with a token |
| POST | `/api/auth/email/resend` | Resend the verification email |
| POST | `/api/auth/password/forgot` | Request a password-reset email |
| POST | `/api/auth/password/reset` | Complete a password reset with a token |
| GET/POST/DELETE | `/api/config/session` | Check config access, unlock with server-generated OTP, or log out |
| GET/PATCH | `/api/config` | Read/update mail and general server settings (config cookie) |
| POST | `/api/config/mail/test` | Send a test email with saved settings (config cookie) |
| GET/POST | `/api/config/update` | Check for server updates / update to latest or a specific tag (config cookie) |
| GET | `/api/projects/{id}/agents/{aid}/terminal` | WebSocket: browser terminal session (requires `console.access`) |
| GET | `/api/projects/{id}/agents/{aid}/vnc` | WebSocket: browser noVNC RFB relay through the agent (requires `console.access`) |
| GET | `/api/projects/{id}/agents/{aid}/metrics?minutes=60` | Resource histograms (CPU, memory, disk samples) |
| POST | `/api/projects/{id}/agents/{aid}/actions` | Send `shutdown` or `reboot` to the agent (requires `resources.control`) |
| POST | `/api/projects/{id}/agents/{aid}/update` | Ask an online agent to restart and fetch the server-matching version (requires `agents.manage`) |
| GET | `/api/projects/{id}/agents/{aid}/resources/{rid}/terminal` | WebSocket: container/LXC console through the host agent (requires `console.access`) |
| GET | `/api/projects/{id}/agents/{aid}/docker/images` | List Docker images on a Docker host |
| POST | `/api/projects/{id}/agents/{aid}/docker/containers` | Create a Docker container without starting it (`image`, optional `name`, `binds`, `ports`, `env`, `command`) |
| GET/PUT | `/api/projects/{id}/agents/{aid}/resources/{rid}/config` | Inspect or update a Docker container configuration (edit recreates the container) |
| DELETE | `/api/projects/{id}/agents/{aid}/resources/{rid}` | Stop and remove a Docker container |
| GET | `/api/projects/{id}/agents/{aid}/resources/{rid}/logs` | Fetch recent Docker container logs |
| GET | `/api/projects/{id}/agents/{aid}/files?path=...` | List host files, or container files with `resource_id` (requires `files.read`) |
| GET | `/api/projects/{id}/agents/{aid}/files/read?path=...` | Read a host/container file as base64 (requires `files.read`) |
| PUT | `/api/projects/{id}/agents/{aid}/files/write` | Write base64 file content to host/container (requires `files.write`) |
| POST | `/api/projects/{id}/agents/{aid}/files/create` | Create a file or directory (requires `files.write`) |
| POST | `/api/projects/{id}/agents/{aid}/files/delete` | Delete a file or directory (requires `files.write`) |
| POST | `/api/projects/{id}/agents/{aid}/files/transfer` | Copy or move a file or directory (requires `files.write`) |
| POST | `/api/projects/{id}/agents/{aid}/resources/{rid}/actions` | Send `start`, `stop`, or `restart` for a detected VM/container (requires `resources.control`) |
| POST | `/api/agent/enroll` | Public: enroll using the machine API key, returns the same agent ID and token |
| GET | `/api/agent/connect/{aid}` | WebSocket: agent connects with `x-managez-agent-token` (or Bearer) |
| GET | `/api/agent/install.sh` | Public: POSIX installer script (Linux/macOS/BSD) |
| GET | `/api/agent/install.ps1` | Public: Windows installer script |
| GET | `/api/agent/uninstall.sh` | Public: POSIX uninstall script |
| GET | `/api/agent/uninstall.ps1` | Public: Windows uninstall script |
| GET | `/api/agent/version/{target}` | Public: agent version expected for a binary target |
| GET | `/api/agent/source.zip` | Public: embedded agent source archive for local builds |
| GET | `/api/projects/{id}/audit` | Audit events |

Invitation links are generated by the web UI using the browser's current origin (`/invite/<token>`). Virtualization resources detected by agents support start/stop/restart actions; direct server-side provider connections remain planned.

## Roles & permissions

| Role | Permissions |
| --- | --- |
| `owner` | All permissions, including project management, owner assignment, and member removal |
| `admin` | Members (except owners), invitations, providers, agents, machine details/metrics, resources, container logs, console, files read/write, audit |
| `operator` | Agents read, machine details/metrics, resource read/control, container logs, console access, files read/write |
| `viewer` | Agents read, machine details/metrics, resource and provider read access, container logs, files read (no permissions, console access, writes, or control) |

Each member's effective permissions are the role defaults above overridden by configured per-role rules and per-user allow/deny rules on the **Permissions** tab. Guest access is disabled by default and enabled in `/config`; the project Permissions tab configures the shared guest account's permission rules (for example read-only access). Machine creation, API-key access/regeneration, and machine removal require `agents.manage`. All agent management routes are project-scoped. Only owners can rename/delete a project or grant/remove owner role; a project must always retain at least one owner. Permissions are enforced server-side; the frontend is not trusted for authorization. Guests cannot read permission rules unless explicitly granted `members.read`.

## Agent protocol

- Enrollment: `POST /api/agent/enroll` with `{ api_key, hostname, os, arch, agent_version?, transient? }` (`token` is accepted as a legacy alias); the API key is looked up by its SHA-256 hash on an existing machine row, which is updated and returned. The response contains `{ agent_id, agent_token, heartbeat_interval_seconds }`.
- Connection: outbound WebSocket to `/api/agent/connect/{agent_id}` using `x-managez-agent-token`. Token is stored hashed (SHA-256) server-side; agent config is `0600`.
- Heartbeats: JSON messages tagged by `type` (`heartbeat`, `connected`, `heartbeat_ack`, `error`), protocol version `1`, default interval 15 seconds (minimum 5).
- Metrics currently reported: CPU percentage, memory used/total bytes, disk used/total bytes, uptime.
- Presence: the server tracks live connections in memory (`AgentHub`); duplicate connections replace the previous one and only the current connection can mark an agent offline on disconnect.
- Terminal protocol messages (JSON tagged by `type`): server→agent `terminal_open { session_id, cols, rows }`, `terminal_input { session_id, data }`, `terminal_resize { session_id, cols, rows }`, `terminal_close { session_id }`; agent→server `terminal_output { session_id, data }` (base64 bytes) and `terminal_closed { session_id, reason? }`.
- Browser terminal WebSocket: server→browser `{ type: "output", data }` (base64), `{ type: "closed", reason? }`, `{ type: "error", message }`; browser→server `{ type: "input", data }`, `{ type: "resize", cols, rows }`, `{ type: "close" }`. Sizes are clamped to cols 10–500 and rows 5–200; input frames are capped at 64 KiB. When an agent disconnects, its browser terminals are closed cleanly.
- VNC protocol messages (JSON tagged by `type`): server→agent `vnc_open { session_id }`, `vnc_input { session_id, data }` (base64 RFB bytes), `vnc_close { session_id }`; agent→server `vnc_output { session_id, data }` and `vnc_closed { session_id, reason? }`. The browser WebSocket carries raw binary RFB frames via noVNC.

## Security notes

- Passwords hashed with Argon2id; minimum length 12
- Session and agent tokens are random opaque values stored only as SHA-256 hashes; session cookie is `HttpOnly`, `SameSite=Lax`, optional `Secure`
- Server configuration access uses short-lived OTPs generated only by the `/opt/managez/managez-server config-otp` CLI on the host (hashed at rest, 5-minute sliding inactivity expiry, strict config cookie) instead of a central admin account
- Mail-backed email verification and password reset tokens are random, hashed at rest, single-use, and expiring (24 hours for verification, 60 minutes for reset)
- Machine API keys are random opaque values stored hashed at rest (the dashboard displays the key for machine management); regenerating a key invalidates the previous one
- Row-level checks via project memberships; audit events for auth, project, member, invitation, provider, and agent actions
- Serve the API over HTTPS/TLS in production so agent tokens and sessions are protected in transit
- Provider credential encryption (`credentials_encrypted`) is modelled in the schema but encryption/decryption is **not implemented yet** — do not store real production credentials until master-key envelope encryption lands
- Sessions update `last_used_at` on use; password changes revoke all sessions and issue a fresh one
- CSRF protection, rate limiting, and OIDC/SSO are planned

## Roadmap

1. **Foundation** — workspace, schema, projects + invitations + account/session management + RBAC, agent enrollment + metrics + dashboard, compose stack
2. **Agent shell + live overview** — PTY web terminal over the agent tunnel and Cockpit-style overview/metrics
3. **Agent console + power** — VNC console over the agent tunnel (implemented), host shutdown/reboot (implemented), start/stop/restart and service control, fuller Cockpit-style host pages (next)
4. **Agent-managed virtualization** — Docker container and Proxmox VE VM/LXC inventory, metrics, start/stop/restart, flat per-machine pages with rename and console via the agent (implemented)
5. **SSH bootstrap** — first install and restarting a failed agent over SSH, then hand off to the outbound agent
6. **Proxmox VE direct mode** — API token support, resource inventory, lifecycle actions, shell/VNC console
7. **Hardening** — credential envelope encryption, CSRF, rate limits, OIDC/SSO, fuller tests

## License

MIT — see [LICENSE](./LICENSE).
