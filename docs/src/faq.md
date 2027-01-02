# FAQ

## Do I need inbound firewall ports on managed machines?

No. The agent opens an outbound WebSocket to the managez server. Only the browser needs to reach the server. SSH is useful only for the initial install or to restart an agent that failed to start.

## Which operating systems are supported?

The server runs on Linux and Windows (native installers) or in Docker. Agent installers are available for Unix-like systems (Linux, macOS, BSD) and Windows, with system/user/transient modes.

## Why is my Proxmox QEMU VM missing Console or Files?

Proxmox QEMU VMs support VNC and start/stop/restart. A guest terminal needs a working console channel inside the guest, and file access needs the QEMU guest agent plus credentials. Neither is set up automatically. If you need terminal or file access for a VM, install the managez agent inside that VM and manage it as a machine.

Proxmox LXC containers support terminal, VNC and **Files**. Docker containers support terminal, logs and **Files**.

## Why does a machine show as unavailable or offline?

A host is online while its agent is connected. When a host goes offline its containers, VMs and LXC containers are marked offline as well and shown as unavailable in the sidebar until the host reconnects. Check the service status on the host (`managez-agent`) and confirm it can reach the server URL.

## Why do disk and memory numbers differ from other tools?

Disk totals ignore pseudo and virtual filesystems (overlay, tmpfs, cgroups and similar) and deduplicate bind mounts, so container hosts report real storage capacity. Memory aggregates on the project overview count the host only, not its containers, to avoid counting the same RAM twice.

## Why is the CPU figure above 100%?

CPU usage is summed across cores. For example, 250% on a 4-core host means the machine is using 2.5 cores' worth of CPU; the maximum is 400%. The same cores are shown in the machine details.

## How do I update the server?

If managez was installed with the Linux installer, open `/config` (using a one-time code from `/opt/managez/managez-server config-otp`) and use **Server update** to choose the latest stable release, nightly build, or a specific release tag. The server restarts automatically. Agents reconnect and update themselves to match.

## How do I enable mail and password reset?

Open `/config` and configure the SMTP server, sender and public URL. When mail is enabled you can require email verification for new accounts and users can reset forgotten passwords.

## How do I enable guest access?

Guest access is a server setting, not a permission rule. Enable **Guest access** in `/config`, then configure the guest account's permissions on the project's **Permissions** tab. Guests can only see projects shared with them and can be restricted to read-only access.

## How do I configure permissions?

Roles provide defaults (`owner`, `admin`, `operator`, `viewer`). On the **Permissions** tab you can also add allow/deny rules for a specific user, `@Guest`, or a role. See [Projects & permissions](permissions.md).

## Why can't a guest open the Permissions tab?

Guests only see what their rules allow. The viewer default does not include reading permission rules; add the appropriate rule only if a guest should be able to view them.

## What happens if I regenerate a machine's API key?

The previous key stops working immediately and the connected agent is disconnected. Run the install command again with the new key to reconnect the same machine; its display name, avatar, metrics history and settings are preserved.

## Can two servers manage the same host?

Each agent installation points at one server and uses that server's machine API key. Use separate installations/configurations for different servers.

## Where is data stored?

All application data is in PostgreSQL (users, projects, machines, metrics history, audit log and settings). The server keeps no persistent local state beyond its configuration file; agents keep a small config file in persistent modes.
