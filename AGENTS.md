# Working in this repository

This is the **managez** monorepo: a Rust server, an outbound Rust agent, and a SvelteKit frontend.

## Style

**This is the MOST IMPORTANT SECTION in this document. Keep it in mind at all times when making any UI or product decision.**

- Hide content that is not important most of the time behind a second step or popup. Keep the main surface focused on the common path: move rarely used fields, advanced options, and clarifying copy into a dialog, popup, or later step instead of showing them permanently.

## Where things are

- `crates/managez-server/` — Axum HTTP/WebSocket server, auth, projects, machine APIs and static frontend hosting.
- `crates/managez-agent/` — host agent: metrics, host info, terminals, VNC, files, Docker/Proxmox and self-updates.
- `crates/managez-core/` — shared agent protocol types, snowflake IDs, permissions and provider types.
- `crates/managez-db/` — SeaORM entities and PostgreSQL connection setup.
- `crates/managez-migration/` — versioned database migrations. New schema changes get a new migration registered in `src/lib.rs`.
- `crates/managez-providers/` — legacy/direct provider integration stubs.
- `apps/web/` — SvelteKit static web UI. Main app styles are in `src/app.css` and `src/theme.css`.
- `scripts/` — Linux/macOS and Windows install/uninstall scripts embedded by the server.
- `docs/` — mdBook documentation (`docs/src/`), OpenAPI spec (`docs/openapi.yaml`) and Scalar page.
- `docker/` — Dockerfiles and nginx config; `.github/workflows/` — CI, releases and docs publishing.

Each crate has a short `README.md` describing its purpose and file index.

## Commands

```bash
just dev            # run server + Vite dev server with cleanup
just build          # cargo build workspace + frontend build
just check          # cargo fmt check, Rust tests, frontend check

cargo fmt --all
cargo check --workspace --all-targets
cargo test --workspace --locked
cd apps/web && npm run check && npm run build
```

Validate docs/API changes with `mdbook build docs` if available and an OpenAPI linter (Redocly). Check shell changes with `sh -n scripts/*.sh`.

## Conventions

- Product and brand name is **managez**; `https://lbirkert.com/managez` is only the documentation URL.
- Keep crates prefixed with `managez-`; keep modules focused and files reasonably small.
- Use edit/write tools for repository edits rather than ad-hoc scripts.
- Run the relevant checks before considering work done. Verify scripts and builds, not only compilation.
- Keep scripts compatible with macOS Bash 3.2 as well as Linux.
- Permissions live in `crates/managez-core/src/permissions.rs`; server checks go through `require_permission` in `crates/managez-server/src/authz.rs`.
- Protocol message changes go in `crates/managez-core/src/agent.rs` and must keep JSON serialization round-tripping.
- Database changes need a SeaORM migration plus entity update.
- Frontend API access goes through the `api()` helpers in `apps/web/src/lib/state.svelte.ts`; types are updated there too.
- Commit and push logical changes to `main` when appropriate (the remote may use an SSH URL for pushes).
