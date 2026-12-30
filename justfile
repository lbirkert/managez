set shell := ["bash", "-euo", "pipefail", "-c"]

# Build the Rust workspace (API + agent) and the SvelteKit frontend.
build:
    cargo build --workspace
    cd apps/web && npm run build

# Run the API and frontend dev servers together. Requires .env with DATABASE_URL.
dev:
    #!/usr/bin/env bash
    set -euo pipefail
    cd "{{justfile_directory()}}"
    if [ ! -d apps/web/node_modules ]; then
        (cd apps/web && npm install)
    fi
    cargo run -p mangez-server &
    api_pid=$!
    (cd apps/web && npm run dev) &
    web_pid=$!
    cleanup() {
        kill "$api_pid" "$web_pid" 2>/dev/null || true
    }
    trap cleanup EXIT INT TERM
    wait -n "$api_pid" "$web_pid"

# Run formatting, tests, and frontend type checks.
check:
    cargo fmt --all --check
    cargo test --workspace
    cd apps/web && npm run check
