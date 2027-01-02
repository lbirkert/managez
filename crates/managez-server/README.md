# managez-server

Central HTTP and WebSocket server for managez: authentication, projects and permissions, machine APIs, console/file relays, configuration and static web UI hosting.

- `src/main.rs` — entry point, CLI and HTTP server
- `src/config.rs` — environment configuration; `state.rs` — shared application state
- `src/auth.rs`, `authz.rs`, `session.rs`, `config_auth.rs`, `settings.rs` — auth, permissions, sessions and settings
- `src/security/` — password/token helpers (`auth.rs`) and WebAuthn setup
- `src/agent_hub.rs` — pending agent RPC and console session hubs
- `src/mail.rs` — SMTP mail delivery for rendered emails
- `src/routes/` — HTTP/WebSocket handlers:
  - `agents.rs` and `agents/{console,docker,files,records,scripts}.rs` — machines, consoles, Docker, files and install scripts
  - `projects.rs` and `projects/{members,roles,guest,dismiss,invitations}.rs` — projects, permissions and invitations
  - `auth*.rs`, `auth_security/` — accounts, sessions, TOTP and passkeys
  - `config.rs`, `providers.rs`, `audit.rs`, `avatars.rs`, `invitations.rs`, `server_update.rs`, `health.rs`
- `src/routes/util.rs`, `src/error.rs` — request helpers and API error shapes
