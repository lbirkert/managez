set shell := ["bash", "-euo", "pipefail", "-c"]

# Build the Rust workspace (API + agent) and the SvelteKit frontend.
build:
    cargo build --workspace
    cd apps/web && npm run build

# Run the API and frontend dev servers together. Requires .env with DATABASE_URL.
dev:
    #!/usr/bin/env bash
    set -euo pipefail
    # Put each background job in its own process group so cleanup also stops
    # cargo's server child and npm's vite child (portable to macOS Bash 3.2).
    set -m
    cd "{{justfile_directory()}}"
    # Build the agent fresh for this dev run and stage it in a temporary
    # directory; never reuse a cached agent binary between runs.
    agent_dir="$(mktemp -d "${TMPDIR:-/tmp}/mangez-agent-dev.XXXXXX")"
    api_pid=""
    web_pid=""
    cleanup() {
        status=$?
        trap - EXIT INT TERM
        rm -rf "$agent_dir"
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
    (cd apps/web && npm install)
    cargo build -p mangez-agent
    case "$(uname -s)" in
        Darwin) agent_os=macos ;;
        *) agent_os=linux ;;
    esac
    case "$(uname -m)" in
        x86_64|amd64) agent_arch=x86_64 ;;
        arm64|aarch64) agent_arch=aarch64 ;;
        armv7l|armv7) agent_arch=armv7 ;;
        *) agent_arch=x86_64 ;;
    esac
    cp target/debug/mangez-agent "$agent_dir/mangez-agent-${agent_os}-${agent_arch}"
    AGENT_BINARY_DIR="$agent_dir" cargo run -p mangez-server &
    api_pid=$!
    (cd apps/web && npm run dev) &
    web_pid=$!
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
