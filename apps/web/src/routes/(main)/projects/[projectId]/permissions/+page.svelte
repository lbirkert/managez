<script lang="ts">
	import { page } from '$app/state';
	import Avatar from '#lib/Avatar.svelte';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import {
		PERMISSION_OPTIONS,
		api,
		hasPermission,
		loadMe,
		permissionLabel,
		responseError,
		roleLabel,
		session,
		type PermissionRule
	} from '#lib/state.svelte.js';

	type Member = {
		user_id: string;
		email: string;
		display_name: string;
		avatar_url?: string;
		role: string;
		is_guest: boolean;
		permission_rules: PermissionRule[];
		permissions: string[];
		created_at: string;
	};

	type RoleInfo = {
		role: string;
		permissions: string[];
		rules: PermissionRule[];
	};

	type EntityTarget = {
		kind: 'user' | 'guest' | 'role';
		id: string;
	};

	type FlatRule = {
		key: string;
		target: EntityTarget;
		entityKind: 'user' | 'guest' | 'role';
		entityName: string;
		entityDetail: string;
		avatarUrl?: string;
		index: number;
		permission: string;
		effect: 'allow' | 'deny';
	};

	const projectId = $derived(page.params.projectId ?? '');
	const project = $derived(
		session.me?.projects.find((item) => item.project_id === projectId) ?? null
	);
	const canReadPermissions = $derived(hasPermission(project, 'members.read'));
	const canManageMembers = $derived(
		hasPermission(project, 'members.manage') &&
			(project?.role === 'owner' || project?.role === 'admin')
	);
	const canManageProject = $derived(project?.role === 'owner');

	let members = $state<Member[]>([]);
	let membersLoading = $state(false);
	let membersError = $state('');

	let roles = $state<RoleInfo[]>([]);
	let rolesError = $state('');

	let ruleError = $state('');
	let ruleBusy = $state(false);

	let targetInput = $state('');
	let newPermission = $state(PERMISSION_OPTIONS[0].value);
	let newEffect = $state<'allow' | 'deny'>('allow');

	let loadedProjectId = '';

	const ownerCount = $derived(members.filter((member) => member.role === 'owner').length);
	const regularMembers = $derived(members.filter((member) => !member.is_guest));
	const guestMember = $derived(members.find((member) => member.is_guest) ?? null);
	const roleOptions = $derived(
		['owner', 'admin', 'operator', 'viewer'].filter(
			(role) => role !== 'owner' || canManageProject
		)
	);
	const ruleRoleOptions = ['admin', 'operator', 'viewer'];

	const targetParse = $derived.by((): { target: EntityTarget | null; error: string | null } => {
		const raw = targetInput.trim();
		if (!raw) return { target: null, error: null };
		if (raw.startsWith('@')) {
			const name = raw.slice(1).trim().toLowerCase();
			if (!name) return { target: null, error: 'Enter a role or @Guest after @.' };
			if (name === 'guest') return { target: { kind: 'guest', id: 'guest' }, error: null };
			if (name === 'owner') {
				return { target: null, error: 'Project owners always have full access.' };
			}
			if (!ruleRoleOptions.includes(name)) {
				return { target: null, error: 'Role must be @admin, @operator, @viewer, or @Guest.' };
			}
			return { target: { kind: 'role', id: name }, error: null };
		}
		const email = raw.toLowerCase();
		if (guestMember && guestMember.email.toLowerCase() === email) {
			return { target: { kind: 'guest', id: 'guest' }, error: null };
		}
		const member = regularMembers.find((item) => item.email.toLowerCase() === email);
		if (!member) return { target: null, error: 'No project member has that email address.' };
		if (member.role === 'owner') {
			return { target: null, error: 'Project owners always have full access.' };
		}
		return { target: { kind: 'user', id: member.user_id }, error: null };
	});

	const canAddRule = $derived(canManageMembers && !ruleBusy && targetParse.target !== null);

	const flatRules = $derived.by((): FlatRule[] => {
		const list: FlatRule[] = [];
		for (const member of regularMembers) {
			if (member.role === 'owner') continue;
			member.permission_rules.forEach((rule, index) => {
				list.push({
					key: `user:${member.user_id}:${index}`,
					target: { kind: 'user', id: member.user_id },
					entityKind: 'user',
					entityName: member.display_name || member.email,
					entityDetail: member.email,
					avatarUrl: member.avatar_url,
					index,
					permission: rule.permission,
					effect: rule.effect
				});
			});
		}
		if (guestMember) {
			guestMember.permission_rules.forEach((rule, index) => {
				list.push({
					key: `guest:${index}`,
					target: { kind: 'guest', id: 'guest' },
					entityKind: 'guest',
					entityName: '@Guest',
					entityDetail: 'Default role',
					index,
					permission: rule.permission,
					effect: rule.effect
				});
			});
		}
		for (const role of roles) {
			if (role.role === 'owner') continue;
			role.rules.forEach((rule, index) => {
				list.push({
					key: `role:${role.role}:${index}`,
					target: { kind: 'role', id: role.role },
					entityKind: 'role',
					entityName: `@${role.role}`,
					entityDetail: 'Role',
					index,
					permission: rule.permission,
					effect: rule.effect
				});
			});
		}
		return list;
	});

	$effect(() => {
		if (!session.me || !projectId) return;
		if (loadedProjectId === projectId) return;
		loadedProjectId = projectId;
		if (!canReadPermissions) {
			members = [];
			roles = [];
			return;
		}
		void Promise.all([loadMembers(projectId), loadRoles(projectId)]);
	});


	async function loadMembers(targetProjectId = projectId, silent = false) {
		if (!targetProjectId || !canReadPermissions) return;
		if (!silent) membersLoading = true;
		membersError = '';
		try {
			const res = await api(`/api/projects/${targetProjectId}/members`);
			if (!res.ok) {
				membersError = await responseError(res, 'Failed to load permissions');
				return;
			}
			const payload = (await res.json()) as { members: Member[] };
			members = payload.members;
		} catch {
			membersError = 'API unreachable';
		} finally {
			if (!silent) membersLoading = false;
		}
	}

	async function loadRoles(targetProjectId = projectId, silent = false) {
		if (!targetProjectId || !canReadPermissions) return;
		rolesError = '';
		try {
			const res = await api(`/api/projects/${targetProjectId}/roles`);
			if (!res.ok) {
				rolesError = await responseError(res, 'Failed to load roles');
				return;
			}
			const payload = (await res.json()) as { roles: RoleInfo[] };
			roles = payload.roles;
		} catch {
			rolesError = 'API unreachable';
		}
	}

	function rulesFor(target: EntityTarget): PermissionRule[] {
		if (target.kind === 'user') {
			return members.find((member) => member.user_id === target.id)?.permission_rules ?? [];
		}
		if (target.kind === 'guest') {
			return guestMember?.permission_rules ?? [];
		}
		return roles.find((role) => role.role === target.id)?.rules ?? [];
	}

	async function saveRulesFor(target: EntityTarget, rules: PermissionRule[]) {
		if (!projectId) return 'Project unavailable';
		let path = '';
		let method = 'PATCH';
		if (target.kind === 'user') {
			path = `/api/projects/${projectId}/members/${target.id}/permissions`;
		} else if (target.kind === 'guest') {
			path = `/api/projects/${projectId}/guest`;
			method = 'POST';
		} else {
			path = `/api/projects/${projectId}/roles/${target.id}`;
		}
		try {
			const res = await api(path, {
				method,
				body: JSON.stringify({ rules })
			});
			if (!res.ok) {
				return await responseError(res, 'Could not save permission rules');
			}
			await Promise.all([loadMembers(projectId, true), loadRoles(projectId, true), loadMe(true)]);
			return null;
		} catch {
			return 'API unreachable';
		}
	}

	async function addRule() {
		if (!canManageMembers || ruleBusy) return;
		const parsed = targetParse;
		if (!parsed.target) {
			ruleError = parsed.error ?? 'Enter @Role, an email address, or @Guest.';
			return;
		}
		const target = parsed.target;
		ruleBusy = true;
		ruleError = '';
		try {
			const failure = await saveRulesFor(target, [
				...rulesFor(target),
				{ permission: newPermission, effect: newEffect }
			]);
			if (failure) {
				ruleError = failure;
				return;
			}
			targetInput = '';
		} finally {
			ruleBusy = false;
		}
	}

	async function removeRule(target: EntityTarget, index: number) {
		if (!canManageMembers || ruleBusy) return;
		ruleBusy = true;
		ruleError = '';
		try {
			const failure = await saveRulesFor(
				target,
				rulesFor(target).filter((_, current) => current !== index)
			);
			if (failure) {
				ruleError = failure;
				return;
			}
		} finally {
			ruleBusy = false;
		}
	}

	function canManageRow(member: Member) {
		if (!canManageMembers) return false;
		if (member.role === 'owner' && !canManageProject) return false;
		if (member.role === 'owner' && ownerCount <= 1) return false;
		return true;
	}

	function handleMemberRoleChange(member: Member, event: Event) {
		void updateMemberRole(member, (event.currentTarget as HTMLSelectElement).value);
	}

	async function updateMemberRole(member: Member, role: string) {
		if (!projectId || role === member.role) return;
		membersError = '';
		try {
			const res = await api(`/api/projects/${projectId}/members/${member.user_id}`, {
				method: 'PATCH',
				body: JSON.stringify({ role })
			});
			if (!res.ok) {
				membersError = await responseError(res, 'Could not update member');
				await loadMembers(projectId, true);
				await loadMe(true);
				return;
			}
			await Promise.all([loadMembers(projectId, true), loadMe(true)]);
		} catch {
			membersError = 'API unreachable';
		}
	}

	async function removeMember(member: Member) {
		if (!projectId) return;
		const confirmed = await confirmAction({
			title: 'Remove member',
			message: `Remove ${member.display_name} (${member.email}) from this project?`,
			confirmLabel: 'Remove',
			danger: true
		});
		if (!confirmed) return;
		membersError = '';
		try {
			const res = await api(`/api/projects/${projectId}/members/${member.user_id}`, {
				method: 'DELETE'
			});
			if (!res.ok && res.status !== 204) {
				membersError = await responseError(res, 'Could not remove member');
				return;
			}
			await Promise.all([loadMembers(projectId, true), loadMe(true)]);
		} catch {
			membersError = 'API unreachable';
		}
	}
