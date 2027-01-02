<script lang="ts">
	import { page } from '$app/state';
	import Avatar from '#lib/Avatar.svelte';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import {
		api,
		formatDateTime,
		hasPermission,
		loadMe,
		responseError,
		roleLabel,
		session
	} from '#lib/state.svelte.js';

	type Member = {
		user_id: string;
		email: string;
		display_name: string;
		avatar_url?: string;
		role: string;
		role_ids: string[];
		is_guest: boolean;
		permission_rules: { permission: string; effect: 'allow' | 'deny' }[];
		permissions: string[];
		created_at: string;
	};

	type RoleInfo = {
		id: string;
		name: string;
		position: number;
		permissions: string[];
		rules: { permission: string; effect: 'allow' | 'deny' }[];
		owner: boolean;
		member: boolean;
	};

	type Invitation = {
		id: string;
		kind: 'email' | 'link';
		email: string;
		role: string;
		role_ids: string[];
		max_usages: number | null;
		uses: number;
		guest_joins_allowed: boolean;
		token: string | null;
		url: string | null;
		expires_at: string;
		created_at: string;
		expired: boolean;
		exhausted: boolean;
	};

	const projectId = $derived(page.params.projectId ?? '');
	const project = $derived(
		session.me?.projects.find((item) => item.project_id === projectId) ?? null
	);
	const canRead = $derived(hasPermission(project, 'members.read'));
	const canManage = $derived(hasPermission(project, 'members.manage'));
	const actorIsOwner = $derived(project?.role === 'owner');

	let members = $state<Member[]>([]);
	let roles = $state<RoleInfo[]>([]);
	let invitations = $state<Invitation[]>([]);
	let loading = $state(false);
	let loadError = $state('');
	let actionError = $state('');
	let actionMessage = $state('');
	let busy = $state(false);

	let editingMemberId = $state<string | null>(null);
	let memberRoleDraft = $state<string[]>([]);

	let inviteKind = $state<'email' | 'link'>('email');
	let inviteEmail = $state('');
	let inviteMaxUsages = $state('');
	let inviteGuestJoins = $state(false);
	let inviteRoleIds = $state<string[]>([]);
	let inviteError = $state('');
	let inviteMessage = $state('');
	let createdInvite = $state<Invitation | null>(null);
	let inviteBusy = $state(false);

	let loadedProjectId = '';

	const customRoles = $derived(roles.filter((r) => !r.member && !r.owner));
	const ownerRole = $derived(roles.find((r) => r.owner) ?? null);
	const memberRole = $derived(roles.find((r) => r.member) ?? null);
	const assignableRoles = $derived(roles.filter((r) => !r.member));
	const inviteAssignableRoles = $derived(
		roles.filter((r) => !r.member && (!r.owner || actorIsOwner))
	);
	const sortedMembers = $derived(
		[...members].sort((a, b) => {
			const aOwner = a.role === 'owner' ? 0 : 1;
			const bOwner = b.role === 'owner' ? 0 : 1;
			if (aOwner !== bOwner) return aOwner - bOwner;
			return (a.display_name || a.email).localeCompare(b.display_name || b.email);
		})
	);
	const roleById = $derived(new Map(roles.map((role) => [role.id, role])));

	$effect(() => {
		if (!session.me || !projectId) return;
		if (loadedProjectId === projectId) return;
		loadedProjectId = projectId;
		editingMemberId = null;
		createdInvite = null;
		inviteRoleIds = [];
		if (!canRead) {
			members = [];
			roles = [];
			invitations = [];
			return;
		}
		void loadAll();
	});

	async function loadAll(silent = false) {
		if (!projectId || !canRead) return;
		if (!silent) loading = true;
		loadError = '';
		try {
			const [membersRes, rolesRes, invitesRes] = await Promise.all([
				api(`/api/projects/${projectId}/members`),
				api(`/api/projects/${projectId}/roles`),
				api(`/api/projects/${projectId}/invitations`)
			]);
			if (!membersRes.ok) {
				loadError = await responseError(membersRes, 'Failed to load members');
				return;
			}
			if (!rolesRes.ok) {
				loadError = await responseError(rolesRes, 'Failed to load roles');
				return;
			}
			if (!invitesRes.ok) {
				loadError = await responseError(invitesRes, 'Failed to load invitations');
				return;
			}
			members = ((await membersRes.json()) as { members: Member[] }).members;
			roles = ((await rolesRes.json()) as { roles: RoleInfo[] }).roles;
			invitations = ((await invitesRes.json()) as { invitations: Invitation[] }).invitations;
		} catch {
			loadError = 'API unreachable';
		} finally {
			if (!silent) loading = false;
		}
	}

	function startEditRoles(member: Member) {
		editingMemberId = member.user_id;
		memberRoleDraft = member.role_ids.filter(
			(id) => id !== memberRole?.id && roleById.has(id)
		);
		actionError = '';
		actionMessage = '';
	}

	function toggleInArray(list: string[], id: string): string[] {
		return list.includes(id) ? list.filter((item) => item !== id) : [...list, id];
	}

	function toggleMemberRole(id: string) {
		memberRoleDraft = toggleInArray(memberRoleDraft, id);
	}

	function toggleInviteRole(id: string) {
		inviteRoleIds = toggleInArray(inviteRoleIds, id);
	}

	async function saveMemberRoles(member: Member) {
		if (!projectId || busy) return;
		busy = true;
		actionError = '';
		actionMessage = '';
		try {
			const res = await api(`/api/projects/${projectId}/members/${member.user_id}`, {
				method: 'PATCH',
				body: JSON.stringify({ role_ids: memberRoleDraft })
			});
			if (!res.ok) {
				actionError = await responseError(res, 'Could not update member roles');
				return;
			}
			editingMemberId = null;
			actionMessage = 'Member roles updated.';
			await Promise.all([loadAll(true), loadMe(true)]);
		} catch {
			actionError = 'API unreachable';
		} finally {
			busy = false;
		}
	}

	async function removeMember(member: Member) {
		if (!projectId || busy) return;
		const confirmed = await confirmAction({
			title: 'Remove member',
			message: `Remove ${member.display_name || member.email} from this project?`,
			confirmLabel: 'Remove member',
			danger: true
		});
		if (!confirmed) return;
		busy = true;
		actionError = '';
		actionMessage = '';
		try {
			const res = await api(`/api/projects/${projectId}/members/${member.user_id}`, {
				method: 'DELETE'
			});
			if (!res.ok && res.status !== 204) {
				actionError = await responseError(res, 'Could not remove member');
				return;
			}
			actionMessage = 'Member removed.';
			await loadAll(true);
		} catch {
			actionError = 'API unreachable';
		} finally {
			busy = false;
		}
	}

	async function createInvitation(event: SubmitEvent) {
		event.preventDefault();
		if (!projectId || inviteBusy) return;
		inviteError = '';
		inviteMessage = '';
		createdInvite = null;
		const email = inviteEmail.trim();
		if (inviteKind === 'email' && !email) {
			inviteError = 'Enter an email address';
			return;
		}
		let maxUsages: number | null = null;
		if (inviteKind === 'link' && inviteMaxUsages.trim() !== '') {
			const parsed = Number(inviteMaxUsages);
			if (!Number.isInteger(parsed) || parsed <= 0) {
				inviteError = 'Max usages must be a positive whole number';
				return;
			}
			maxUsages = parsed;
		}
		inviteBusy = true;
		try {
			const res = await api(`/api/projects/${projectId}/invitations`, {
				method: 'POST',
				body: JSON.stringify({
					kind: inviteKind,
					email: inviteKind === 'email' ? email : null,
					role_ids: inviteRoleIds,
					max_usages: maxUsages,
					guest_joins_allowed: inviteKind === 'link' ? inviteGuestJoins : false,
					expires_in_hours: 168
				})
			});
			if (!res.ok) {
				inviteError = await responseError(res, 'Could not create invitation');
				return;
			}
			const payload = (await res.json()) as {
				invitation: Invitation;
				url?: string | null;
				mail_sent?: boolean;
			};
			createdInvite = payload.invitation;
			if (inviteKind === 'email') {
				inviteMessage = payload.mail_sent
					? `Invitation email sent to ${email}.`
					: `Invitation created, but the email could not be sent. Share the link manually.`;
			} else {
				inviteMessage = 'Invite link created.';
			}
			inviteEmail = '';
			inviteMaxUsages = '';
			inviteGuestJoins = false;
			inviteRoleIds = [];
			await loadAll(true);
		} catch {
			inviteError = 'API unreachable';
		} finally {
			inviteBusy = false;
		}
	}

	async function revokeInvitation(invitation: Invitation) {
		if (!projectId || busy) return;
		const target =
			invitation.kind === 'email' ? invitation.email : `${invitation.uses} use(s)`;
		const confirmed = await confirmAction({
			title: 'Revoke invitation',
			message: `Revoke this invitation for ${target}?`,
			confirmLabel: 'Revoke invitation',
			danger: true
		});
		if (!confirmed) return;
		busy = true;
		actionError = '';
		actionMessage = '';
		try {
			const res = await api(
				`/api/projects/${projectId}/invitations/${invitation.id}`,
				{ method: 'DELETE' }
			);
			if (!res.ok && res.status !== 204) {
				actionError = await responseError(res, 'Could not revoke invitation');
				return;
			}
			actionMessage = 'Invitation revoked.';
			if (createdInvite?.id === invitation.id) createdInvite = null;
			await loadAll(true);
		} catch {
			actionError = 'API unreachable';
		} finally {
			busy = false;
		}
	}

	async function copyLink(url: string | null) {
		if (!url) return;
		try {
			await navigator.clipboard.writeText(url);
			actionMessage = 'Invite link copied to clipboard.';
			actionError = '';
		} catch {
			actionError = 'Could not copy the invite link.';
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
		<p class="muted">You need the Read permissions permission to view members and invitations.</p>
		<a class="btn" href="/projects">Back to projects</a>
	</div>
{:else}
	<section class="section-head">
		<div>
			<h2>Members</h2>
			<p class="muted">Manage project members, their roles, and invitations.</p>
		</div>
	</section>

	{#if loadError}
		<p class="error">{loadError}</p>
	{/if}
	{#if actionError}
		<p class="error">{actionError}</p>
	{/if}
	{#if actionMessage}
		<p class="ok">{actionMessage}</p>
	{/if}

	<div class="members-layout">
		<section class="card members-card">
			<div class="card-head">
				<div>
					<h3>Project members</h3>
					<p class="muted small">{members.length} member(s)</p>
				</div>
			</div>

			{#if loading && members.length === 0}
				<p class="muted small">Loading…</p>
			{:else if members.length === 0}
				<p class="muted small">No members in this project.</p>
			{:else}
				<div class="member-list">
					{#each sortedMembers as member (member.user_id)}
						{@const isOwner = member.role === 'owner' || member.role_ids.includes(ownerRole?.id ?? '')}
						<div class="member-row">
							<div class="member-row-main">
								<Avatar
									name={member.display_name || member.email}
									url={member.avatar_url}
									size={34}
								/>
								<div class="member-row-text">
									<div class="member-row-name">
										<strong>{member.display_name || member.email}</strong>
										{#if member.is_guest}
											<span class="badge">guest</span>
										{/if}
										{#if member.user_id === session.me?.user.id}
											<span class="badge badge-online">you</span>
										{/if}
									</div>
									<span class="muted small">
										{member.is_guest ? 'Temporary guest account' : member.email}
									</span>
									<div class="member-role-badges">
										{#if isOwner}
											<span class="badge role-badge owner">@owner</span>
										{/if}
										{#each member.role_ids as roleId (roleId)}
											{@const role = roleById.get(roleId)}
											{#if role && !role.owner && !role.member}
												<span class="badge role-badge">@{role.name}</span>
											{/if}
										{/each}
										{#if !isOwner && member.role_ids.every((id) => !roleById.get(id) || roleById.get(id)?.member || roleById.get(id)?.name === 'owner')}
											<span class="muted small">@member</span>
										{/if}
									</div>
								</div>
								{#if canManage}
									<div class="member-row-actions">
										{#if editingMemberId !== member.user_id}
											<button
												type="button"
												class="secondary small-btn"
												disabled={busy}
												onclick={() => startEditRoles(member)}
											>
												Edit roles
											</button>
										{/if}
										{#if !isOwner && member.user_id !== session.me?.user.id}
											<button
												type="button"
												class="danger small-btn"
												disabled={busy}
												onclick={() => removeMember(member)}
											>
												Remove
											</button>
										{/if}
									</div>
								{/if}
							</div>

							{#if editingMemberId === member.user_id}
								<div class="member-role-editor">
									<p class="muted small">
										@member is always applied. Select additional roles; higher roles override lower
										roles.
									</p>
									<div class="role-checkbox-grid">
										{#each assignableRoles as role (role.id)}
											<label class="checkbox-row role-checkbox">
												<input
													type="checkbox"
													checked={memberRoleDraft.includes(role.id)}
													disabled={role.owner && !actorIsOwner}
													onchange={() => toggleMemberRole(role.id)}
												/>
												<span>
													@{role.name}
													{#if role.owner}
														<span class="muted small">(full access)</span>
													{/if}
												</span>
											</label>
										{/each}
									</div>
									<div class="inline-actions">
										<button
											type="button"
											class="small-btn"
											disabled={busy}
											onclick={() => saveMemberRoles(member)}
										>
											{busy ? 'Saving…' : 'Save roles'}
										</button>
										<button
											type="button"
											class="secondary small-btn"
											disabled={busy}
											onclick={() => (editingMemberId = null)}
										>
											Cancel
										</button>
									</div>
								</div>
							{/if}
						</div>
					{/each}
				</div>
			{/if}
		</section>

		<section class="card invitations-card">
			<div class="card-head">
				<div>
					<h3>Invitations</h3>
					<p class="muted small">Invite a user by email or create a reusable link.</p>
				</div>
			</div>

			{#if canManage}
				<form class="invite-form" onsubmit={createInvitation}>
					<div class="invite-kind-toggle">
						<button
							type="button"
							class={inviteKind === 'email' ? 'small-btn active' : 'secondary small-btn'}
							onclick={() => {
								inviteKind = 'email';
								inviteError = '';
							}}
						>
							Email invitation
						</button>
						<button
							type="button"
							class={inviteKind === 'link' ? 'small-btn active' : 'secondary small-btn'}
							onclick={() => {
								inviteKind = 'link';
								inviteError = '';
							}}
						>
							Invite link
						</button>
					</div>

					{#if inviteKind === 'email'}
						<label>
							Email address
							<input
								type="email"
								required
								bind:value={inviteEmail}
								placeholder="person@example.com"
								autocomplete="off"
							/>
						</label>
					{:else}
						<div class="form-row">
							<label>
								Max usages
								<input
									type="number"
									min="1"
									step="1"
									bind:value={inviteMaxUsages}
									placeholder="Unlimited"
								/>
							</label>
							<label class="checkbox-row invite-checkbox-row">
								<input type="checkbox" bind:checked={inviteGuestJoins} />
								<span>Allow guests to join</span>
							</label>
						</div>
					{/if}

					<fieldset class="invite-roles-fieldset">
						<legend>Roles</legend>
						{#if inviteAssignableRoles.length === 0}
							<p class="muted small">No custom roles yet. The invite will grant @member.</p>
						{:else}
							<div class="role-checkbox-grid">
								{#each inviteAssignableRoles as role (role.id)}
									<label class="checkbox-row role-checkbox">
										<input
											type="checkbox"
											checked={inviteRoleIds.includes(role.id)}
											onchange={() => toggleInviteRole(role.id)}
										/>
										<span>@{role.name}</span>
									</label>
								{/each}
							</div>
						{/if}
					</fieldset>

					{#if inviteError}
						<p class="error">{inviteError}</p>
					{/if}
					{#if inviteMessage}
						<p class="ok">{inviteMessage}</p>
					{/if}
					{#if createdInvite?.url}
						<div class="invite-link-result">
							<input type="text" readonly value={createdInvite.url} aria-label="Invite link" />
							<button
								type="button"
								class="secondary small-btn"
								onclick={() => copyLink(createdInvite?.url ?? null)}
							>
								Copy
							</button>
						</div>
					{/if}
					<div class="form-actions">
						<button type="submit" disabled={inviteBusy}>
							{inviteBusy ? 'Creating…' : inviteKind === 'email' ? 'Send invitation' : 'Create link'}
						</button>
					</div>
				</form>
			{:else}
				<p class="muted small">
					You need the Manage permissions permission to create or revoke invitations.
				</p>
			{/if}

			<div class="config-divider"></div>
			<h4>Active invitations</h4>
			{#if invitations.length === 0}
				<p class="muted small">No active invitations.</p>
			{:else}
				<div class="invitation-list">
					{#each invitations as invitation (invitation.id)}
						<div class="invitation-row">
							<div class="invitation-row-main">
								<div class="invitation-row-title">
									<span class="badge">{invitation.kind === 'email' ? 'email' : 'link'}</span>
									<strong>
										{invitation.kind === 'email' ? invitation.email : `Invite link #${invitation.id}`}
									</strong>
								</div>
								<p class="muted small">
									Roles:
									{#if invitation.role_ids.length === 0}
										@member
									{:else}
										@member
										{#each invitation.role_ids as roleId (roleId)}
											{@const role = roleById.get(roleId)}
											{#if role} · @{role.name}{/if}
										{/each}
									{/if}
									· expires {formatDateTime(invitation.expires_at)}
								</p>
								{#if invitation.kind === 'link'}
									<p class="muted small">
										Used {invitation.uses}{#if invitation.max_usages !== null}
											/{invitation.max_usages}{/if} · {invitation.guest_joins_allowed
											? 'guests allowed'
											: 'guests not allowed'}
									</p>
								{:else}
									<p class="muted small">Top role: {roleLabel(invitation.role)}</p>
								{/if}
							</div>
							<div class="member-row-actions">
								{#if invitation.url}
									<button
										type="button"
										class="secondary small-btn"
										onclick={() => copyLink(invitation.url)}
									>
										Copy link
									</button>
								{/if}
								{#if canManage}
									<button
										type="button"
										class="danger small-btn"
										disabled={busy}
										onclick={() => revokeInvitation(invitation)}
									>
										Revoke
									</button>
								{/if}
							</div>
						</div>
					{/each}
				</div>
			{/if}
		</section>
	</div>
{/if}
