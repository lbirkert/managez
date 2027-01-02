<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import Popup from '#lib/Popup.svelte';
	import {
		api,
		defaultProjectHref,
		formatDateTime,
		loadMe,
		logout,
		responseError,
		session
	} from '#lib/state.svelte.js';

	type InvitationRole = { id: string | null; name: string };

	type InvitationPreview = {
		project_id: string;
		project_name: string;
		project_slug: string;
		icon_url?: string;
		kind: 'email' | 'link';
		email: string | null;
		role: string;
		roles: InvitationRole[];
		guest_joins_allowed: boolean;
		expires_at: string;
	};

	const token = $derived(page.params.token ?? '');

	let preview = $state<InvitationPreview | null>(null);
	let loading = $state(true);
	let error = $state('');
	let busy = $state(false);
	let displayName = $state('');
	let registerEmail = $state('');
	let password = $state('');
	let verificationSent = $state(false);
	let pendingEmail = $state('');
	let resendMessage = $state('');
	let resendError = $state('');
	let resendBusy = $state(false);
	let guestName = $state('');
	let guestBusy = $state(false);
	let guestDialogOpen = $state(false);
	let guestError = $state('');

	const inviteEmail = $derived(preview?.email ?? '');
	const isEmailInvite = $derived(preview?.kind === 'email');
	const canGuestJoin = $derived(
		preview?.kind === 'link' && preview.guest_joins_allowed
	);
	const roleNames = $derived(
		preview?.roles?.map((role) => role.name).filter(Boolean) ?? []
	);
	const signedInEmailMismatch = $derived(
		Boolean(
			session.me &&
				isEmailInvite &&
				inviteEmail &&
				session.me.user.email.toLowerCase() !== inviteEmail.toLowerCase()
		)
	);
	const signedInGuestBlocked = $derived(
		Boolean(session.me?.user.is_guest && !canGuestJoin)
	);

	$effect(() => {
		if (token) void loadInvitation(token);
	});

	async function loadInvitation(inviteToken: string) {
		loading = true;
		error = '';
		preview = null;
		verificationSent = false;
		try {
			const res = await api(`/api/invitations/${encodeURIComponent(inviteToken)}`);
			if (!res.ok) {
				error = await responseError(res, 'Invitation is invalid or has expired');
				return;
			}
			const payload = (await res.json()) as { invitation: InvitationPreview };
			preview = payload.invitation;
		} catch {
			error = 'API unreachable';
		} finally {
			loading = false;
		}
	}

	async function acceptInvitation() {
		if (!token) return;
		busy = true;
		error = '';
		try {
			const res = await api(`/api/invitations/${encodeURIComponent(token)}/accept`, {
				method: 'POST'
			});
			if (!res.ok) {
				error = await responseError(res, 'Could not accept invitation');
				return;
			}
			const payload = (await res.json()) as { project: { id: string } };
			await loadMe(true);
			await goto(`/projects/${payload.project.id}/machines`, { replaceState: true });
		} catch {
			error = 'API unreachable';
		} finally {
			busy = false;
		}
	}

	function openGuestDialog() {
		guestName = '';
		guestError = '';
		guestDialogOpen = true;
	}

	function closeGuestDialog() {
		if (guestBusy) return;
		guestDialogOpen = false;
		guestError = '';
	}

	async function joinAsGuest(event: SubmitEvent) {
		event.preventDefault();
		if (!token || guestBusy) return;
		const name = guestName.trim();
		if (!name) {
			guestError = 'Enter a display name to join as guest';
			return;
		}
		guestBusy = true;
		guestError = '';
		try {
			const guestRes = await api('/api/auth/guest', {
				method: 'POST',
				body: JSON.stringify({ display_name: name })
			});
			if (!guestRes.ok) {
				guestError = await responseError(guestRes, 'Guest access is unavailable');
				return;
			}
			const acceptRes = await api(`/api/invitations/${encodeURIComponent(token)}/accept`, {
				method: 'POST'
			});
			if (!acceptRes.ok) {
				guestError = await responseError(acceptRes, 'Could not accept invitation');
				return;
			}
			const payload = (await acceptRes.json()) as { project: { id: string } };
			await loadMe(true);
			await goto(`/projects/${payload.project.id}/machines`, { replaceState: true });
		} catch {
			guestError = 'API unreachable';
		} finally {
			guestBusy = false;
		}
	}

	async function registerWithInvitation(event: SubmitEvent) {
		event.preventDefault();
		if (!token) return;
		error = '';
		const email = isEmailInvite ? inviteEmail : registerEmail.trim();
		if (!isEmailInvite && !email) {
			error = 'Enter your email address';
			return;
		}
		if (password.length < 12) {
			error = 'Password must be at least 12 characters';
			return;
		}
		busy = true;
		try {
			const res = await api(`/api/invitations/${encodeURIComponent(token)}/register`, {
				method: 'POST',
				body: JSON.stringify({
					email: isEmailInvite ? undefined : email,
					display_name: displayName,
					password
				})
			});
			if (!res.ok) {
				error = await responseError(res, 'Could not create account');
				return;
			}
			const payload = (await res.json()) as {
				project: { id: string };
				verification_required?: boolean;
			};
			if (payload.verification_required) {
				pendingEmail = email;
				verificationSent = true;
				return;
			}
			await loadMe(true);
			await goto(`/projects/${payload.project.id}/machines`, { replaceState: true });
		} catch {
			error = 'API unreachable';
		} finally {
			busy = false;
		}
	}

	async function signOutAndAccept() {
		await logout();
		error = '';
	}

	async function resendVerification() {
		resendBusy = true;
		resendMessage = '';
		resendError = '';
		try {
			const res = await api('/api/auth/email/resend', {
				method: 'POST',
				body: JSON.stringify({ email: pendingEmail || inviteEmail })
			});
			if (!res.ok) {
				resendError = await responseError(res, 'Could not resend verification email');
				return;
			}
			resendMessage = 'Verification email sent.';
		} catch {
			resendError = 'API unreachable';
		} finally {
			resendBusy = false;
		}
	}

	function dismiss() {
		void goto(session.me ? defaultProjectHref(session.me) : '/login', { replaceState: true });
	}
