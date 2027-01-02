# Security & authentication

managez is designed for self-hosting with multiple users, per-project access control and no standing superuser account inside the web application.

## Passwords and sessions

- Passwords are hashed with Argon2id and must be 12–256 characters.
- Sessions use an HTTP-only `managez_session` cookie. Session tokens are random 256-bit values stored only as SHA-256 hashes in the database.
- Sessions expire after a configurable period and can be revoked individually or all at once from the user settings popup (**Sessions**).
- User settings are available from the account button in the sidebar popup (not tied to the project page).

## Two-factor authentication

Users can enable TOTP two-factor authentication (authenticator apps such as 1Password, Google Authenticator or Aegis). Recovery codes can be downloaded as a PDF. Recovery codes can be used once in place of a TOTP code; disabling or regenerating 2FA requires a current code.

## Passkeys

Users can register one or more WebAuthn passkeys from user settings. The login flow supports passkey sign-in after entering an email address, with password/TOTP as fallbacks. Passkeys are bound to the server's public origin, so keep `PUBLIC_URL` / `WEBAUTHN_*` configuration stable.

## Email verification and password reset

When SMTP mail is configured (and, for registration, email verification is enabled), new accounts receive a verification link and users can request a password reset email. Resetting a password revokes all existing sessions. Set the public URL correctly so links point at your server.

## Machine and agent credentials

- Each machine has a unique API key stored hashed on the server. The key is used when installing/reinstalling the agent and can be regenerated from the machine's **Install Agent** popup; regeneration immediately disconnects the current agent.
- Agents authenticate to the server's agent WebSocket using this key. No inbound access to managed hosts is required.
- Agent file and Docker operations are scoped to the specific machine the agent represents.

## Server administration

There is no central admin account in the user table. Server-wide configuration is reached through the `/config` dashboard gated by a short-lived one-time code generated on the server host:

```bash
sudo /opt/managez/managez-server config-otp
```

The code and the resulting config session expire after 5 minutes of inactivity, with the timer sliding forward on every authenticated request. Anyone with shell access to the server can generate a new code.

The first registered user is the server administrator (`is_server_admin`) and is the only role allowed to check and trigger **Server updates** from the UI. This is an account flag for server updates, not a web-based admin dashboard.

## Guest accounts

Guest access is a server-wide switch in `/config`. Guests use a shared read-only-style account and only see projects shared with the guest account. Configure guest permissions with rules targeting `@Guest` on each project's Permissions tab. Guests cannot access user profile, 2FA, passkey, avatar or session management. The default viewer role has no `members.read` permission, so guests cannot read permission rules unless explicitly granted.

## Permissions and access control

See [Projects & permissions](permissions.md) for roles, firewall-style allow/deny rules and granular permissions. The server authorizes every endpoint rather than relying on hidden UI.

## Production checklist

1. Serve managez over HTTPS via a reverse proxy and set `PUBLIC_URL` to the HTTPS URL.
2. Set `COOKIE_SECURE=true` (or use the installer's public-URL defaults) and restrict CORS to your origin.
3. Configure SMTP so email verification and password reset work.
4. Back up PostgreSQL and `/etc/managez/server.env`.
5. Keep the server and agents updated via the web UI; agents download builds only from the configured release source.
6. Use a firewall so only the web UI and API are reachable; agents need outbound HTTPS/WSS only.
