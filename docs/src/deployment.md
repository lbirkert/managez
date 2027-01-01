# Deployment

## Docker Compose

The repository includes `docker-compose.yml` with:

- `postgres:17-alpine` with healthcheck;
- `api` built from `docker/api.Dockerfile`;
- `web` built from `docker/web.Dockerfile` (static build served by nginx).

```bash
cp .env.example .env
# set POSTGRES_PASSWORD, DATABASE_URL, PUBLIC_URL, PUBLIC_API_URL
docker compose up --build -d
```

The frontend is a static SvelteKit build. `PUBLIC_API_URL` is baked at build
time; leave it empty when the frontend should call the API on the same origin.

## Single server with WEB_DIR

`mangez-server` can serve the built frontend itself when `WEB_DIR` points to
the static build directory:

```bash
WEB_DIR=/opt/mangez/web \
DATABASE_URL=postgres://mangez:password@127.0.0.1/mangez \
PUBLIC_URL=https://mangez.example.com \
COOKIE_SECURE=true \
ALLOWED_ORIGINS=https://mangez.example.com \
./mangez-server
```

When `WEB_DIR` is set, unknown non-API routes fall back to `200.html` (or
`index.html`), allowing client-side SvelteKit routing.

## Environment variables

| Variable | Purpose |
| --- | --- |
| `DATABASE_URL` | PostgreSQL connection string (required) |
| `BIND_ADDR` | Listen address, default `0.0.0.0:8080` |
| `SESSION_TTL_DAYS` | Session lifetime, default `14` |
| `COOKIE_SECURE` | Mark session cookie `Secure` (`true`/`false`) |
| `ALLOWED_ORIGINS` | Comma-separated CORS origins |
| `PUBLIC_URL` | Public server URL embedded in install commands |
| `WEB_DIR` | Optional directory of static frontend files |
| `WEBAUTHN_ORIGINS` | Comma-separated origins allowed for passkeys |
| `WEBAUTHN_RP_ID` | WebAuthn relying party ID (hostname) |
| `MANGEZ_WORKER_ID` | Snowflake worker ID, 0–1023 |
| `MANGEZ_BUILD_VERSION` | Override build version string |

Migrations run automatically on server startup. The server also supports the
CLI commands `/opt/mangez/mangez-server config-otp` (print a 5-minute config access code)
and `mangez-server --help`.

## Releases and CI

- `.github/workflows/ci.yml` runs formatting, Rust tests, frontend type checks
  and static frontend build.
- `.github/workflows/release.yml` builds Linux x86_64 and Windows x86_64
  server and agent artifacts on version tags (`v*`).
- `.github/workflows/main-nightly.yml` builds on every push to `main` and
  replaces the single `main-nightly` prerelease (old nightly artifacts are
  removed).

Release assets include:

- `mangez-server-linux-x86_64.tar.gz` (binary, `web/`, license, README);
- `mangez-agent-linux-x86_64`;
- `mangez-server-windows-x86_64.zip`;
- `mangez-agent-windows-x86_64.exe`;
- `install-server.sh` and `install-server.ps1`.

## Server installer

### Linux

```bash
curl -fsSL https://github.com/lbirkert/mangez/releases/latest/download/install-server.sh -o /tmp/mangez-install-server.sh && sudo sh /tmp/mangez-install-server.sh
```

The Linux installer downloads the server archive, installs to
`/opt/mangez`, writes `/etc/mangez/server.env`, optionally installs PostgreSQL
and creates the `mangez` database, then installs and starts a hardened systemd
service. Use `--update` to update an existing installation while preserving
its configuration. Other flags include `--public-url`, `--database-url`,
`--bind-addr`, `--prefix`, `--config-dir`, `--no-postgres` and `--no-service`.

The installer runs itself inside a transient `systemd-run` unit so a dropped SSH
connection cannot cancel an install or update. When the connection stays up it
waits for the unit and prints its output; the log is also written to
`/var/log/mangez-install.log`. Set `MANGEZ_INSTALL_FOREGROUND=1` to skip
detaching for debugging.

For systemd installations the installer also sets up `/usr/local/lib/mangez-update`
and a narrow sudoers rule. To unlock the server configuration page at `/config`,
run the `config-otp` subcommand on the server and open the printed URL:

```bash
/opt/mangez/mangez-server config-otp
```

The CLI automatically loads `/etc/mangez/server.env` when `DATABASE_URL` is
not already in the environment (override the path with `MANGEZ_SERVER_ENV`).

Config OTPs are single-host secrets that expire after 5 minutes without an
authenticated config request; each request in `/config` resets the timer. The
dashboard configures mail (SMTP server for verification and password-reset
emails), registration/verification policies, the public URL, and server
updates (latest stable, `main-nightly`, or a specific release tag). The update
helper uses `systemd-run` so the updater survives the server restart and invokes
the same installer with `--update`, preserving configuration.

### Windows

```powershell
powershell -ExecutionPolicy Bypass -Command "& ([scriptblock]::Create((Invoke-RestMethod -UseBasicParsing 'https://github.com/lbirkert/mangez/releases/latest/download/install-server.ps1'))) -DatabaseUrl 'postgres://mangez:password@localhost/mangez'"
```

The Windows installer downloads the server zip, installs under
`%ProgramFiles%\mangez`, writes its `.env`, creates a launcher and registers a
scheduled task. Pass `-Update` to update an existing install.

## Documentation publishing

The mdBook documentation and Scalar API reference are deployed to GitHub Pages
by `.github/workflows/docs.yml` on pushes to `main` (and manually via
`workflow_dispatch`). Enable **Settings → Pages → Source: GitHub Actions** for
the repository; the workflow builds `docs/` with mdBook, copies the Scalar API
reference and `openapi.yaml` into the site under `/api/`, and deploys the
artifact.

Published URLs (assuming repository `lbirkert/mangez`):

- documentation: `https://lbirkert.github.io/mangez/`
- API reference: `https://lbirkert.github.io/mangez/api/`
