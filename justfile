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
        trap - EXIT INT TERM
        kill "$api_pid" "$web_pid" 2>/dev/null || true
        wait "$api_pid" "$web_pid" 2>/dev/null || true
    }
    trap cleanup EXIT
    trap 'exit 130' INT TERM
    # Poll instead of `wait -n` so this works with macOS's Bash 3.2.
    while kill -0 "$api_pid" 2>/dev/null && kill -0 "$web_pid" 2>/dev/null; do
        sleep 1
    done
    set +e
    if ! kill -0 "$api_pid" 2>/dev/null; then
        wait "$api_pid"
        status=$?
    else
        wait "$web_pid"
        status=$?
    fi
    exit "$status"

# Run formatting, tests, and frontend type checks.
check:
    cargo fmt --all --check
    cargo test --workspace
    cd apps/web && npm run check
