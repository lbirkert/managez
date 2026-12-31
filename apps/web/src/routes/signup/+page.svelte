<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import AuthShell from '#lib/AuthShell.svelte';
	import { api, defaultProjectHref, loadMe, responseError, session } from '#lib/state.svelte.js';

	let email = $state('');
	let password = $state('');
	let displayName = $state('');
	let projectName = $state('');
	let error = $state('');
	let busy = $state(false);
	let verificationSent = $state(false);
	let resendMessage = $state('');
	let resendError = $state('');
	let resendBusy = $state(false);

	const redirect = $derived.by(() => {
		const value = page.url.searchParams.get('redirect') ?? '';
		return value.startsWith('/') && !value.startsWith('//') ? value : '';
	});
	const loginHref = $derived(redirect ? `/login?redirect=${encodeURIComponent(redirect)}` : '/login');

	async function submitAuth(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = '';
		try {
			const res = await api('/api/auth/register', {
				method: 'POST',
				body: JSON.stringify({
					email: email.trim(),
					password,
					display_name: displayName.trim(),
					project_name: projectName.trim()
				})
			});
			if (!res.ok) {
				error = await responseError(res, 'Could not create account');
				return;
			}
			const payload = (await res.json()) as { verification_required?: boolean };
			if (payload.verification_required) {
				verificationSent = true;
				return;
			}
			await loadMe(true);
			await goto(redirect || defaultProjectHref(session.me), { replaceState: true });
		} catch {
			error = 'API unreachable';
		} finally {
			busy = false;
		}
	}

	async function resendVerification() {
		resendBusy = true;
		resendMessage = '';
		resendError = '';
		try {
			const res = await api('/api/auth/email/resend', {
				method: 'POST',
				body: JSON.stringify({ email: email.trim() })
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
</script>

<AuthShell>
	<p class="auth-title">Create an account and project</p>
	{#if verificationSent}
		<p class="muted small">
			We sent a verification link to <strong>{email}</strong>. Verify your email address before signing in.
		</p>
		{#if resendMessage}
			<p class="ok">{resendMessage}</p>
		{/if}
		{#if resendError}
			<p class="error">{resendError}</p>
		{/if}
		<button type="button" class="secondary" onclick={resendVerification} disabled={resendBusy}>
			{resendBusy ? 'Sending…' : 'Resend verification email'}
		</button>
		<a class="link" href={loginHref}>Back to sign in</a>
	{:else}
	<form onsubmit={submitAuth}>
		<label>
			Email
			<input type="email" required bind:value={email} autocomplete="email" />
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
		<label>
			Display name
			<input type="text" required bind:value={displayName} autocomplete="name" />
		</label>
		<label>
			Project name
			<input
				type="text"
				required
				maxlength="100"
				bind:value={projectName}
				autocomplete="organization"
			/>
		</label>
		{#if error}
			<p class="error">{error}</p>
		{/if}
		<button type="submit" disabled={busy}>
			{busy ? 'Creating…' : 'Create account'}
		</button>
		<a class="link" href={loginHref}>Already have an account? Sign in</a>
	</form>
	{/if}
</AuthShell>
