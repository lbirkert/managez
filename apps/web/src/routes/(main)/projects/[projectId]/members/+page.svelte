<script lang="ts">
	import { Plus, UserMinus, X } from '@lucide/svelte';
	import { page } from '$app/state';
	import Avatar from '#lib/Avatar.svelte';
	import Popup from '#lib/Popup.svelte';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import {
		api,
		formatDateTime,
		hasPermission,
		loadMe,
		responseError,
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

	let members = $state<Member[]>([]);
	let roles = $state<RoleInfo[]>([]);
	let invitations = $state<Invitation[]>([]);
	let loading = $state(false);
	let loadError = $state('');
	let actionError = $state('');
	let actionMessage = $state('');
	let busy = $state(false);

	let memberSearch = $state('');
	let rolePickerMemberId = $state<string | null>(null);

	let inviteKind = $state<'email' | 'link'>('email');
	let inviteDialogOpen = $state(false);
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
	const inviteAssignableRoles = $derived(roles.filter((r) => !r.member && !r.owner));
	const sortedMembers = $derived(
		[...members].sort((a, b) => {
			const aOwner = isOwnerMember(a) ? 0 : 1;
			const bOwner = isOwnerMember(b) ? 0 : 1;
			if (aOwner !== bOwner) return aOwner - bOwner;
			return (a.display_name || a.email).localeCompare(b.display_name || b.email);
		})
	);
	const visibleMembers = $derived.by(() => {
		const query = memberSearch.trim().replace(/^@/, '').toLowerCase();
		if (!query) return sortedMembers;
		return sortedMembers.filter((member) => {
			if (
				member.email.toLowerCase().includes(query) ||
				(member.display_name || '').toLowerCase().includes(query)
			) {
				return true;
			}
			if (isOwnerMember(member) && 'owner'.includes(query)) return true;
			return memberCustomRoles(member).some((role) =>
				role.name.toLowerCase().includes(query)
			);
		});
	});
	const roleById = $derived(new Map(roles.map((role) => [role.id, role])));

	$effect(() => {
		if (!session.me || !projectId) return;
		if (loadedProjectId === projectId) return;
		loadedProjectId = projectId;
		memberSearch = '';
		rolePickerMemberId = null;
		inviteDialogOpen = false;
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

	function isOwnerMember(member: Member) {
		const ownerRole = roles.find((role) => role.owner);
		return member.role === 'owner' || (!!ownerRole && member.role_ids.includes(ownerRole.id));
	}

	function memberCustomRoles(member: Member) {
		return member.role_ids
			.map((id) => roleById.get(id))
			.filter((role): role is RoleInfo => !!role && !role.owner && !role.member);
	}

	function availableRoles(member: Member) {
		const assigned = new Set(memberCustomRoles(member).map((role) => role.id));
		return customRoles.filter((role) => !assigned.has(role.id));
	}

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

	async function updateMemberRoles(member: Member, roleIds: string[]) {
		if (!projectId || busy) return;
		busy = true;
		actionError = '';
		actionMessage = '';
		try {
			const res = await api(`/api/projects/${projectId}/members/${member.user_id}`, {
				method: 'PATCH',
				body: JSON.stringify({ role_ids: roleIds })
			});
			if (!res.ok) {
				actionError = await responseError(res, 'Could not update member roles');
				return;
			}
			rolePickerMemberId = null;
			await Promise.all([loadAll(true), loadMe(true)]);
		} catch {
			actionError = 'API unreachable';
		} finally {
			busy = false;
		}
	}

	async function removeMemberRole(member: Member, roleId: string) {
		const ids = memberCustomRoles(member)
			.map((role) => role.id)
			.filter((id) => id !== roleId);
		await updateMemberRoles(member, ids);
	}

	async function assignMemberRole(member: Member, roleId: string) {
		const ids = memberCustomRoles(member).map((role) => role.id);
		if (!ids.includes(roleId)) ids.push(roleId);
		await updateMemberRoles(member, ids);
	}

	function toggleRolePicker(member: Member) {
		if (busy) return;
		rolePickerMemberId = rolePickerMemberId === member.user_id ? null : member.user_id;
		actionError = '';
		actionMessage = '';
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

	function toggleInviteRole(id: string) {
		inviteRoleIds = inviteRoleIds.includes(id)
			? inviteRoleIds.filter((item) => item !== id)
			: [...inviteRoleIds, id];
	}

	function openInviteDialog() {
		inviteError = '';
		inviteMessage = '';
		createdInvite = null;
		inviteDialogOpen = true;
	}

	function closeInviteDialog() {
		if (inviteBusy) return;
		inviteDialogOpen = false;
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
				token?: string | null;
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

	function invitationRoleNames(invitation: Invitation) {
		const names = invitation.role_ids
			.map((roleId) => roleById.get(roleId))
			.filter((role): role is RoleInfo => !!role && !role.member && !role.owner)
			.map((role) => `@${role.name}`);
		return names.length ? names : ['@member'];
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
			<p class="muted">Manage project members, roles and invitations.</p>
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

	<section class="card section-card members-card">
		<div class="card-head section-card-head">
			<h3>Members</h3>
			<div class="card-actions">
				<input
					class="search-input"
					type="search"
					placeholder="Search members"
					aria-label="Search members"
					bind:value={memberSearch}
				/>
			</div>
		</div>
		{#if loading && members.length === 0}
			<p class="muted small">Loading…</p>
		{:else if members.length === 0}
			<p class="muted small">No members in this project.</p>
		{:else if visibleMembers.length === 0}
			<p class="muted small">No members match your search.</p>
		{:else}
			<div class="member-list">
				{#each visibleMembers as member (member.user_id)}
					{@const ownerMember = isOwnerMember(member)}
					{@const assignedRoles = memberCustomRoles(member)}
					{@const available = availableRoles(member)}
					<div class="member-row">
						<div class="member-row-main">
							<div class="member-row-identity">
								<Avatar
									name={member.display_name || member.email}
									url={member.avatar_url}
									size={34}
								/>
								<div class="member-row-text">
									<strong>{member.display_name || member.email}</strong>
									<span class="muted small">
										{member.is_guest ? 'Guest account' : member.email}
									</span>
								</div>
							</div>
							<div class="member-roles">
								{#if ownerMember}
									<span class="role-chip owner">@owner</span>
								{/if}
								{#each assignedRoles as role (role.id)}
									<span class="role-chip">
										<span>@{role.name}</span>
										{#if canManage}
											<button
												type="button"
												class="role-chip-remove"
												aria-label={`Remove @${role.name}`}
												title={`Remove @${role.name}`}
												disabled={busy}
												onclick={() => removeMemberRole(member, role.id)}
											>
												<X size={12} strokeWidth={2.5} aria-hidden="true" />
											</button>
										{/if}
									</span>
								{/each}
								{#if canManage}
									<div class="role-picker-wrap">
										<button
											type="button"
											class="role-add-btn"
											title="Add role"
											aria-label={`Add role for ${member.display_name || member.email}`}
											aria-expanded={rolePickerMemberId === member.user_id}
											disabled={busy}
											onclick={() => toggleRolePicker(member)}
										>
											<Plus size={14} strokeWidth={2.5} aria-hidden="true" />
										</button>
										{#if rolePickerMemberId === member.user_id}
											<div class="role-picker">
												{#if available.length === 0}
													<span class="muted small">No roles available</span>
												{:else}
													{#each available as role (role.id)}
														<button
															type="button"
															class="role-picker-option"
															disabled={busy}
															onclick={() => assignMemberRole(member, role.id)}
														>
															@{role.name}
														</button>
													{/each}
												{/if}
											</div>
										{/if}
									</div>
								{/if}
							</div>
							{#if canManage && !ownerMember && member.user_id !== session.me?.user.id}
								<button
									type="button"
									class="icon-button danger-icon member-remove-btn"
									title="Remove member"
									aria-label={`Remove ${member.display_name || member.email}`}
									disabled={busy}
									onclick={() => removeMember(member)}
								>
									<UserMinus size={16} aria-hidden="true" />
								</button>
							{/if}
						</div>
					</div>
				{/each}
			</div>
		{/if}
	</section>

	<section class="card section-card invitations-card">
		<div class="card-head section-card-head">
			<h3>Invitations</h3>
			{#if canManage}
				<div class="card-actions">
					<button
						type="button"
						class="secondary small-btn"
						onclick={openInviteDialog}
					>
						<Plus size={14} strokeWidth={2.4} aria-hidden="true" />
						Invite
					</button>
				</div>
			{/if}
		</div>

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
								Roles: {invitationRoleNames(invitation).join(' · ')} · expires {formatDateTime(
									invitation.expires_at
								)}
							</p>
							{#if invitation.kind === 'link'}
								<p class="muted small">
									Used {invitation.uses}{#if invitation.max_usages !== null}
										/{invitation.max_usages}{/if} · {invitation.guest_joins_allowed
										? 'guests allowed'
										: 'guests not allowed'}
								</p>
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

	<Popup
		open={inviteDialogOpen}
		title="Create invitation"
		size="md"
		onclose={closeInviteDialog}
	>
		<form
			id="invite-form"
			class="popup-form invite-form"
			onsubmit={(event) => {
				event.preventDefault();
				void createInvitation(event);
			}}
		>
			<div class="invite-kind-toggle">
				<button
					type="button"
					class="secondary small-btn"
					class:active={inviteKind === 'email'}
					onclick={() => {
						inviteKind = 'email';
						inviteError = '';
					}}
				>
					Email invitation
				</button>
				<button
					type="button"
					class="secondary small-btn"
					class:active={inviteKind === 'link'}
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

			{#if inviteAssignableRoles.length > 0}
				<fieldset class="invite-roles-fieldset">
					<legend>Roles</legend>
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
				</fieldset>
			{/if}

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
		</form>
		{#snippet footer()}
			<button
				type="button"
				class="secondary small-btn"
				disabled={inviteBusy}
				onclick={closeInviteDialog}
			>
				Close
			</button>
			<button
				type="submit"
				form="invite-form"
				class="small-btn"
				disabled={inviteBusy}
			>
				{inviteBusy ? 'Creating…' : inviteKind === 'email' ? 'Send invitation' : 'Create link'}
			</button>
		{/snippet}
	</Popup>
{/if}