</script>

<main class="auth-main">
	<div class="card invite-card">
		{#if loading && !preview}
			<p class="muted">Loading invitation…</p>
		{:else if !preview}
			<h2>Invitation unavailable</h2>
			<p class="error">{error || 'Invitation is invalid or has expired.'}</p>
			<button class="secondary" onclick={dismiss}>Dismiss</button>
		{:else}
			<h2>You're invited to {preview.project_name}</h2>
			<p class="muted">
				Join with
				{#if roleNames.length > 0}
					{roleNames.map((name) => `@${name}`).join(', ')}
				{:else}
					<strong>@{preview.role}</strong>
				{/if}.
				{#if isEmailInvite}
					This invitation was sent to <strong>{preview.email}</strong>.
				{:else}
					This invite link
					{#if preview.guest_joins_allowed}
						also allows guests to join.
					{:else}
						does not allow guests to join.
					{/if}
				{/if}
				It expires {formatDateTime(preview.expires_at)}.
			</p>

			{#if session.me}
				{#if signedInEmailMismatch}
					<p class="hint">
						This invitation is for {preview.email}, but you are signed in as
						{session.me.user.email}.
					</p>
					<div class="inline-actions">
						<button class="secondary" onclick={signOutAndAccept}>Sign out to accept</button>
						<button class="secondary" onclick={dismiss}>Dismiss</button>
					</div>
				{:else if signedInGuestBlocked}
					<p class="hint">This invitation does not allow guest accounts to join.</p>
					<div class="inline-actions">
						<button class="secondary" onclick={signOutAndAccept}>Sign out</button>
						<button class="secondary" onclick={dismiss}>Dismiss</button>
					</div>
				{:else}
					<p class="small">
						Signed in as {session.me.user.email}
						{#if session.me.user.is_guest} (guest){/if}.
					</p>
					{#if error}
						<p class="error">{error}</p>
					{/if}
					<div class="inline-actions">
						<button onclick={acceptInvitation} disabled={busy}>
							{busy ? 'Joining…' : 'Accept invitation'}
						</button>
						<button class="secondary" onclick={dismiss}>Not now</button>
					</div>
				{/if}
			{:else}
				{#if verificationSent}
					<p class="muted small">
						We sent a verification link to <strong>{pendingEmail || inviteEmail}</strong>. Verify
						your email address before signing in.
					</p>
					{#if resendMessage}
						<p class="ok">{resendMessage}</p>
					{/if}
					{#if resendError}
						<p class="error">{resendError}</p>
					{/if}
					<button class="secondary" onclick={resendVerification} disabled={resendBusy}>
						{resendBusy ? 'Sending…' : 'Resend verification email'}
					</button>
				{:else}
					{#if error}
						<p class="error">{error}</p>
					{/if}
					<form class="invite-register-form" onsubmit={registerWithInvitation}>
						{#if !isEmailInvite}
							<label>
								Email
								<input
									type="email"
									required
									bind:value={registerEmail}
									autocomplete="email"
								/>
							</label>
						{/if}
						<label>
							Display name
							<input type="text" required bind:value={displayName} autocomplete="name" />
						</label>
						<label>
							Password
							<input
								type="password"
								required
								minlength="12"
								bind:value={password}
								autocomplete="new-password"
							/>
						</label>
						<div>
							<button type="submit" disabled={busy || guestBusy}>
								{busy ? 'Joining…' : 'Create account & join'}
							</button>
						</div>
					</form>

					{#if canGuestJoin}
						<div class="auth-divider"><span>or</span></div>
						<button
							class="secondary"
							type="button"
							disabled={guestBusy || busy}
							onclick={openGuestDialog}
						>
							Join as guest
						</button>
					{/if}
				{/if}
				<p class="muted small">
					Already have an account?
					<a href={`/login?redirect=${encodeURIComponent(`/invite/${token}`)}`}>Sign in</a>
					, then accept the invitation.
				</p>
			{/if}
		{/if}
	</div>
</main>

<Popup
	open={guestDialogOpen}
	title="Join as guest"
	size="sm"
	onclose={closeGuestDialog}
>
	<form id="guest-join-form" class="popup-form" onsubmit={joinAsGuest}>
		<label>
			Display name
			<input
				type="text"
				required
				maxlength="64"
				bind:value={guestName}
				autocomplete="nickname"
			/>
		</label>
		{#if guestError}
			<p class="error">{guestError}</p>
		{/if}
	</form>
	{#snippet footer()}
		<button
			type="button"
			class="secondary small-btn"
			disabled={guestBusy}
			onclick={closeGuestDialog}
		>
			Cancel
		</button>
		<button type="submit" form="guest-join-form" class="small-btn" disabled={guestBusy || busy}>
			{guestBusy ? 'Joining…' : 'Join as guest'}
		</button>
	{/snippet}
</Popup>
