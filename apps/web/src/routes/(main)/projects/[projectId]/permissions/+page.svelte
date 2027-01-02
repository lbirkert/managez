<script lang="ts">
	import { Pencil, Plus, Trash2 } from '@lucide/svelte';
	import { page } from '$app/state';
	import Avatar from '#lib/Avatar.svelte';
	import PermissionRules from '#lib/PermissionRules.svelte';
	import Popup from '#lib/Popup.svelte';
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
	type EntityOption = {
		kind: 'role' | 'user';
		id: string;
		label: string;
		sublabel?: string;
	};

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
	let createRoleDialogOpen = $state(false);
	let createRoleError = $state('');
	let newRoleName = $state('');
	let renameRoleDialogOpen = $state(false);
	let renameRoleTarget = $state<RoleInfo | null>(null);
	let renameRoleName = $state('');
	let renameRoleError = $state('');
	let roleSearch = $state('');
	let entityQuery = $state('');
	let selectorFocused = $state(false);
	let selectorInput: HTMLInputElement | undefined;
	let dragRoleId = $state<string | null>(null);
	let dragOverRoleId = $state<string | null>(null);

	let loadedProjectId = '';

	const customRoles = $derived(
		roles.filter((role) => !role.owner && !role.member)
	);
	const visibleRoles = $derived.by(() => {
		const query = roleSearch.trim().replace(/^@/, '').toLowerCase();
		if (!query) return roles;
		return roles.filter((role) => role.name.toLowerCase().includes(query));
	});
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
	const selectedLabel = $derived(
		selectedRole ? `@${selectedRole.name}` : selectedMember ? selectedMember.email : ''
	);
	const entityOptions = $derived.by(() => {
		const query = entityQuery.trim().replace(/^@/, '').toLowerCase();
		const roleOptions: EntityOption[] = roles
			.filter((role) => !query || role.name.toLowerCase().includes(query))
			.map((role) => ({
				kind: 'role' as const,
				id: role.id,
				label: `@${role.name}`,
				sublabel: role.owner ? 'Owner' : role.member ? 'Member' : undefined
			}));
		const memberOptions: EntityOption[] = sortedMembers
			.filter(
				(member) =>
					!query ||
					member.email.toLowerCase().includes(query) ||
					(member.display_name || '').toLowerCase().includes(query)
			)
			.map((member) => ({
				kind: 'user' as const,
				id: member.user_id,
				label: member.email,
				sublabel: member.display_name || undefined
			}));
		return [...roleOptions, ...memberOptions];
	});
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
		roleSearch = '';
		entityQuery = '';
		if (!canRead) {
			members = [];
			roles = [];
			return;
		}
		void loadAll();
	});

	$effect(() => {
		const label = selectedLabel;
		if (!selectorFocused) entityQuery = label;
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
		} catch {
			loadError = 'API unreachable';
		} finally {
			if (!silent) loading = false;
		}
	}

	function handleSelectorFocus() {
		selectorFocused = true;
		entityQuery = '';
	}

	function handleSelectorClick() {
		if (!selectorFocused) {
			selectorFocused = true;
			entityQuery = '';
		}
	}

	function handleSelectorBlur() {
		selectorFocused = false;
		entityQuery = selectedLabel;
	}

	function selectEntity(option: EntityOption) {
		selected = { kind: option.kind, id: option.id };
		selectorFocused = false;
		entityQuery = option.label;
		selectorInput?.blur();
		actionError = '';
	}

	function selectRole(role: RoleInfo) {
		selected = { kind: 'role', id: role.id };
		selectorFocused = false;
		entityQuery = `@${role.name}`;
		selectorInput?.blur();
		actionError = '';
	}

	function handleSelectorKeydown(event: KeyboardEvent) {
		if (event.key === 'Escape') {
			event.preventDefault();
			selectorFocused = false;
			entityQuery = selectedLabel;
			selectorInput?.blur();
		} else if (event.key === 'Enter' && selectorFocused && entityOptions[0]) {
			event.preventDefault();
			selectEntity(entityOptions[0]);
		}
	}

	function openCreateRoleDialog() {
		newRoleName = '';
		createRoleError = '';
		createRoleDialogOpen = true;
	}

	function closeCreateRoleDialog() {
		if (busy) return;
		createRoleDialogOpen = false;
		createRoleError = '';
	}

	async function createRole() {
		const name = newRoleName.trim();
		if (!name || busy || !projectId) return;
		busy = true;
		createRoleError = '';
		try {
			const res = await api(`/api/projects/${projectId}/roles`, {
				method: 'POST',
				body: JSON.stringify({ name })
			});
			if (!res.ok) {
				createRoleError = await responseError(res, 'Could not create role');
				return;
			}
			const payload = (await res.json()) as { role: RoleInfo };
			newRoleName = '';
			createRoleDialogOpen = false;
			selected = { kind: 'role', id: payload.role.id };
			selectorFocused = false;
			entityQuery = `@${payload.role.name}`;
			selectorInput?.blur();
			await loadAll(true);
		} catch {
			createRoleError = 'API unreachable';
		} finally {
			busy = false;
		}
	}

	function openRenameRoleDialog(role: RoleInfo) {
		if (busy) return;
		renameRoleTarget = role;
		renameRoleName = role.name;
		renameRoleError = '';
		renameRoleDialogOpen = true;
	}

	function closeRenameRoleDialog() {
		if (busy) return;
		renameRoleDialogOpen = false;
		renameRoleTarget = null;
		renameRoleError = '';
	}

	async function renameRole() {
		const role = renameRoleTarget;
		const name = renameRoleName.trim();
		if (!role || !name || busy || !projectId) return;
		if (name === role.name) {
			closeRenameRoleDialog();
			return;
		}
		busy = true;
		renameRoleError = '';
		try {
			const res = await api(`/api/projects/${projectId}/roles/${role.id}`, {
				method: 'PATCH',
				body: JSON.stringify({ name })
			});
			if (!res.ok) {
				renameRoleError = await responseError(res, 'Could not rename role');
				return;
			}
			renameRoleDialogOpen = false;
			renameRoleTarget = null;
			renameRoleError = '';
			await Promise.all([loadAll(true), loadMe(true)]);
		} catch {
			renameRoleError = 'API unreachable';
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
			if (selected?.kind === 'role' && selected.id === role.id) selected = null;
			await Promise.all([loadAll(true), loadMe(true)]);
		} catch {
			actionError = 'API unreachable';
		} finally {
			busy = false;
		}
	}

	async function reorderRoles(order: string[]) {
		if (!projectId || busy) return;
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

	function startRoleDrag(role: RoleInfo, event: DragEvent) {
		if (!canManage || role.owner || role.member || busy) {
			event.preventDefault();
			return;
		}
		dragRoleId = role.id;
		if (event.dataTransfer) {
			event.dataTransfer.effectAllowed = 'move';
			event.dataTransfer.setData('text/plain', role.id);
		}
	}

	function overRoleDrop(role: RoleInfo, event: DragEvent) {
		if (!dragRoleId || role.owner || role.member || dragRoleId === role.id) return;
		event.preventDefault();
		if (event.dataTransfer) event.dataTransfer.dropEffect = 'move';
		dragOverRoleId = role.id;
	}

	function dropOnRole(role: RoleInfo, event: DragEvent) {
		event.preventDefault();
		const sourceId = dragRoleId ?? event.dataTransfer?.getData('text/plain') ?? null;
		dragOverRoleId = null;
		dragRoleId = null;
		if (!sourceId || sourceId === role.id) return;
		const order = customRoles.map((item) => item.id);
		const sourceIndex = order.indexOf(sourceId);
		const targetIndex = order.indexOf(role.id);
		if (sourceIndex < 0 || targetIndex < 0) return;
		order.splice(sourceIndex, 1);
		const adjustedTarget = order.indexOf(role.id);
		order.splice(sourceIndex < targetIndex ? adjustedTarget + 1 : adjustedTarget, 0, sourceId);
		void reorderRoles(order);
	}

	function endRoleDrag() {
		dragRoleId = null;
		dragOverRoleId = null;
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
	{#if loadError}
		<p class="error">{loadError}</p>
	{/if}
	{#if actionError}
		<p class="error">{actionError}</p>
	{/if}

	<section class="card roles-card">
		<div class="card-head roles-card-head">
			<h3>Roles</h3>
			<div class="roles-card-actions">
				<input
					class="search-input"
					type="search"
					placeholder="Search roles"
					aria-label="Search roles"
					bind:value={roleSearch}
				/>
				{#if canManage}
					<button
						type="button"
						class="secondary small-btn"
						onclick={openCreateRoleDialog}
					>
						<Plus size={14} strokeWidth={2.4} aria-hidden="true" />
						Add
					</button>
				{/if}
			</div>
		</div>

		{#if loading && roles.length === 0}
			<p class="muted small">Loading…</p>
		{:else if visibleRoles.length === 0}
			<p class="muted small">No roles match your search.</p>
		{:else}
			<div class="role-list" role="list">
				{#each visibleRoles as role (role.id)}
					{@const isCustom = !role.owner && !role.member}
					<div
						class="role-list-row"
						class:draggable={canManage && isCustom}
						class:dragging={dragRoleId === role.id}
						class:drag-over={dragOverRoleId === role.id}
						class:selected={selected?.kind === 'role' && selected.id === role.id}
						draggable={canManage && isCustom}
						role="listitem"
						ondragstart={(event) => startRoleDrag(role, event)}
						ondragover={(event) => overRoleDrop(role, event)}
						ondrop={(event) => dropOnRole(role, event)}
						ondragend={endRoleDrag}
					>
						<button type="button" class="role-list-select" onclick={() => selectRole(role)}>
							<span class="role-at">@</span>
							<span class="role-list-name">{role.name}</span>
						</button>
						{#if canManage && isCustom}
							<div class="role-list-actions">
								<button
									type="button"
									class="icon-button"
									title="Edit role"
									aria-label={`Edit ${role.name}`}
									disabled={busy}
									onclick={() => openRenameRoleDialog(role)}
								>
									<Pencil size={14} strokeWidth={2} aria-hidden="true" />
								</button>
								<button
									type="button"
									class="icon-button danger-icon"
									title="Remove role"
									aria-label={`Remove ${role.name}`}
									disabled={busy}
									onclick={() => deleteRole(role)}
								>
									<Trash2 size={14} strokeWidth={2} aria-hidden="true" />
								</button>
							</div>
						{/if}
					</div>
				{/each}
			</div>
		{/if}
	</section>

	<section class="card permissions-main">
		<div class="card-head permissions-main-head">
			{#if selectedRole}
				<h3>@{selectedRole.name}</h3>
			{:else if selectedMember}
				<div class="member-heading">
					<Avatar
						name={selectedMember.display_name || selectedMember.email}
						url={selectedMember.avatar_url}
						size={26}
					/>
					<div>
						<h3>{selectedMember.display_name || selectedMember.email}</h3>
						<span class="muted small">{selectedMember.email}</span>
					</div>
				</div>
			{:else}
				<h3>Rules</h3>
			{/if}
			<div class="entity-selector">
				<input
					bind:this={selectorInput}
					class="entity-selector-input"
					type="text"
					bind:value={entityQuery}
					placeholder="Search role or member…"
					aria-label="Select role or member"
					autocomplete="off"
					role="combobox"
					aria-expanded={selectorFocused}
					onfocus={handleSelectorFocus}
					onclick={handleSelectorClick}
					onblur={handleSelectorBlur}
					onkeydown={handleSelectorKeydown}
				/>
				{#if selectorFocused}
					<div class="entity-selector-menu" role="listbox">
						{#if entityOptions.length === 0}
							<p class="muted small selector-empty">No matches</p>
						{:else}
							{#each entityOptions as option (`${option.kind}:${option.id}`)}
								<button
									type="button"
									class="entity-selector-option"
									class:active={selected?.kind === option.kind && selected.id === option.id}
									role="option"
									aria-selected={selected?.kind === option.kind && selected.id === option.id}
									onmousedown={(event) => event.preventDefault()}
									onclick={() => selectEntity(option)}
								>
									<span class="entity-selector-label">{option.label}</span>
									{#if option.sublabel}
										<span class="muted small">{option.sublabel}</span>
									{/if}
								</button>
							{/each}
						{/if}
					</div>
				{/if}
			</div>
		</div>

		{#if selectedRole}
			<PermissionRules
				rules={selectedRole.owner ? allAllowRules : selectedRole.rules}
				canEdit={canManage && !selectedRole.owner}
				disableNone={selectedRole.member}
				onsave={(rules) => saveRoleRules(selectedRole, rules)}
			/>
		{:else if selectedMember}
			<PermissionRules
				rules={selectedMember.role === 'owner'
					? allAllowRules
					: selectedMember.permission_rules}
				canEdit={canManage && selectedMember.role !== 'owner'}
				onsave={(rules) => saveMemberRules(selectedMember, rules)}
			/>
		{:else}
			<div class="empty compact-empty">
				<p class="muted">Search for a role or member to edit its permissions.</p>
			</div>
		{/if}
	</section>

	<Popup
		open={createRoleDialogOpen}
		title="Create role"
		size="sm"
		onclose={closeCreateRoleDialog}
	>
		<form id="create-role-form" class="popup-form" onsubmit={(event) => {
			event.preventDefault();
			void createRole();
		}}>
			<label>
				Role name
				<input
					type="text"
					maxlength="32"
					placeholder="e.g. moderator"
					bind:value={newRoleName}
					autocomplete="off"
				/>
			</label>
			{#if createRoleError}
				<p class="error small">{createRoleError}</p>
			{/if}
		</form>
		{#snippet footer()}
			<button
				type="button"
				class="secondary small-btn"
				disabled={busy}
				onclick={closeCreateRoleDialog}
			>
				Cancel
			</button>
			<button
				type="submit"
				form="create-role-form"
				class="small-btn"
				disabled={busy || !newRoleName.trim()}
			>
				{busy ? 'Creating…' : 'Create role'}
			</button>
		{/snippet}
	</Popup>

	<Popup
		open={renameRoleDialogOpen}
		title="Rename role"
		size="sm"
		onclose={closeRenameRoleDialog}
	>
		<form id="rename-role-form" class="popup-form" onsubmit={(event) => {
			event.preventDefault();
			void renameRole();
		}}>
			<label>
				Role name
				<input
					type="text"
					maxlength="32"
					bind:value={renameRoleName}
					autocomplete="off"
				/>
			</label>
			{#if renameRoleError}
				<p class="error small">{renameRoleError}</p>
			{/if}
		</form>
		{#snippet footer()}
			<button
				type="button"
				class="secondary small-btn"
				disabled={busy}
				onclick={closeRenameRoleDialog}
			>
				Cancel
			</button>
			<button
				type="submit"
				form="rename-role-form"
				class="small-btn"
				disabled={busy ||
					!renameRoleName.trim() ||
					renameRoleName.trim() === renameRoleTarget?.name}
			>
				{busy ? 'Saving…' : 'Save changes'}
			</button>
		{/snippet}
	</Popup>
{/if}
