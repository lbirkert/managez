# managez

![managez logo](assets/logo.svg)

**managez** is a self-hosted control panel for managing standalone servers, Docker hosts and Proxmox VE from one browser. Each managed host runs a small agent that connects out to the server, so you do not need inbound firewall ports, NAT forwarding or SSH access for day-to-day management.

## What you can do

- **Monitor machines** — live CPU, memory and disk usage with history charts.
- **Control workloads** — start, stop and restart containers and VMs; shut down or reboot hosts.
- **Open a console** — terminal, VNC, and a browser-side VS Code-style file editor.
- **Manage Docker** — create, edit, start, stop and inspect containers and their logs.
- **Manage Proxmox VE** — see QEMU VMs and LXC containers, control them, open their consoles and browse LXC files.
- **Share projects** — invite users, configure role defaults and per-user allow/deny permission rules, or enable read-only guest access.
- **Stay secure** — two-factor authentication, passkeys, email verification, password reset and revocable sessions.
- **Keep things updated** — agents update themselves and the server can be updated from the web UI.

New here? Start with [Quick start](quickstart.md). For all feature documentation use the navigation, and see [FAQ](faq.md) for common questions.

## Feature guides

- [Machines & monitoring](machines.md) — the machine list, details, metrics, network information and actions.
- [Docker containers](docker.md) — discovery, creating and editing containers, logs and ports.
- [Proxmox VE](proxmox.md) — VMs, LXC containers, consoles and limitations.
- [Console, VNC & Files](console.md) — remote terminals, VNC sessions and the file workbench.
- [Projects & permissions](permissions.md) — roles, firewall-style rules, guest access and shared projects.
- [Security & authentication](security.md) — account security, 2FA, passkeys and machine keys.
- [Server configuration & updates](configuration.md) — the `/config` dashboard, mail and server updates.

## Advanced documentation

- [Architecture](architecture.md)
- [Agent](agent.md)
- [Deployment](deployment.md)
- [Development](development.md)
- [API reference](api.md)
