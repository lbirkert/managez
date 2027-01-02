<script lang="ts">
	import { page } from '$app/state';
	import Avatar from '#lib/Avatar.svelte';
	import PermissionRules from '#lib/PermissionRules.svelte';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import {
		PERMISSION_OPTIONS,
		api,
		hasPermission,
		loadMe,
		responseError,
		session,
		type PermissionRule
	} from '#lib/state.svelte.js';

	type Member = {
		user_id: string;
		email: string;
		display_name: string;
		avatar_url?: string;
		role: string;
		role_ids: string[];
		is_guest: boolean;
		permission_rules: PermissionRule[];
		permissions: string[];
		created_at: string;
	};

	type RoleInfo = {
		id: string;
		name: string;
		position: number;
		permissions: string[];
		rules: PermissionRule[];
		owner: boolean;
		member: boolean;
	};

	type Selection = { kind: 'role'; id: string } | { kind: 'user'; id: string };

	const projectId = $derived(page.params.projectId ?? '');
	const project = $derived(
		session.me?.projects.find((item) => item.project_id === projectId) ?? null
	);
	const canRead = $derived(hasPermission(project, 'members.read'));
	const canManage = $derived(hasPermission(project, 'members.manage'));

	let members = $state<Member[]>([]);
	let roles = $state<RoleInfo[]>([]);
	let loading = $state(false);
	let loadError = $state('');
	let actionError = $state('');
	let busy = $state(false);

	let selected = $state<Selection | null>(null);
	let newRoleName = $state('');
	let roleNameDraft = $state('');

	let loadedProjectId = '';

	const customRoles = $derived(
		roles.filter((role) => !role.owner && !role.member)
	);
	const sortedMembers = $derived(
		[...members].sort((a, b) => {
			if (a.display_name !== b.display_name) {
				return (a.display_name || a.email).localeCompare(b.display_name || b.email);
			}
			return a.email.localeCompare(b.email);
		})
	);
	const selectedRole = $derived(
		selected?.kind === 'role' ? roles.find((role) => role.id === selected?.id) ?? null : null
	);
	const selectedMember = $derived(
		selected?.kind === 'user' ? members.find((m) => m.user_id === selected?.id) ?? null : null
	);
	const allAllowRules = $derived(
		PERMISSION_OPTIONS.map((option) => ({
			permission: option.value,
			effect: 'allow' as const
		}))
	);

	$effect(() => {
		if (!session.me || !projectId) return;
		if (loadedProjectId === projectId) return;
		loadedProjectId = projectId;
		selected = null;
		if (!canRead) {
			members = [];
			roles = [];
			return;
		}
		void loadAll();
	});

	$effect(() => {
		if (selected?.kind === 'role') {
			roleNameDraft = selectedRole?.name ?? '';
		}
	});

	function chooseFallback() {
		if (selected && (selectedRole || selectedMember)) return;
		const memberRole = roles.find((role) => role.member);
		const custom = customRoles[0];
		if (custom) selected = { kind: 'role', id: custom.id };
		else if (memberRole) selected = { kind: 'role', id: memberRole.id };
		else if (roles[0]) selected = { kind: 'role', id: roles[0].id };
	}

	async function loadAll(silent = false) {
		if (!projectId || !canRead) return;
		if (!silent) loading = true;
		loadError = '';
		try {
			const [membersRes, rolesRes] = await Promise.all([
				api(`/api/projects/${projectId}/members`),
				api(`/api/projects/${projectId}/roles`)
			]);
			if (!membersRes.ok) {
				loadError = await responseError(membersRes, 'Failed to load members');
				return;
			}
			if (!rolesRes.ok) {
				loadError = await responseError(rolesRes, 'Failed to load roles');
				return;
			}
			const membersPayload = (await membersRes.json()) as { members: Member[] };
			const rolesPayload = (await rolesRes.json()) as { roles: RoleInfo[] };
			members = membersPayload.members;
			roles = rolesPayload.roles;
			chooseFallback();
			if (selected?.kind === 'role') {
				roleNameDraft = roles.find((role) => role.id === selected?.id)?.name ?? '';
			}
		} catch {
			loadError = 'API unreachable';
		} finally {
			if (!silent) loading = false;
		}
	}

	async function createRole() {
		const name = newRoleName.trim();
		if (!name || busy || !projectId) return;
		busy = true;
		actionError = '';
		try {
			const res = await api(`/api/projects/${projectId}/roles`, {
				method: 'POST',
				body: JSON.stringify({ name })
			});
			if (!res.ok) {
				actionError = await responseError(res, 'Could not create role');
				return;
			}
			const payload = (await res.json()) as { role: RoleInfo };
			newRoleName = '';
			selected = { kind: 'role', id: payload.role.id };
			await loadAll(true);
		} catch {
			actionError = 'API unreachable';
		} finally {
			busy = false;
		}
	}

	async function renameRole(role: RoleInfo) {
		const name = roleNameDraft.trim();
		if (!name || name === role.name || busy || !projectId) return;
		busy = true;
		actionError = '';
		try {
			const res = await api(`/api/projects/${projectId}/roles/${role.id}`, {
				method: 'PATCH',
				body: JSON.stringify({ name })
			});
			if (!res.ok) {
				actionError = await responseError(res, 'Could not rename role');
				return;
			}
			await Promise.all([loadAll(true), loadMe(true)]);
		} catch {
			actionError = 'API unreachable';
		} finally {
			busy = false;
		}
	}

	async function deleteRole(role: RoleInfo) {
		if (!projectId || busy) return;
		const confirmed = await confirmAction({
			title: 'Delete role',
			message: `Delete @${role.name}? Members with this role will lose its permissions.`,
			confirmLabel: 'Delete role',
			danger: true
		});
		if (!confirmed) return;
		busy = true;
		actionError = '';
		try {
			const res = await api(`/api/projects/${projectId}/roles/${role.id}`, {
				method: 'DELETE'
			});
			if (!res.ok && res.status !== 204) {
				actionError = await responseError(res, 'Could not delete role');
				return;
			}
			selected = null;
			await Promise.all([loadAll(true), loadMe(true)]);
		} catch {
			actionError = 'API unreachable';
		} finally {
			busy = false;
		}
	}

	async function moveRole(role: RoleInfo, direction: -1 | 1) {
		if (!projectId || busy) return;
		const order = customRoles.map((item) => item.id);
		const index = order.indexOf(role.id);
		const nextIndex = index + direction;
		if (index < 0 || nextIndex < 0 || nextIndex >= order.length) return;
		[order[index], order[nextIndex]] = [order[nextIndex], order[index]];
		busy = true;
		actionError = '';
		try {
			const res = await api(`/api/projects/${projectId}/roles/order`, {
				method: 'PATCH',
				body: JSON.stringify({ role_ids: order })
			});
			if (!res.ok) {
				actionError = await responseError(res, 'Could not reorder roles');
				return;
			}
			const payload = (await res.json()) as { roles: RoleInfo[] };
			roles = payload.roles;
			await loadMe(true);
		} catch {
			actionError = 'API unreachable';
		} finally {
			busy = false;
		}
	}

	async function saveRoleRules(role: RoleInfo, rules: PermissionRule[]) {
		if (!projectId) return 'Project unavailable';
		try {
			const res = await api(`/api/projects/${projectId}/roles/${role.id}`, {
				method: 'PATCH',
				body: JSON.stringify({ rules })
			});
			if (!res.ok) return await responseError(res, 'Could not save role permissions');
			await Promise.all([loadAll(true), loadMe(true)]);
			return null;
		} catch {
			return 'API unreachable';
		}
	}

	async function saveMemberRules(member: Member, rules: PermissionRule[]) {
		if (!projectId) return 'Project unavailable';
		try {
			const res = await api(`/api/projects/${projectId}/members/${member.user_id}/permissions`, {
				method: 'PATCH',
				body: JSON.stringify({ rules })
			});
			if (!res.ok) return await responseError(res, 'Could not save member permissions');
			await Promise.all([loadAll(true), loadMe(true)]);
			return null;
		} catch {
			return 'API unreachable';
		}
	}

	async function readonlySave() {
		return null;
	}
