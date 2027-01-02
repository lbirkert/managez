# Docker containers

When a host agent can reach a Docker daemon, it discovers Docker automatically and reports containers as machines in the project. No separate Docker configuration is needed on typical Linux hosts. On macOS and rootless setups the agent also checks Docker Desktop, Colima, OrbStack, Rancher Desktop and user socket locations.

## Container machines

Each container appears as its own machine with the Docker provider badge. On its page you can:

- Start, stop and restart the container.
- Open a terminal console and a **Files** workbench for its filesystem.
- View CPU, memory, disk and history metrics.
- View container logs (**Logs** card) with a refresh action.
- View published port mappings.
- Rename its dashboard display name and change its avatar.
- **Edit Container** to change its configuration.
- **Remove Container** to delete it.

If the container was stopped when edited, it stays stopped. If it was running, the replacement is started with the new configuration.

## Creating a container

On a Docker host machine page, click **Create Container** in the action toolbar. The popup lets you:

- Pick an application preset from the remote image catalog (for example common self-hosted apps) or enter a custom image reference.
- Set a container name (optional).
- Configure **bind mounts**, for example `rust-dev:/home/dev/rust` or `/host/path:/container/path`.
- Configure **ports**, for example `8080:8080` or `127.0.0.1:8443:443`.
- Add **environment variables**, one `KEY=value` per line.
- Override the **command**.

Create leaves the container stopped. Start it afterwards with the machine's **Start** button.

## Editing a container

Open the container's machine page and click **Edit Container**. The same bind mount, port, environment and command fields are shown, pre-filled from the current container. Saving recreates the container with the new configuration while preserving its managez machine ID, display name and avatar. Changes to image, mounts, ports, environment or command take effect on the next start.

## Files and console

Docker console sessions run an interactive shell inside the container (`docker exec`). Files opens the browser-based VS Code workbench rooted at `/` inside the container. File changes are made through the agent, not through a server-side editor. Reading files requires the `files.read` permission; creating, editing, moving, copying and deleting require `files.write`.

## Logs

The Logs card on a container page shows recent stdout/stderr output from the Docker daemon. Use Refresh to fetch the latest tail. Viewing logs requires the `resources.logs.read` permission.

## Removing containers

**Remove Container** deletes the container via the Docker daemon. You can force-remove a running container from the confirmation dialog.
