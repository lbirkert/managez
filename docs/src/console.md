# Console, VNC & Files

Open any machine and use the panel at the bottom of the page to launch **Console**, **VNC** or **Files**. Buttons are shown only when the machine type and your permissions allow it.

## Console terminal

The Console button opens an embedded terminal in the browser, backed by a shell on the machine:

- **Host machines** — a PTY shell on the host.
- **Docker containers** — `docker exec` inside the container.
- **Proxmox LXC containers** — `pct enter` into the container.

Proxmox QEMU VMs do not have a host terminal; use VNC instead or install an agent inside the guest.

Terminal sessions use a Nerd Font fallback so shell glyphs and prompts render correctly. Resize the browser window and the terminal resizes with it. Closing the panel ends the session. Opening a console requires the `console.access` permission.

## VNC

The VNC button embeds the official noVNC interface and connects to:

- A VNC server reachable from the host agent (default `127.0.0.1:5900`) for host machines.
- A temporary Proxmox VNC proxy for Proxmox QEMU VMs and LXC containers.

For hosts, the agent can auto-provision a local VNC server when running as root: `x11vnc` with `Xvfb` on Linux, or macOS Screen Sharing. If the agent runs as a normal user, start or enable VNC yourself. noVNC prompts for credentials when the remote VNC server asks for them (macOS Screen Sharing usually needs the host username and password).

VNC in the panel has controls for scaling, view-only mode, clipboard and **Show local cursor**.

### Troubleshooting VNC

- If the connection closes with a reason like `connection refused`, make sure a VNC server is listening on the configured `vnc_target` and that the agent can reach it.
- On macOS, Screen Sharing must be enabled and the agent should run as root for automatic provisioning. If frames are black, check Screen Recording permission for Screen Sharing/the agent in System Settings.
- On Linux, automatic provisioning requires root and a loopback VNC target.

## Files

The Files button opens a full VS Code-style workbench directly in the browser, built on `monaco-vscode-api`. No server-side editor process is started; the server and agent only handle file operations.

The workbench is rooted at `/` and works on:

- the host filesystem for host machines;
- the container filesystem for Docker containers;
- the container filesystem for Proxmox LXC containers.

You can browse folders, open and edit files with syntax highlighting, save with Ctrl/Cmd+S, create files and folders, rename, delete, and copy/cut/paste files using the workbench clipboard. Deleting the filesystem root and copying a path into itself are rejected.

Permissions:

- `files.read` — browse and open files.
- `files.write` — create, edit, move, copy and delete.

For Docker and LXC containers, the container must be running. Files is not available for Proxmox QEMU VMs; install an agent inside the VM if you need file access there.
