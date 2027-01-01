# Security & authentication

## Passwords and sessions

- Passwords are hashed with Argon2id. Policy: 12–256 characters.
- Login uses a dummy Argon2 verification for unknown emails to reduce timing
  differences.
- Sessions are random opaque tokens stored as SHA-256 hashes with expiry
  (`SESSION_TTL_DAYS`, default 14), IP address, user agent and last-used time.
- The session cookie `managez_session` is `HttpOnly`, `SameSite=Lax`, `Path=/`
  and `Secure` when `COOKIE_SECURE=true` (automatically set by the server
  installer for HTTPS public URLs).
- Users can list and revoke sessions or revoke all other sessions. Changing a
  password revokes all sessions and issues a new one.

## Two-factor authentication

TOTP (RFC 6238, SHA-1, 6 digits, 30-second step) is supported alongside
passwords:

1. Setup returns a secret, `otpauth://` URL and QR PNG data URL.
2. Enabling requires a valid code; replay of the same TOTP time step is
   rejected via `totp_last_step`.
3. Eight one-time recovery codes are generated and stored hashed. The UI lets
   the user download them as a PDF instead of showing plaintext codes.
4. When 2FA is enabled, password login returns a challenge token; the client
   completes login with a TOTP or recovery code.
5. Disabling requires the password (if set) and a current code.

## Passkeys / WebAuthn

Passkeys use `webauthn-rs` with origin/RP ID configured from
`WEBAUTHN_ORIGINS` / `WEBAUTHN_RP_ID`, falling back to `ALLOWED_ORIGINS`,
`PUBLIC_URL` or `http://localhost:5173`. Registration and authentication
challenges are stored server-side with expiry and attempt limits. Passkeys are
listed and removable from User settings. Sign-in supports a passkey-first flow
after entering the email.

## Server configuration access

There is no central server-admin account. Server settings live at `/config` and
are unlocked with a one-time code produced on the host by
`/opt/managez/managez-server config-otp`. The code is stored hashed, expires after 5 minutes
of inactivity, and every authenticated config request slides the expiry forward.
The config cookie is `HttpOnly`, `SameSite=Strict`, `Path=/` and `Secure` when
configured, with no client-side max-age so expiry is enforced by the server.

## Email verification, password reset, and mail

When mail is enabled in `/config`, new accounts can be required to verify their
email address before signing in. Verification tokens (24 hours) and password
reset tokens (60 minutes) are random opaque values stored hashed, single-use,
and scoped by purpose. Password reset revokes all sessions and logs the user in
with a fresh session. `/config` also controls registration availability, the
public app URL used in emailed links, and the SMTP connection (STARTTLS, TLS, or
plain; optional credentials). Saved SMTP passwords are never returned by the API.

## Roles and permissions

| Permission | Owner | Admin | Operator | Viewer |
| --- | --- | --- | --- | --- |
| Project settings / delete | yes | no | no | no |
| Members read/invite/manage | yes | yes | no | no |
| Providers read | yes | yes | yes | yes |
| Providers write | yes | yes | no | no |
| Machines / agents read | yes | yes | yes | yes |
| Machines / agents manage | yes | yes | no | no |
| Machine details read | yes | yes | yes | yes |
| Machine metrics read | yes | yes | yes | yes |
| Resources control | yes | yes | yes | no |
| Container logs read | yes | yes | yes | yes |
| Console / VNC access | yes | yes | yes | no |
| Files read | yes | yes | yes | yes |
| Files write | yes | yes | yes | no |
| Audit read | yes | yes | no | no |

Owners cannot be removed or demoted while they are the last owner; admins
cannot modify owners. The **Permissions** tab lets project administrators edit
the default allow/deny rules for the `admin`, `operator`, and `viewer` roles,
and add per-user, per-guest, or per-role allow/deny permission rules (firewall-
style, with later rules overriding role defaults). All checks are enforced
server-side.

## Guest access

Guest access is disabled by default and toggled in `/config`. When enabled, the
login page offers **Continue as guest**, signing in to a shared read-only guest
account. Rules on the **Permissions** tab configure the guest account's own
permission rules (for example machines read and console access); the viewer
default does not include reading permission rules, so guests cannot open the
Permissions tab unless explicitly allowed. Enabling or disabling guest access
is server configuration, not a project permission setting. Guest accounts cannot register, create projects, change credentials,
manage passkeys/2FA, or upload avatars.

## Invitations

Invitations are project-scoped, stored hashed, expire (default 168 hours,
range 1–720), and are restricted to the invited email address. They can be
accepted by an existing matching account or used to register a new account.
Invitation links are `/invite/<token>`.

## Machine API keys

Each machine has a random API key stored hashed in `agents.token_hash`. The
dashboard exposes the key in the Install Agent popup for administrative use;
regenerating it invalidates the previous key and disconnects the agent. The
same key authenticates enrollment/re-enrollment and the outbound agent
WebSocket. Reinstalling preserves machine metadata because the key maps back
to the existing machine row.

Older enrollment tokens used for one-time registration are no longer issued;
the legacy `--token` flag is accepted only as an alias for `--api-key`.

## Supply-chain and execution boundary

- The server does not accept uploaded binaries or execute arbitrary build
  artifacts from users.
- Agents are obtained from release assets or compiled from the server's own
  source archive; the installer verifies that the binary's version matches the
  server version.
- Source archives are generated by the server at build time from the repo
  contents and served read-only at `/api/agent/source.zip`.
- The server serves only API routes plus the optional static frontend; it does
  not expose agent-centric privileged shell endpoints to browsers beyond the
  authenticated console route.

## Hardening recommendations

- Serve the dashboard and API over HTTPS behind a reverse proxy.
- Set `COOKIE_SECURE=true` and configure `PUBLIC_URL` and `ALLOWED_ORIGINS`.
- Restrict PostgreSQL access to the server.
- Back up the database; audit events record security-relevant actions.
- Run the agent as root only when required (auto-provisioning VNC on macOS,
  full system visibility); otherwise use `user` mode.
