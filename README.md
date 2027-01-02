# managez

**managez** is a self-hosted dashboard for controlling standalone machines, Docker hosts and Proxmox VE from one browser. A small outbound agent connects each host to the server, so managed machines do not need inbound firewall ports.

## Documentation

- [Documentation](https://lbirkert.com/managez/) — quick start, feature guides and FAQ
- [API reference](https://lbirkert.com/managez/api/) — interactive OpenAPI documentation
- [Development docs](docs/src/development.md) — local setup and architecture notes

## Quick install

### Docker Compose

```bash
cp .env.example .env
docker compose up --build -d
```

Open `http://localhost:3000`, create an account and a project. The API is served on `http://localhost:8080`.

### Linux server

```bash
curl -fsSL https://github.com/lbirkert/managez/releases/latest/download/install-server.sh -o /tmp/managez-install-server.sh && \
  sudo sh /tmp/managez-install-server.sh
```

Pass `--public-url https://managez.example.com` when the server is reachable through a domain name.

### Windows server

Run PowerShell as Administrator:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -Command "& ([scriptblock]::Create((Invoke-RestMethod -UseBasicParsing 'https://github.com/lbirkert/managez/releases/latest/download/install-server.ps1')))" -DatabaseUrl 'postgres://managez:password@localhost:5432/managez'
```

### Connect a machine

1. Open a project in the web UI and go to **Machines**.
2. Click **Add machine**, then **Install Agent**.
3. Copy and run the generated install command on the machine you want to manage. Linux, macOS and Windows are supported.

## Roadmap

- [x] Live CPU, memory and disk monitoring with history charts
- [x] Machine start, stop, restart, shutdown and reboot
- [x] Embedded terminal, VNC and browser-side file editor
- [x] Standalone hosts, Docker containers and Proxmox VE integration
- [x] Network details and Docker port mappings
- [ ] More fine-grained Proxmox VM guest features
- [x] Projects, role rules, per-user permissions and guest access
- [x] Passwords, two-factor authentication, passkeys and sessions
- [x] Agent self-updates and server updates from the web UI
- [x] Docker Compose, Linux and Windows installers

## Acknowledgements

- [Cockpit](https://cockpit-project.org/) for day-to-day host management inspiration.
- [OpenRPort](https://github.com/openrport/openrport) for the outbound-agent architecture.
- [cfcenter](https://github.com/PyKestrel/cfcenter) for the Proxmox-oriented resource view.

## License

MIT — see [LICENSE](LICENSE).
