<script lang="ts">
	import { onDestroy } from 'svelte';
	import { page } from '$app/state';
	import Avatar from '#lib/Avatar.svelte';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import {
		api,
		formatDateTime,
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
		created_at: string;
	};

	type Invitation = {
		id: string;
		email: string;
		role: string;
		expires_at: string;
		created_at: string;
		expired: boolean;
	};

	type IssuedInvite = Invitation & {
		token: string;
		url: string;
	};

	const projectId = $derived(page.params.projectId ?? '');
	const project = $derived(
		session.me?.projects.find((item) => item.project_id === projectId) ?? null
	);
	const canManageMembers = $derived(
		project ? ['owner', 'admin'].includes(project.role) : false
	);
	const canManageProject = $derived(project?.role === 'owner');

	let members = $state<Member[]>([]);
	let membersLoading = $state(false);
	let membersError = $state('');

	let invitations = $state<Invitation[]>([]);
	let invitationsLoading = $state(false);
	let invitationsError = $state('');

	let memberInviteEmail = $state('');
	let memberInviteRole = $state('viewer');
	let memberInviteHours = $state(168);
	let memberInviteBusy = $state(false);
	let memberInviteError = $state('');
	let issuedInvite = $state<IssuedInvite | null>(null);
	let inviteCopyStatus = $state('');

	let copyTimer: ReturnType<typeof setTimeout> | undefined;

	const ownerCount = $derived(members.filter((member) => member.role === 'owner').length);
	const roleOptions = $derived(
		['owner', 'admin', 'operator', 'viewer'].filter(
			(role) => role !== 'owner' || canManageProject
		)
	);
	let loadedProjectId = '';

	$effect(() => {
		if (!session.me || !projectId) return;
		if (loadedProjectId === projectId) return;
		loadedProjectId = projectId;
		void Promise.all([loadMembers(projectId), loadInvitations(projectId)]);
	});

	onDestroy(() => {
		if (copyTimer) clearTimeout(copyTimer);
	});

	async function loadMembers(targetProjectId = projectId, silent = false) {
		if (!targetProjectId) return;
		if (!silent) membersLoading = true;
		membersError = '';
		try {
			const res = await api(`/api/projects/${targetProjectId}/members`);
			if (!res.ok) {
				membersError = await responseError(res, 'Failed to load members');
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

	async function loadInvitations(targetProjectId = projectId, silent = false) {
		if (!targetProjectId) return;
		if (!silent) invitationsLoading = true;
		invitationsError = '';
		try {
			const res = await api(`/api/projects/${targetProjectId}/invitations`);
			if (!res.ok) {
				invitationsError = await responseError(res, 'Failed to load invitations');
				return;
			}
			const payload = (await res.json()) as { invitations: Invitation[] };
			invitations = payload.invitations;
		} catch {
			invitationsError = 'API unreachable';
		} finally {
			if (!silent) invitationsLoading = false;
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

	async function createInvitation(event: SubmitEvent) {
		event.preventDefault();
		if (!projectId) return;
		memberInviteBusy = true;
		memberInviteError = '';
		inviteCopyStatus = '';
		try {
			const res = await api(`/api/projects/${projectId}/invitations`, {
				method: 'POST',
				body: JSON.stringify({
					email: memberInviteEmail.trim(),
					role: memberInviteRole,
					expires_in_hours: memberInviteHours
				})
			});
			if (!res.ok) {
				memberInviteError = await responseError(res, 'Could not create invitation');
				return;
			}
			const payload = (await res.json()) as { invitation: Invitation; token: string };
			const url = `${window.location.origin}/invite/${encodeURIComponent(payload.token)}`;
			issuedInvite = { ...payload.invitation, token: payload.token, url };
			memberInviteEmail = '';
			await loadInvitations(projectId, true);
		} catch {
			memberInviteError = 'API unreachable';
		} finally {
			memberInviteBusy = false;
		}
	}

	async function revokeInvitation(invitation: Invitation) {
		if (!projectId) return;
		const confirmed = await confirmAction({
			title: 'Revoke invitation',
			message: `Revoke the invitation for ${invitation.email}?`,
			confirmLabel: 'Revoke',
			danger: true
		});
		if (!confirmed) return;
		invitationsError = '';
		try {
			const res = await api(`/api/projects/${projectId}/invitations/${invitation.id}`, {
				method: 'DELETE'
			});
			if (!res.ok && res.status !== 204) {
				invitationsError = await responseError(res, 'Could not revoke invitation');
				return;
			}
			if (issuedInvite?.id === invitation.id) issuedInvite = null;
			await loadInvitations(projectId, true);
		} catch {
			invitationsError = 'API unreachable';
		}
	}

	async function copyInviteLink() {
		if (!issuedInvite) return;
		try {
			await navigator.clipboard.writeText(issuedInvite.url);
			inviteCopyStatus = 'Copied';
		} catch {
			inviteCopyStatus = 'Copy failed';
		}
		if (copyTimer) clearTimeout(copyTimer);
		copyTimer = setTimeout(() => (inviteCopyStatus = ''), 2000);
	}
</script>

{#if !project}
	<div class="card empty">
		<h3>Project unavailable</h3>
		<p class="muted">Create a project first.</p>
		<a class="btn" href="/projects/new">Create project</a>
	</div>
{:else}
	<section class="section-head">
		<div>
			<h2>Members</h2>
			<p class="muted">People with access to {project.project_name}.</p>
		</div>
	</section>

	{#if membersError}
		<p class="error">{membersError}</p>
	{/if}

	<div class="card">
		<h3>Team</h3>
		{#if membersLoading && members.length === 0}
			<p class="muted">Loading…</p>
		{:else if members.length === 0}
			<p class="muted small">No members found.</p>
		{:else}
			<div class="list">
				{#each members as member (member.user_id)}
					<div class="list-row">
						<div class="member-main">
							<Avatar name={member.display_name || member.email} url={member.avatar_url} size={30} />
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
				{/each}
			</div>
		{/if}
	</div>

	{#if canManageMembers}
		<div class="card">
			<h3>Invite someone</h3>
			<form class="invite-form" onsubmit={createInvitation}>
				<label>
					Email
					<input
						type="email"
						required
						placeholder="teammate@example.com"
						bind:value={memberInviteEmail}
					/>
				</label>
				<div class="form-row">
					<label>
						Role
						<select bind:value={memberInviteRole}>
							{#each roleOptions as role}
								<option value={role}>{roleLabel(role)}</option>
							{/each}
						</select>
					</label>
					<label>
						Invitation expires in
						<select bind:value={memberInviteHours}>
							<option value={24}>24 hours</option>
							<option value={168}>7 days</option>
							<option value={720}>30 days</option>
						</select>
					</label>
				</div>
				{#if memberInviteError}
					<p class="error">{memberInviteError}</p>
				{/if}
				<div>
					<button type="submit" disabled={memberInviteBusy}>
						{memberInviteBusy ? 'Creating…' : 'Create invitation'}
					</button>
				</div>
			</form>

			{#if issuedInvite}
				<div class="install-box">
					<div class="install-head">
						<strong>Invitation link</strong>
						<span class="muted small">For {issuedInvite.email}</span>
					</div>
					<pre class="command">{issuedInvite.url}</pre>
					<div class="install-actions">
						<button type="button" onclick={copyInviteLink}>
							{inviteCopyStatus || 'Copy link'}
						</button>
						<button type="button" class="secondary" onclick={() => (issuedInvite = null)}>
							Dismiss
						</button>
						<span class="muted small">
							Role: {roleLabel(issuedInvite.role)} · Expires {formatDateTime(
								issuedInvite.expires_at
							)}
						</span>
					</div>
				</div>
			{/if}
		</div>
	{/if}

	<div class="card">
		<h3>Pending invitations</h3>
		{#if invitationsError}
			<p class="error">{invitationsError}</p>
		{/if}
		{#if invitationsLoading && invitations.length === 0}
			<p class="muted">Loading…</p>
		{:else if invitations.length === 0}
			<p class="muted small">No pending invitations.</p>
		{:else}
			<div class="list">
				{#each invitations as invitation (invitation.id)}
					<div class="list-row">
						<div>
							<strong>{invitation.email}</strong>
							<p class="muted small">
								{roleLabel(invitation.role)} · Expires {formatDateTime(
									invitation.expires_at
								)}{#if invitation.expired} · expired{/if}
							</p>
						</div>
						{#if canManageMembers}
							<button class="danger small-btn" onclick={() => revokeInvitation(invitation)}>
								Revoke
							</button>
						{/if}
					</div>
				{/each}
			</div>
		{/if}
	</div>
{/if}
