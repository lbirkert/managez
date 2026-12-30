set shell := ["bash", "-euo", "pipefail", "-c"]

# Build the host agent binary and stage it for /api/agent/download.
stage-agent:
    #!/bin/sh
    set -eu
    cargo build -p mangez-agent
    mkdir -p agent-bin
    os="$(uname -s)"
    case "$os" in
        Linux) os=linux ;;
        Darwin) os=macos ;;
        *) echo "unsupported operating system: $os" >&2; exit 1 ;;
    esac
    arch="$(uname -m)"
    case "$arch" in
        x86_64|amd64) arch=x86_64 ;;
        aarch64|arm64) arch=aarch64 ;;
        armv7l|armv7) arch=armv7 ;;
        *) echo "unsupported architecture: $arch" >&2; exit 1 ;;
    esac
    target="mangez-agent-${os}-${arch}"
    cp target/debug/mangez-agent "agent-bin/${target}"
    echo "Staged agent-bin/${target}"

# Build the Rust workspace (API + agent) and the SvelteKit frontend.
build: stage-agent
    cargo build --workspace
    cd apps/web && npm run build

# Run the API and frontend dev servers together. Requires .env with DATABASE_URL.
dev: stage-agent
    #!/usr/bin/env bash
    set -euo pipefail
    # Put each background job in its own process group so cleanup also stops
    # cargo's server child and npm's vite child (portable to macOS Bash 3.2).
    set -m
    cd "{{justfile_directory()}}"
    if [ ! -d apps/web/node_modules ]; then
        (cd apps/web && npm install)
    fi
    cargo run -p mangez-server &
    api_pid=$!
    (cd apps/web && npm run dev) &
    web_pid=$!
    cleanup() {
        status=$?
        trap - EXIT INT TERM
        for pid in "$api_pid" "$web_pid"; do
            if [ -n "$pid" ]; then
                # `set -m` makes each job a process-group leader, so kill the
                # whole group even if the leader already exited.
                kill -TERM -- "-$pid" 2>/dev/null || kill -TERM "$pid" 2>/dev/null || true
            fi
        done
        wait "$api_pid" "$web_pid" 2>/dev/null || true
        exit "$status"
    }
    trap cleanup EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM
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
