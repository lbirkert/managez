# managez-agent

Outbound host agent that connects machines to managez and provides metrics, controls, consoles, files, virtualization resources and self-updates.

- `src/main.rs` — CLI, enrollment and startup; `connection.rs` — WebSocket loop and message dispatch
- `src/config.rs` — configuration and persistent state
- `src/metrics.rs` — CPU, memory and disk sampling
- `src/hostinfo.rs` — hardware/OS inventory; `hostinfo/network.rs` — network devices and listening services
- `src/power.rs` — shutdown and reboot
- `src/terminal.rs` — shell terminal sessions
- `src/vnc.rs` — VNC tunnels; `rfb_proxy.rs` — Proxmox VNC auth proxy; `vnc_provision.rs` — local VNC setup
- `src/virtualization/` — resource manager, detection, Docker, and Proxmox modules
- `src/update.rs` — binary download/source build and restart
