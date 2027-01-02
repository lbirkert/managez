# Development

## Prerequisites

- Rust 1.100+ (edition 2024)
- Node.js 22+ and npm
- PostgreSQL (or Docker to run one)
- optional: `just` as task runner

The workspace requires a running PostgreSQL database for the server. Set
`DATABASE_URL` in `.env`; migrations run on startup.

## Workspace layout

```text
crates/
  managez-core/       shared types, protocol, snowflake IDs, permissions
  managez-db/         SeaORM entities and connection setup
  managez-email/      MJML email templates and renderers
  managez-migration/  migrations
  managez-providers/  provider trait and legacy direct provider stubs
  managez-server/     Axum API, WebSockets, static serving
  managez-agent/      host agent binary
apps/web/            SvelteKit static frontend
scripts/             agent/server install and uninstall scripts
docs/                mdBook documentation + OpenAPI spec + Scalar page
docker/              container builds for API and web
```

Each crate has a short `README.md` explaining its purpose and files. Notable
module boundaries:

- `managez-agent/src/virtualization/` is split into `detection.rs`,
  `docker.rs`, `proxmox.rs` and `mod.rs` (shared filesystem/file operations).
- `managez-agent/src/hostinfo/network.rs` holds network device/service
  collection; `hostinfo.rs` holds hardware/OS info.
- `managez-server/src/security/` holds auth helpers and WebAuthn setup.
- `managez-server/src/routes/agents/` splits machine routes into `console`,
  `docker`, `files`, `records` and `scripts`; `routes/projects/` splits member,
  role, guest, dismissal and invitation handlers.

## Just recipes

```bash
just dev      # builds/runs server + Vite dev server, cleans up process groups
just build    # cargo build workspace + static frontend build
just check    # cargo fmt check, tests, frontend check
```

`just dev` builds the agent and stages it in a temporary agent directory (no
persistent build cache), sets `DEV_AGENT_SOURCE_DIR`/related dev settings as
needed, and starts the server and frontend together. Ctrl-C tears down both
process groups so no server or Vite processes are left holding ports.

For manual frontend work:

```bash
cd apps/web
npm install
npm run check
npm run build
```

`PUBLIC_API_URL` is a build-time public env variable. In local dev the Vite
proxy forwards `/api` to `API_PROXY_TARGET` (default `http://127.0.0.1:8080`).

## Tests

```bash
cargo fmt --all --check
cargo check --workspace --all-targets
cargo test --workspace --locked
cd apps/web && npm run check && npm run build
sh -n scripts/install-agent.sh scripts/install-server.sh scripts/uninstall-agent.sh
```

Rust unit tests cover protocol serialization, permissions, password hashing,
snowflake IDs, metrics/APFS filtering, host info parsing, VNC provisioning and
tunnelling, PTY round-trips and update target/version helpers.

## Documentation

```bash
# with mdbook installed
mdbook build docs
mdbook serve docs
```

The Scalar reference page is `docs/api/index.html`; it loads
`docs/openapi.yaml`. In CI the workflow copies both into `docs/book/api/` so
the reference is available at `/api/` on GitHub Pages.

To validate the OpenAPI spec locally, use any OpenAPI 3 linter or load the
Scalar page with a local static server after copying `openapi.yaml` next to
`index.html`.
