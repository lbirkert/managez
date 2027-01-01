# Machines & virtualization

## Adding a machine

1. Open a project and go to **Machines**.
2. Click **Add machine**. The server creates a machine row with a unique
   display name and a persistent per-machine API key, then opens the machine
   page.
3. Click **Install Agent**. The popup shows:
   - the machine API key (with copy and **Regenerate** actions);
   - a target picker (`Unix` or `Windows`);
   - a run-mode picker;
   - the ready-to-run install command;
   - uninstall instructions for persistent modes.

The API key belongs to the machine, not to the install command. Reinstalling
with the same key keeps the machine row, display name, avatar, metrics history
and provider data. Regenerating the key invalidates the old one and disconnects
the current agent immediately.

## Install modes

| Mode | Platform setup | Files | Use case |
| --- | --- | --- | --- |
| `system` | Linux systemd system unit or macOS LaunchDaemon | `/usr/local/bin`, `/etc/managez/agent.json` | Permanent host agent running as root |
| `user` | Linux user systemd unit or macOS LaunchAgent | `~/.local/bin`, XDG config | Permanent agent as a non-root user |
| `transient` | Direct foreground process | None (config in memory only) | Temporary connection/test; removed after disconnect |
| `transient-root` | Direct foreground process with root privileges | None | Temporary agent that can provision VNC/system facilities |

Persistent and manually created machines survive disconnect. Pure transient
machines are cleaned up after the connection closes (with a short grace period
for self-update reconnects).

## Virtualization discovery

Once connected, the agent automatically detects all virtualization providers available on the host in parallel — Docker, Proxmox VE, or both together. Each resource is associated with its own provider (`container` → Docker, `lxc`/`vm` → Proxmox VE), and the UI shows every detected provider badge and provider section rather than restricting a host to one provider:

### Docker

The agent checks `DOCKER_HOST` and common local sockets:

- Docker Desktop / Linux default `/var/run/docker.sock`;
- Docker Desktop rootless and user sockets under `$HOME/.docker/run` and
  `$HOME/.docker/desktop`;
- Colima, OrbStack, Rancher Desktop and user socket paths;
- `$XDG_RUNTIME_DIR/docker.sock`.

It queries the Docker Engine API for `/version`, `/info`, `/containers/json`,
stats and image details, then reports the provider as `docker` with containers
as virtual resources. Start/stop/restart are sent back to the agent, which
calls the Docker Engine API. On Docker hosts the machine page can create a
container from a remote application catalog or custom image with bind mounts,
ports, environment variables and command arguments. Creation leaves the
container stopped so it can be started with the machine's **Start** button; the
**Edit** action updates the configuration by recreating the container while
preserving its machine ID and display name. Containers can be removed from
their machine page.

### Proxmox VE

When `/etc/pve` and `pvesh` are present, the agent reports the provider as
`proxmox`. It queries cluster resources and node status and reports QEMU VMs
and LXC containers as virtual resources. Actions call the corresponding
Proxmox status API. LXC containers get a terminal console, and both QEMU VMs
and LXC containers get VNC through a temporary Proxmox `vncproxy` inside
their machine page. QEMU VMs intentionally have no host terminal or file
access: the agent does not run a guest shell inside the VM, and file access
would require the QEMU guest agent and explicit guest credentials. Add the
Proxmox QEMU VM itself as a managed machine (install the managez agent inside
it) if you need terminal or **Files** access to its filesystem.

Host machine pages also report a **Network** card listing network devices and
listening host services, plus services published by running Docker containers.
Docker container pages show their own published port mappings.

The legacy `providers` API endpoints remain for direct provider connections,
but the primary Docker/Proxmox experience is agent-driven.

## Machine list and sidebar

The Machines tab shows one flat list of machines. Each row displays:

- machine avatar and name;
- online/offline or resource state badge;
- provider badge where applicable;
- hostname/OS/architecture/agent version for hosts, or provider resource
  details for workloads;
- last seen and uptime;
- CPU, memory and disk usage bars.

Disk metrics ignore pseudo/virtual filesystems (overlayfs, tmpfs, cgroups,
fuse.lxcfs and similar) and deduplicate bind mounts by device, so container
hosts report real storage capacity rather than inflated mount totals.

When a host agent goes offline, its container/VM children are marked offline in
the API and shown as unavailable in the sidebar until the host reconnects.

Clicking a row opens the machine page. The sidebar always shows the project's
machines, with the same active/selection styling as other sidebar entries.
Hosts show their status dot; in the collapsed icon rail, machine avatars remain
visible.

## Machine page

Host and resource pages share the same layout and behaviour:

- Inline auto-saving display-name field (display name only for resources).
- State badges, provider badge and update-available badge.
- **Start / Stop / Restart** for resources; **Reboot / Shutdown** for hosts.
- **Update agent** when the server build differs from the host agent build.
- Resource history charts for CPU, memory and disk (60 minutes by default,
  colored line charts with average/peak and absolute + percentage values).
- A compact `Property: Value` Machine details card with a **Copy** button.
  It includes exact OS, kernel, machine model, CPU model/cores, memory type
  and speed, storage devices, provider info, machine ID and timestamps.
- An embedded console panel at the bottom with **VNC**, **Console**, and
  **Files** buttons. The console scales with the viewport while preserving the
  remote aspect ratio; Files opens a browser-side VS Code workbench
  (`monaco-vscode-api`) rooted at `/` for the host or a running Docker or
  Proxmox LXC container, with all editing kept in the browser.
- **Edit** on Docker container pages for bind mounts, ports, environment
  variables and command arguments.

For Docker/Proxmox workloads, the provider menu shows provider version and
details such as cluster/node/API info. Virtualization details sit below the
Machine details card.

## Metrics

The agent records point-in-time CPU, memory and disk metrics in each
heartbeat. Samples are stored in `agent_metrics` for hosts and in
`agent_resource_metrics` for virtualization resources. The detail page polls
`/metrics?minutes=60` every 10 seconds. On macOS, internal APFS mounts under
`/System/Volumes` are excluded so disk totals match physical capacity.

## Flat resource pages

Each resource has its own snowflake machine ID and URL:

```text
/projects/<project-id>/machines/<machine-snowflake>
```

The page resolves the ID as either a host agent or a resource. Resource pages
support rename, avatar upload/regeneration, start/stop/restart, metrics history
an embedded console where supported (Docker containers via `docker exec`,
Proxmox LXC via `pct enter`), and a **Files** browser for hosts, running
Docker containers, and running Proxmox LXC containers.
