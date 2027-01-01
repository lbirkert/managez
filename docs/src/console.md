# Console & VNC

Console and VNC are embedded at the bottom of each machine page. The panel
starts as a black idle area with **VNC** and **Console** buttons, and expands
to fill the viewport height while preserving the remote aspect ratio. A close
button is overlaid in the corner while a session is active.

## Terminal

The terminal uses xterm.js with the FitAddon. The browser opens a WebSocket:

```text
/api/projects/{project_id}/agents/{agent_id}/terminal?cols=120&rows=32
```

For Docker/Proxmox resources:

```text
/api/projects/{project_id}/agents/{agent_id}/resources/{resource_id}/terminal
```

The server authorizes `console.access`, verifies the machine belongs to the
project and is online, then asks the agent to open a PTY session. For
resources the agent chooses an appropriate program:

- Docker: `docker exec -it <container> sh -c ...` (passing `DOCKER_HOST` when
  needed);
- Proxmox LXC: `pct enter <vmid>`.

Proxmox QEMU VMs have no terminal; use VNC instead.

Messages are JSON text frames:

```json
{ "type": "input", "data": "ls\n" }
{ "type": "resize", "cols": 120, "rows": 32 }
{ "type": "close" }
```

Server → client:

```json
{ "type": "output", "data": "<base64 bytes>" }
{ "type": "closed", "reason": "..." }
{ "type": "error", "message": "..." }
```

The terminal font uses JetBrains Mono with Symbols Nerd Font as a fallback so
Nerd Font glyphs render. Other UI headings and labels use non-Nerd fonts.

## Files

The same panel has a **Files** button next to VNC and Console. It opens a real
VS Code workbench running entirely in the browser, built on
[`monaco-vscode-api`](https://github.com/CodinGame/monaco-vscode-api). The
workbench is isolated in its own embedded page and uses a custom `managez://`
filesystem provider rooted at `/` for the host or, on a running Docker or
Proxmox LXC container page, for that container's filesystem. All editing runs
in the browser; the server and agent only relay file operations as
base64-encoded payloads through the agent RPC channel, so no code-server or
other server-side editor runtime is needed.

Actions include creating files and folders, editing with syntax highlighting
and Ctrl/Cmd+S saving, renaming, deleting entries, and clipboard-based
copy/move through the workbench. Copying a path into itself and deleting the
filesystem root are rejected.

Access is split between `files.read` (browse and view) and `files.write`
(create, edit, copy, move, delete):

```text
GET  /api/projects/{project_id}/agents/{agent_id}/files?path=/etc
GET  /api/projects/{project_id}/agents/{agent_id}/files/read?path=/etc/hosts
PUT  /api/projects/{project_id}/agents/{agent_id}/files/write
POST /api/projects/{project_id}/agents/{agent_id}/files/create
POST /api/projects/{project_id}/agents/{agent_id}/files/delete
POST /api/projects/{project_id}/agents/{agent_id}/files/transfer
```

Pass `resource_id=<container-id>` (query or JSON body depending on the
endpoint) to target a Docker container or Proxmox LXC container instead of the
host.

## VNC

The VNC panel embeds the official noVNC web UI from vendored static assets
under `/novnc/`. It connects to:

```text
/api/projects/{project_id}/agents/{agent_id}/vnc
/api/projects/{project_id}/agents/{agent_id}/resources/{resource_id}/vnc
```

For host machines the WebSocket carries raw binary RFB frames between the
browser and the agent's local VNC server. Credentials are collected by the
standard noVNC dialog when the remote server requests them (macOS Screen
Sharing commonly needs the host username and password).

For Proxmox QEMU VMs the agent creates a temporary Proxmox VNC proxy with
`pvesh create /nodes/{node}/qemu/{vmid}/vncproxy --websocket 1`, authenticates
to that proxy with its one-time VNC password over a DES challenge, performs a
plain no-auth RFB handshake with the browser, and then relays the framebuffer
stream. Proxmox LXC containers and Docker containers use the terminal console
(and Proxmox LXC containers can also use VNC)
instead.

### macOS notes

- Screen Sharing is socket-activated. The agent enables and bootstraps
  `com.apple.screensharing` but deliberately avoids `launchctl kickstart -k`,
  which can cause ScreenCaptureKit to return black frames because the daemon
  was not spawned in a viewer-connect context.
- `VNCAlwaysStartOnConsole` is set so legacy noVNC clients attach to the
  logged-in console session rather than a fresh login window.
- Auto-provisioning requires root (`system` or `transient-root` mode). If the
  agent runs as a user, start/enable Screen Sharing manually or run the agent
  as root.
- If frames are black, verify Screen Recording permission for the agent /
  Screen Sharing in macOS System Settings.

### Error reporting

When the agent cannot connect to `vnc_target` (default `127.0.0.1:5900`) it
returns a concise reason such as `connection refused`; the server closes the
browser WebSocket with code `1011` and forwards the reason. Common causes:

- no VNC server is listening on the configured host:port;
- macOS Screen Sharing is disabled or the agent is not root;
- `vnc_target` points to the wrong host/port.

The vendored noVNC UI includes a **Show local cursor** setting (in addition to
its standard scaling, view-only and clipboard controls) that toggles whether
the local browser cursor or the remote framebuffer cursor is displayed.
