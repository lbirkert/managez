# Projects & permissions

managez organizes everything into **projects**. A project contains your machines, members, permissions and audit history.

## Projects page

Use **Back to Projects** in the sidebar to open the projects page. From there you can create projects and see projects shared with you.

When another user shares a project with you, it appears in the **Shared with you** area. You can dismiss it once or always; dismissed items can be restored with the **Undismiss** control on the projects page.

Project settings (open by clicking the project avatar/name in the sidebar) provide project details, the inline project name editor, avatar, and deletion.

## Roles

Every project member has a role. The **Owner** role always has full access and cannot be edited. Other roles start from these defaults:

| Feature | Owner | Admin | Operator | Viewer |
| --- | --- | --- | --- | --- |
| Project settings (`project.manage`) | Yes | — | — | — |
| View permission rules (`members.read`) | Yes | Yes | Yes | — |
| Manage members and rules (`members.manage`) | Yes | Yes | — | — |
| View providers (`providers.read`) | Yes | Yes | Yes | Yes |
| Manage providers (`providers.write`) | Yes | Yes | — | — |
| View machines (`agents.read`) | Yes | Yes | Yes | Yes |
| Manage/install/update agents (`agents.manage`) | Yes | Yes | — | — |
| View machine details (`agents.details.read`) | Yes | Yes | Yes | Yes |
| View metrics (`agents.metrics.read`) | Yes | Yes | Yes | Yes |
| View resources (`resources.read`) | Yes | Yes | Yes | Yes |
| View container logs (`resources.logs.read`) | Yes | Yes | Yes | Yes |
| Start/stop/restart/edit/delete resources (`resources.control`) | Yes | Yes | Yes | — |
| Open consoles (`console.access`) | Yes | Yes | Yes | — |
| View files (`files.read`) | Yes | Yes | Yes | Yes |
| Edit files (`files.write`) | Yes | Yes | Yes | — |
| View audit log (`audit.read`) | Yes | Yes | — | — |

## Permission rules

The **Permissions** tab uses a single flat list of allow/deny rules, similar to firewall rules. Rules are layered over the role defaults: explicit deny wins when evaluated, and explicit allow grants access. Rules can target:

- a **specific user** by their email address, for example `alice@example.com`;
- the default guest target `@Guest`;
- a role written as `@admin`, `@operator` or `@viewer`.

The owner role (`@owner`) always has full access (or full access is not restricted by rules), so rules for it are rejected.

To add a rule, type the target, choose **Allow** or **Deny**, choose one of the granular permissions (for example `resources.logs.read` or `files.write`), and click **Add rule**. Rules can be removed individually from the list.

The same tab lets the owner/admin manage member roles and remove members from the project. Invitations are no longer used; add people by sharing the project through the project's member/access flow on supported deployments. Existing memberships are managed in the member list.

### Granular permissions

Permissions cover individual capabilities rather than whole resources:

`project.manage`, `members.read`, `members.manage`, `providers.read`, `providers.write`, `agents.read`, `agents.manage`, `agents.details.read`, `agents.metrics.read`, `resources.read`, `resources.logs.read`, `resources.control`, `console.access`, `files.read`, `files.write`, `audit.read`.

## Guest access

Guest access is a **server setting**, not a permission entry. Enable or disable it in `/config` (**Guest access**). When enabled:

- a **Continue as guest** button appears on the login page;
- visitors share a single read-only-style guest account whose permissions are configured on each project's **Permissions** tab under `@Guest`;
- guest users can only see projects shared with the guest account; they see a profile-free experience and cannot manage credentials, 2FA, passkeys, sessions, avatars or create projects.

The viewer role intentionally does **not** include `members.read`, so guests cannot read permission rules unless you explicitly allow it with a rule for `@Guest`.

### Configuring guest permissions

1. Open `/config` and enable **Guest access**, then save.
2. Open a project → **Permissions**.
3. Add a rule with target `@Guest`, effect `Allow`, and the permission to grant (or `Deny` to remove a default). For a read-only guest, the `viewer` role defaults plus any explicit rule are a good starting point; note that `resources.control`, `console.access`, `files.write`, `members.read` and `members.manage` are off by default for viewers.

## Frontend enforcement

UI controls and pages are hidden when the current user's effective permissions do not allow them, and the server enforces the same permissions on every API route, redacting hidden machine details, metrics, networks, providers and logs. Hiding a UI control is never the only protection.
