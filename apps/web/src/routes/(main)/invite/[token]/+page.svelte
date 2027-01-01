<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import {
		api,
		defaultProjectHref,
		formatDateTime,
		loadMe,
		logout,
		responseError,
		roleLabel,
		session
	} from '#lib/state.svelte.js';

	type InvitationPreview = {
		project_id: string;
		project_name: string;
		project_slug: string;
		email: string;
		role: string;
		expires_at: string;
	};

	const token = $derived(page.params.token ?? '');

	let preview = $state<InvitationPreview | null>(null);
	let loading = $state(true);
	let error = $state('');
	let busy = $state(false);
	let displayName = $state('');
	let password = $state('');
	let verificationSent = $state(false);
	let resendMessage = $state('');
	let resendError = $state('');
	let resendBusy = $state(false);

	$effect(() => {
		if (token) void loadInvitation(token);
	});

	async function loadInvitation(inviteToken: string) {
		loading = true;
		error = '';
		preview = null;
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

	async function registerWithInvitation(event: SubmitEvent) {
		event.preventDefault();
		if (!token) return;
		error = '';
		if (password.length < 12) {
			error = 'Password must be at least 12 characters';
			return;
		}
		busy = true;
		try {
			const res = await api(`/api/invitations/${encodeURIComponent(token)}/register`, {
				method: 'POST',
				body: JSON.stringify({ display_name: displayName, password })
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
				body: JSON.stringify({ email: preview?.email })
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
				Join as <strong>{roleLabel(preview.role)}</strong>. This invitation was sent to
				<strong>{preview.email}</strong> and expires {formatDateTime(preview.expires_at)}.
			</p>

			{#if session.me}
				{#if session.me.user.email.toLowerCase() === preview.email.toLowerCase()}
					<p class="small">Signed in as {session.me.user.email}.</p>
					{#if error}
						<p class="error">{error}</p>
					{/if}
					<div class="inline-actions">
						<button onclick={acceptInvitation} disabled={busy}>
							{busy ? 'Joining…' : 'Accept invitation'}
						</button>
						<button class="secondary" onclick={dismiss}>Not now</button>
					</div>
				{:else}
					<p class="hint">
						This invitation is for {preview.email}, but you are signed in as
						{session.me.user.email}.
					</p>
					<div class="inline-actions">
						<button class="secondary" onclick={signOutAndAccept}>Sign out to accept</button>
						<button class="secondary" onclick={dismiss}>Dismiss</button>
					</div>
				{/if}
			{:else}
				{#if verificationSent}
					<p class="muted small">
						We sent a verification link to <strong>{preview.email}</strong>. Verify your email
						address before signing in.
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
				<form class="invite-register-form" onsubmit={registerWithInvitation}>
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
					{#if error}
						<p class="error">{error}</p>
					{/if}
					<div>
						<button type="submit" disabled={busy}>
							{busy ? 'Joining…' : 'Create account & join'}
						</button>
					</div>
				</form>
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
