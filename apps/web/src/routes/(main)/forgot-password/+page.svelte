<script lang="ts">
	import { page } from '$app/state';
	import AuthShell from '#lib/AuthShell.svelte';
	import { api, responseError } from '#lib/state.svelte.js';

	let email = $state(page.url.searchParams.get('email') ?? '');
	let busy = $state(false);
	let error = $state('');
	let message = $state('');

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = '';
		message = '';
		try {
			const res = await api('/api/auth/password/forgot', {
				method: 'POST',
				body: JSON.stringify({ email: email.trim() })
			});
			if (!res.ok) {
				error = await responseError(res, 'Could not request a password reset');
				return;
			}
			message =
				'If an account exists for that address, a password reset link has been sent. Check your inbox.';
		} catch {
			error = 'API unreachable';
		} finally {
			busy = false;
		}
	}
</script>

<AuthShell>
	<p class="auth-title">Reset your password</p>
	<form onsubmit={submit}>
		<p class="muted small">Enter your email address and we will send you a link to choose a new password.</p>
		<label>
			Email
			<input type="email" required bind:value={email} autocomplete="email" />
		</label>
		{#if error}
			<p class="error">{error}</p>
		{/if}
		{#if message}
			<p class="ok">{message}</p>
		{/if}
		<button type="submit" disabled={busy}>
			{busy ? 'Sending…' : 'Send reset link'}
		</button>
		<a class="link" href="/login">Back to sign in</a>
	</form>
</AuthShell>
