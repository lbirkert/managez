# Proxmox VE

When the agent runs on a Proxmox VE host (with `/etc/pve` and `pvesh` available) it discovers the cluster resources and reports QEMU VMs and LXC containers as machines in the project. A host can expose Proxmox and Docker at the same time.

## VMs and containers

Each Proxmox QEMU VM and LXC container gets its own machine page with:

- Provider information (cluster, node, VM ID and Proxmox version) in the machine details.
- State badge (`running`, `stopped`, etc.) and provider badge.
- Start, stop and restart actions using the Proxmox API.
- Metrics and history where reported.
- Rename and avatar controls for the dashboard display.
- Console access as described below.

## Consoles and files

| Resource | Console (terminal) | VNC | Files |
| --- | --- | --- | --- |
| Proxmox QEMU VM | — | Yes | — |
| Proxmox LXC container | Yes (`pct enter`) | Yes | Yes |
| Docker container | Yes (`docker exec`) | — | Yes |
| Host machine | Yes | Yes | Yes |

QEMU VMs support VNC through a temporary Proxmox `vncproxy` that the agent authenticates to and relays to browser noVNC. LXC containers also support VNC and have a terminal and file workbench. Files for LXC use `pct exec`/`pct push`/`pct pull` through the agent; creation, editing, moving, copying and deletion require the appropriate `files.*` permissions.

### Why no terminal or Files for QEMU VMs?

A QEMU VM has no host shell to attach to. A terminal would require a configured serial/console channel inside the guest, and file access would require the QEMU guest agent and guest credentials. managez does not assume either is configured. If you need terminal or file access for a VM, install the managez agent inside the VM and manage it as its own machine.

## Actions and updates

Proxmox actions are sent from the server to the host agent and executed with `pvesh` on the Proxmox node. Proxmox VM/LXC resource state is refreshed with heartbeats. If the Proxmox host agent is offline, its VMs and LXC containers are shown unavailable until it reconnects.

## Requirements

- The agent must run with permission to execute `pvesh` and read `/etc/pve` (the `system` mode is typical).
- The Proxmox host must have `pvesh` available in the agent's `PATH`.
- QEMU VMs require the Proxmox API VNC proxy to be reachable locally on the node; the agent handles the temporary proxy and authentication automatically.