</script>

{#if !project}
	<div class="card empty">
		<h3>Project unavailable</h3>
		<p class="muted">Browse your projects first.</p>
		<a class="btn" href="/projects">Back to projects</a>
	</div>
{:else if !canReadPermissions}
	<div class="card empty">
		<h3>Permission required</h3>
		<p class="muted">You need the Read permissions permission to view permission rules.</p>
		<a class="btn" href="/projects">Back to projects</a>
	</div>
{:else}
	<section class="section-head">
		<div>
			<h2>Permissions</h2>
			<p class="muted">
				Single permission rule list for roles, members and the guest account in
				{project.project_name}.
			</p>
		</div>
	</section>

	{#if membersError}
		<p class="error">{membersError}</p>
	{/if}
	{#if rolesError}
		<p class="error">{rolesError}</p>
	{/if}

	<div class="card">
		<h3>Add permission rule</h3>
		{#if canManageMembers}
			<div class="rule-builder">
				<label class="rule-field rule-field-entity">
					Entity
					<input
						type="text"
						placeholder="@admin, @operator, @viewer, @Guest or email@example.com"
						bind:value={targetInput}
						oninput={() => (ruleError = '')}
					/>
				</label>
				<label class="rule-field">
					Effect
					<select bind:value={newEffect}>
						<option value="allow">Allow</option>
						<option value="deny">Deny</option>
					</select>
				</label>
				<label class="rule-field rule-field-permission">
					Permission
					<select bind:value={newPermission}>
						{#each PERMISSION_OPTIONS as option (option.value)}
							<option value={option.value}>{option.label}</option>
						{/each}
					</select>
				</label>
				<button type="button" onclick={addRule} disabled={!canAddRule}>
					{ruleBusy ? 'Adding…' : 'Add rule'}
				</button>
			</div>
			{#if targetInput.trim() && targetParse.error}
				<p class="error small">{targetParse.error}</p>
			{/if}
			<p class="hint">
				Type a role as @admin, @operator or @viewer, a member email address, or @Guest.
			</p>
		{:else}
			<p class="muted small">You need permission to manage members to edit rules.</p>
		{/if}
		{#if ruleError}
			<p class="error small">{ruleError}</p>
		{/if}
	</div>

	<div class="card">
		<h3>Permission rules</h3>
		<p class="muted small">
			Single list of allow and deny rules for @Role, member emails, and @Guest. Later rules
			override earlier ones.
		</p>
		{#if flatRules.length === 0}
			<p class="muted small">No permission rules. The role defaults apply.</p>
		{:else}
			<div class="rule-list">
				{#each flatRules as rule (rule.key)}
					<div class="rule-row flat-rule-row">
						<span class="rule-entity">
							{#if rule.entityKind === 'user'}
								<Avatar name={rule.entityName} url={rule.avatarUrl} size={24} />
							{/if}
							<span class="rule-entity-text">
								<strong>{rule.entityName}</strong>
								<span class="muted small">{rule.entityDetail}</span>
							</span>
						</span>
						<span class={`badge rule-effect ${rule.effect}`}>{rule.effect}</span>
						<span class="rule-label">{permissionLabel(rule.permission)}</span>
						{#if canManageMembers}
							<button
								type="button"
								class="secondary small-btn rule-remove"
								onclick={() => removeRule(rule.target, rule.index)}
								disabled={ruleBusy}
							>
								Remove
							</button>
						{/if}
					</div>
				{/each}
			</div>
		{/if}
	</div>

	<div class="card">
		<h3>Members</h3>
		{#if membersLoading && regularMembers.length === 0}
			<p class="muted">Loading…</p>
		{:else if regularMembers.length === 0}
			<p class="muted small">No members found.</p>
		{:else}
			<div class="permission-members">
				{#each regularMembers as member (member.user_id)}
					<div class="permission-member">
						<div class="list-row">
							<div class="member-main">
								<Avatar
									name={member.display_name || member.email}
									url={member.avatar_url}
									size={30}
								/>
								<div class="member-text">
									<strong>{member.display_name}</strong>
									<span class="muted small">{member.email}</span>
								</div>
							</div>
							<div class="member-actions">
								{#if canManageRow(member)}
									<select
										value={member.role}
										aria-label={`Role for ${member.email}`}
										onchange={(event) => handleMemberRoleChange(member, event)}
									>
										{#each roleOptions as role}
											<option value={role}>{roleLabel(role)}</option>
										{/each}
									</select>
									<button class="danger small-btn" onclick={() => removeMember(member)}>
										Remove
									</button>
								{:else}
									<span class="badge">{roleLabel(member.role)}</span>
								{/if}
							</div>
						</div>
					</div>
				{/each}
			</div>
		{/if}
		{#if guestMember}
			<div class="permission-member guest-member-row">
				<div class="list-row">
					<div class="member-main">
						<Avatar name="Guest account" size={30} />
						<div class="member-text">
							<strong>Guest account</strong>
							<span class="muted small">
								Effective: {guestMember.permissions.map(permissionLabel).join(', ') || 'none'}
							</span>
						</div>
					</div>
					<span class="badge">Guest</span>
				</div>
			</div>
		{/if}
	</div>
	{/if}
