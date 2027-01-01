# Agent

`managez-agent` is the single binary installed on managed hosts. Its main
commands are:

```text
managez-agent --config <PATH> enroll --server <URL> --api-key <KEY> [--name <NAME>] [--vnc-target <HOST:PORT>]
managez-agent --config <PATH> run
managez-agent transient --server <URL> --api-key <KEY> [--name <NAME>]
managez-agent status
```

A config file is created with `0600` permissions on Unix and contains the
server URL, agent ID, agent token/API key, heartbeat interval, VNC target and
VNC behavior settings. `--token` remains a legacy alias for `--api-key`.

## Installer flow

The install scripts are served by `managez-server` with `{{SERVER_URL}}`
replaced by the request base URL:

- `/api/agent/install.sh` and `/api/agent/uninstall.sh` (POSIX)
- `/api/agent/install.ps1` and `/api/agent/uninstall.ps1` (Windows)

The install command carries no `--server` or `--target` flag. The script
detects the OS family and CPU architecture locally. The UI only asks for a
coarse OS family (`Unix`/`Windows`) and a run mode.

### Binary acquisition order

1. Explicit `--binary` / `--binary-url` for local development.
2. A matching GitHub release asset for the exact server build version.
3. The `main-nightly` prerelease.
4. Compilation from the server's source archive `/api/agent/source.zip`
   (requires Rust and Git; uses a fresh temporary `CARGO_TARGET_DIR`).

The server does **not** accept uploaded binaries and does not ship prebuilt
agent binaries by default. Builds include the short commit hash in their
version (`0.1.0+<hash>`), so the installer verifies that any downloaded binary
matches the version it expects.

### Launcher and updates

Persistent installs write a small launcher at the configured binary path:

- `system`: `/usr/local/bin/managez-agent` + `/etc/managez/agent.json`
- `user`: `~/.local/bin/managez-agent` + XDG config directory

The launcher queries `/api/agent/version/<target>` on every start, fetches or
builds the matching agent into a temporary work directory (no persistent
binary cache), verifies `--version`, runs it with `MANAGEZ_AGENT_LAUNCHER=1`,
and cleans up. It handles exit code 75 by looping and refetching.

When a connected agent sees a different `server_version` in the `connected`
message — or receives an `update_agent` message from the dashboard — it updates
itself automatically:

- launcher-managed persistent agents exit with code 75 so the launcher
  refetches the matching version;
- transient and directly launched agents download the matching release or
  build from `/api/agent/source.zip`, replace their executable when persistent,
  and re-exec with their current config (transient config is passed in memory).

Outdated non-transient machines show an **update available** badge and an
**Update agent** button.

## Connection protocol

The agent opens an outbound WebSocket to:

```text
/api/agent/connect/{agent_id}
```

authenticating with the `x-managez-agent-token` header (the machine API key) or
`Authorization: Bearer`. Messages are JSON objects tagged with `type`:

- Agent → server: `heartbeat` (protocol version, uptime, CPU/memory/disk
  metrics, optional virtualization and host info), `terminal_output`,
  `terminal_closed`, `vnc_output`, `vnc_closed`, `action_result`,
  `virtualization_action_result`.
- Server → agent: `connected` (protocol version, heartbeat interval, server
  version), `heartbeat_ack`, `terminal_open/input/resize/close`,
  `vnc_open/input/close`, `action`, `virtualization_action`, `update_agent`,
  `error`.

`AGENT_PROTOCOL_VERSION` is currently `1`; default heartbeat interval is 15
seconds.

## Host details

Once per connection the agent collects host information and includes it in
heartbeats:

- OS name/version and kernel version;
- machine model;
- CPU model and physical/logical core counts;
- memory total, type and speed (DMI on Linux, `system_profiler` on macOS);
- physical storage devices, models, sizes, mount points and filesystems.

The server sanitizes and stores this as `agents.host_info` for the Machine
details card.

## Console and VNC

The agent runs a PTY shell for terminal sessions and can tunnel raw RFB bytes
to a local VNC server. It can auto-provision VNC on supported systems:

- **macOS** — enables Screen Sharing via launchd (`com.apple.screensharing`)
  without force-kickstarting it, and sets `VNCAlwaysStartOnConsole` so remote
  sessions attach to the console session. Requires root.
- **Linux** — can install/start `x11vnc` with `Xvfb` on a loopback display when
  running as root and the VNC target is loopback.
- **Windows** — can start an installed TightVNC/UltraVNC service if present.

Remote targets and non-root installs cannot auto-provision and return a clear
reason to the browser.

## Configuration

`AgentConfig` fields include:

- `server_url`
- `agent_id`
- `agent_token`
- `heartbeat_interval_seconds` (default 15, minimum applied at runtime 5)
- `vnc_target` (default `127.0.0.1:5900`)
- `vnc_auto` (default `true`)
- `vnc_password` (optional)

The config path can be overridden by `--config` or `MANAGEZ_AGENT_CONFIG`
(default `/etc/managez/agent.json`).
