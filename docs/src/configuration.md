# Server configuration & updates

Server-wide configuration lives at **`/config`**, separate from project settings and user settings.

## Opening /config

The dashboard is protected by a short-lived one-time password generated on the server host:

```bash
sudo /opt/managez/managez-server config-otp
```

Enter the code on the `/config` login screen. The session expires after 5 minutes of inactivity; every authenticated config request resets the timer. The code is printed once and is not stored in plaintext.

## General settings

The configuration dashboard covers:

- **Guest access** — enable/disable the guest account and the **Continue as guest** login button. Guest permissions are still configured per project on the Permissions tab; this toggle only controls whether guests are allowed.
- **Registration** — allow or close public account registration.
- **Require email verification** — require new accounts to verify their email before use.
- **Public URL** — the externally reachable URL used for links, WebAuthn and install commands.
- **Mail (SMTP)** — host, port, TLS/auth, credentials and sender. A test-send action verifies the configuration. Mail enables verification emails and password reset.

## Server updates

If the server was installed with the Linux installer (systemd), the config dashboard shows a **Server update** card:

- Current server version and commit.
- Available **Stable** (latest GitHub release) and **Nightly** (`main-nightly`) versions, with an up-to-date indicator.
- Buttons to start an update to the selected channel or a specific release tag.

Starting an update schedules a root helper (`/usr/local/lib/managez-update`) through `systemd-run`, so the process survives the server restart. The helper downloads the release's `install-server.sh`, runs it with `--update` (preserving your environment file), and the server restarts. The UI polls health and reloads when the server is back.

The server checks GitHub releases anonymously (rate-limited per IP). For higher limits, set `GITHUB_TOKEN` (or `MANAGEZ_GITHUB_TOKEN`) in `/etc/managez/server.env`. The update buttons are available to the server administrator account (the first registered user); other users do not see the card.

Server updates via the web UI require a systemd installation created by `install-server.sh`. Docker and Windows deployments should be updated through their own deployment mechanism.

## Run modes for agents

Agents are configured at install time with a server URL and a machine API key (plus optional VNC settings). Their modes are described in [Quick start](quickstart.md). Agents automatically update to match the server version; the old agent stays online while the new binary is prepared and shows an **Updating** indicator in the dashboard.

## Environment reference

For deployment-level environment variables, file locations, PostgreSQL, reverse proxy and release details see [Deployment](deployment.md) under Advanced. Most users only need `/config` and the installers.