</script>

{#if !project}
	<div class="card empty">
		<h3>Project unavailable</h3>
		<p class="muted">Browse your projects first.</p>
		<a class="btn" href="/projects">Back to projects</a>
	</div>
{:else if !canRead}
	<div class="card empty">
		<h3>Permission required</h3>
		<p class="muted">You need the Read permissions permission to view roles and permissions.</p>
		<a class="btn" href="/projects">Back to projects</a>
	</div>
{:else}
	<section class="section-head">
		<div>
			<h2>Permissions</h2>
			<p class="muted">
				Choose a role or member, then set each permission to Deny, Allow or None. Higher
				roles override lower roles.
			</p>
		</div>
	</section>

	{#if loadError}
		<p class="error">{loadError}</p>
	{/if}
	{#if actionError}
		<p class="error">{actionError}</p>
	{/if}

	<div class="permissions-layout">
		<aside class="card permissions-sidebar">
			<div class="permissions-sidebar-head">
				<h3>Roles</h3>
				{#if canManage}
					<form class="role-create-form" onsubmit={(event) => { event.preventDefault(); void createRole(); }}>
						<input
							type="text"
							placeholder="new-role"
							bind:value={newRoleName}
							aria-label="New role name"
						/>
						<button type="submit" class="secondary small-btn" disabled={busy || !newRoleName.trim()}>
							Add
						</button>
					</form>
				{/if}
			</div>

			{#if loading && roles.length === 0}
				<p class="muted small">Loading…</p>
			{:else}
				<div class="entity-list">
					{#each roles as role (role.id)}
						<div class="entity-list-item role-entity-item">
							<button
								type="button"
								class={`entity-list-button${selected?.kind === 'role' && selected.id === role.id ? ' active' : ''}`}
								onclick={() => (selected = { kind: 'role', id: role.id })}
							>
								<span class="role-at">@</span>
								<span class="entity-list-name">{role.name}</span>
								{#if role.owner}
									<span class="badge">fixed</span>
								{:else if role.member}
									<span class="badge">default</span>
								{/if}
							</button>
							{#if canManage && !role.owner && !role.member}
								<div class="role-order-actions">
									<button
										type="button"
										class="secondary tiny-btn"
										title="Move role up"
										disabled={busy || customRoles[0]?.id === role.id}
										onclick={() => moveRole(role, -1)}
									>
										↑
									</button>
									<button
										type="button"
										class="secondary tiny-btn"
										title="Move role down"
										disabled={busy || customRoles[customRoles.length - 1]?.id === role.id}
										onclick={() => moveRole(role, 1)}
									>
										↓
									</button>
								</div>
							{/if}
						</div>
					{/each}
				</div>

				<div class="permissions-sidebar-head members-head">
					<h3>Members</h3>
				</div>
				<div class="entity-list">
					{#each sortedMembers as member (member.user_id)}
						<button
							type="button"
							class={`entity-list-button entity-member-button${selected?.kind === 'user' && selected.id === member.user_id ? ' active' : ''}`}
							onclick={() => (selected = { kind: 'user', id: member.user_id })}
						>
							<Avatar
								name={member.display_name || member.email}
								url={member.avatar_url}
								size={22}
							/>
							<span class="entity-list-member-text">
								<span class="entity-list-name">{member.display_name || member.email}</span>
								<span class="muted tiny-text">
									{member.is_guest ? 'Guest' : member.email}
								</span>
							</span>
						</button>
					{/each}
				</div>
			{/if}
		</aside>

		<section class="card permissions-main">
			{#if selectedRole}
				<div class="permissions-main-head">
					<div>
						<h3>@{selectedRole.name}</h3>
						<p class="muted small">
							{#if selectedRole.owner}
								Project owners always have every permission. This role cannot be modified.
							{:else if selectedRole.member}
								Default role for every member. These permissions apply before assigned roles.
							{:else}
								Custom role. Position {selectedRole.position} in the precedence order.
							{/if}
						</p>
					</div>
					{#if canManage && !selectedRole.owner && !selectedRole.member}
						<div class="role-edit-actions">
							<input
								type="text"
								aria-label="Role name"
								bind:value={roleNameDraft}
								onkeydown={(event) => {
									if (event.key === 'Enter') {
										event.preventDefault();
										void renameRole(selectedRole);
									}
								}}
							/>
							<button
								type="button"
								class="secondary small-btn"
								disabled={busy || !roleNameDraft.trim() || roleNameDraft.trim() === selectedRole.name}
								onclick={() => renameRole(selectedRole)}
							>
								Rename
							</button>
							<button
								type="button"
								class="danger small-btn"
								disabled={busy}
								onclick={() => deleteRole(selectedRole)}
							>
								Delete
							</button>
						</div>
					{/if}
				</div>

				<PermissionRules
					rules={selectedRole.owner ? allAllowRules : selectedRole.rules}
					canEdit={canManage && !selectedRole.owner}
					onsave={(rules) => saveRoleRules(selectedRole, rules)}
				/>
			{:else if selectedMember}
				{@const isOwnerMember = selectedMember.role === 'owner'}
				<div class="permissions-main-head">
					<div class="member-heading">
						<Avatar
							name={selectedMember.display_name || selectedMember.email}
							url={selectedMember.avatar_url}
							size={32}
						/>
						<div>
							<h3>{selectedMember.display_name || selectedMember.email}</h3>
							<p class="muted small">
								{selectedMember.is_guest ? 'Guest account' : selectedMember.email}
								{#if !isOwnerMember}
									· Role: @{selectedMember.role}
								{/if}
							</p>
						</div>
					</div>
					{#if isOwnerMember}
						<p class="muted small">Project owners always have every permission.</p>
					{:else if !canManage}
						<p class="muted small">
							You need the Manage permissions permission to edit member overrides.
						</p>
					{:else}
						<p class="muted small">
							Member overrides are applied after all role permissions.
						</p>
					{/if}
				</div>

				<PermissionRules
					rules={isOwnerMember ? allAllowRules : selectedMember.permission_rules}
					canEdit={canManage && !isOwnerMember}
					onsave={(rules) => saveMemberRules(selectedMember, rules)}
				/>
			{:else}
				<div class="empty compact-empty">
					<p class="muted">Select a role or member to view and edit permissions.</p>
				</div>
			{/if}
		</section>
	</div>
{/if}
