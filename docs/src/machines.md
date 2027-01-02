# Machines & monitoring

A **machine** in managez is either a host running the managez agent, a Docker container, a Proxmox QEMU VM or a Proxmox LXC container. All of them appear in one flat list and each has its own page.

## Adding a machine

1. Open a project and go to **Machines**.
2. Click **Add machine**. managez creates a machine entry with a display name and a persistent per-machine API key, then opens its page.
3. Click **Install Agent**. Choose Unix or Windows and a run mode, then copy the command to the host.

The machine API key belongs to the machine. Reinstalling with the same key keeps the display name, avatar, metrics history and configuration. **Regenerate** on the machine's install popup invalidates the old key and disconnects the current agent immediately.

### Install modes

| Mode | Platform setup | Files | Use case |
| --- | --- | --- | --- |
| `system` | Linux systemd unit or macOS LaunchDaemon | `/usr/local/bin`, `/etc/managez/agent.json` | Permanent host agent, full system access |
| `user` | Linux user systemd unit or macOS LaunchAgent | `~/.local/bin`, user config directory | Permanent agent without root |
| `transient` | Foreground process | None (in-memory config) | Quick test; removed after disconnect |
| `transient-root` | Foreground process with root privileges | None | Temporary agent that can provision VNC |

Persistent installations survive disconnects and reboots. Transient machines are removed shortly after the connection closes (with a short grace period to allow self-update reconnects).

## Machine list and sidebar

The Machines page shows one row per machine: avatar and name, online/offline or workload state, provider badge, hostname/OS or provider details, last seen, uptime and CPU/memory/disk usage.

A project's machines also appear in the sidebar for quick navigation. When a host agent goes offline, its containers and VMs are marked offline in the API and shown as unavailable until the host reconnects.

## Machine page

Every machine page provides:

- **Inline name editing** — click the title to rename (display name only for resources).
- **State and provider badges**, plus an **Update available** badge when an agent is behind the server.
- **Actions** — Start / Stop / Restart for containers and VMs, or Reboot / Shutdown for hosts.
- **Usage overview** — current CPU, memory and disk usage. CPU is summed across cores, for example `250% / 4 Cores`.
- **History charts** — CPU, memory and disk history (last 60 minutes by default) with average and peak values.
- **Machine details** — a compact two-column property list with a Copy button: OS, kernel, model, CPU model/cores, memory type and speed, storage devices, virtualization provider details, network interfaces, network services and machine ID/timestamps.
- **Console panel** — VNC, Console and Files buttons at the bottom of the page.

### Network details

Host machines list network devices (name, MAC address, IP addresses and MTU) and listening network services. Services running in child Docker containers are included with their published host port mappings and container targets. Docker container pages show their published port mappings.

### Metrics and disk accounting

Agents report CPU, memory and disk metrics with every heartbeat. History is kept per host and per resource. Disk totals ignore virtual and pseudo filesystems such as overlay, tmpfs, cgroups and `fuse.lxcfs`, and bind mounts are deduplicated by device, so hosts show real storage capacity rather than multiplied mount totals.

## Agent updates

When the server version differs from an agent's version, the machine shows **Update available**. Click **Update agent** (or wait for the agent's automatic update check) and the agent downloads/builds the matching binary and restarts into it. While updating, the old agent stays online so the machine does not flap offline and consoles remain usable; the page shows an **Updating** indicator until the new version connects.

## Virtualization

Docker and Proxmox workloads are managed on child machine pages:

- [Docker containers](docker.md)
- [Proxmox VE](proxmox.md)

Hosts can expose both Docker and Proxmox at the same time; provider badges and sections are shown for every detected provider.
