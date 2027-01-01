# lbirkert.com/managez

![lbirkert.com/managez logo](assets/logo.svg)

**lbirkert.com/managez** is a self-hosted control plane for managing machines, Docker
containers and Proxmox VE workloads from one browser dashboard. It is designed
around a small outbound agent: hosts connect to the server, so no inbound
firewall ports or NAT forwarding are required.

The project takes inspiration from [Cockpit](https://cockpit-project.org/) for
day-to-day host management, [OpenRPort](https://github.com/openrport/openrport)
for the outbound-agent architecture, and
[cfcenter](https://github.com/PyKestrel/cfcenter) for its Proxmox-oriented
resource view.

## What it does

- **Live monitoring** — CPU, memory and disk usage per machine, with colored
  history charts and absolute + percentage values.
- **Machine control** — shutdown and reboot for hosts; start, stop and restart
  for virtual workloads.
- **Console and VNC** — an embedded terminal and an official noVNC session
  directly inside the machine page.
- **Flat machine model** — standalone hosts, Docker containers and Proxmox
  VMs/LXCs are all machines. Each one has its own page, avatar, metrics and
  lifecycle actions.
- **Automatic discovery** — invite a host and its agent detects Docker or
  Proxmox VE automatically, then reports its provider details and children.
- **Multi-user projects** — projects and shared projects with dismiss/restore,
  invitations, roles, firewall-style per-user permission rules, optional guest
  access, and audit events.
- **Strong authentication** — Argon2id passwords, TOTP two-factor
  authentication with downloadable recovery codes, passkeys/WebAuthn and
  revocable sessions.
- **Self-updating agents** — agents compare their build version with the
  server and update themselves on reconnect, with no persistent build cache.
- **Single-binary-friendly deployment** — the Rust server can serve the static
  SvelteKit frontend via `WEB_DIR`; Docker Compose, Linux and Windows installers
  are provided.

## Documentation map

- [Architecture](architecture.md) explains the server, agent, web app and
  database and how they fit together.
- [Machines & virtualization](machines.md) covers the flat machine model,
  machine API keys, Docker and Proxmox discovery.
- [Agent](agent.md) describes enrollment, heartbeat protocol, install modes and
  automatic updates.
- [Console & VNC](console.md) explains the WebSocket tunnels and VNC
  provisioning.
- [Security & authentication](security.md) details sessions, 2FA, passkeys,
  RBAC and security boundaries.
- [Deployment](deployment.md) covers Docker, release installers and GitHub
  Pages.
- [Development](development.md) describes the workspace, `just` recipes and
  tests.
- [API reference](api.md) links to the interactive Scalar documentation
  generated from the OpenAPI specification.

## Status

lbirkert.com/managez is under active development. The core agent, machine, Docker, Proxmox
VE, console/VNC, authentication and deployment flows are implemented; the API
may still change between releases.
