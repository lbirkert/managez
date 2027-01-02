# Quick start

The fastest way to try managez is Docker Compose. The native installers are recommended for a permanent server.

## Option 1: Docker Compose

1. Clone the repository and start the stack:

   ```bash
   cp .env.example .env
   docker compose up --build -d
   ```

   Set `POSTGRES_PASSWORD`, `DATABASE_URL`, `PUBLIC_URL` and `PUBLIC_API_URL` in `.env` for anything beyond local testing.

2. Open `http://localhost:3000` and create an account.
3. Create a project, then add a machine (see below).

The API is on `http://localhost:8080`.

## Option 2: Install the server on Linux

```bash
curl -fsSL https://github.com/lbirkert/managez/releases/latest/download/install-server.sh -o /tmp/managez-install-server.sh && \
  sudo sh /tmp/managez-install-server.sh
```

The installer sets up PostgreSQL (unless you pass `--no-postgres`), installs to `/opt/managez`, writes `/etc/managez/server.env` and starts the `managez-server` systemd service. Use `--public-url https://managez.example.com` when you access it through a domain. Updates can be applied with the same script and `--update`.

## Option 3: Install the server on Windows

Run PowerShell as Administrator:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -Command "& ([scriptblock]::Create((Invoke-RestMethod -UseBasicParsing 'https://github.com/lbirkert/managez/releases/latest/download/install-server.ps1')))" -DatabaseUrl 'postgres://managez:password@localhost:5432/managez'
```

PostgreSQL must be reachable. The installer installs under `%ProgramFiles%\managez` and registers a `managez-server` scheduled task.

## Connect your first machine

1. In the web UI open a project and click **Machines**.
2. Click **Add machine**. managez creates the machine entry and opens its page.
3. Click **Install Agent**. The popup shows a unique machine API key and an install command for Unix or Windows.
4. Choose a run mode and run the generated command on the host you want to manage.

| Mode | Best for | Notes |
| --- | --- | --- |
| `system` | Permanent servers (Linux systemd / macOS LaunchDaemon) | Runs as root, survives reboot |
| `user` | Permanent per-user install | No root required, fewer host permissions |
| `transient` | Quick tests | Runs in the foreground, removed on disconnect |
| `transient-root` | Temporary testing with VNC/system features | Runs with root privileges, removed on disconnect |

The agent connects out to the server automatically; no inbound ports are needed. Its version matches the server, and it can update itself when the server updates.

## Next steps

- [Machines & monitoring](machines.md)
- [Docker containers](docker.md)
- [Proxmox VE](proxmox.md)
- [Permissions & guest access](permissions.md)
- [Server configuration](configuration.md) — generate a `/config` access code on the server with `/opt/managez/managez-server config-otp`.
