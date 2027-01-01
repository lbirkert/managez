<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import AuthShell from '#lib/AuthShell.svelte';
	import { api, defaultProjectHref, loadMe, responseError, session } from '#lib/state.svelte.js';

	const token = $derived(page.params.token ?? '');

	let password = $state('');
	let confirmPassword = $state('');
	let busy = $state(false);
	let error = $state('');

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		error = '';
		if (password.length < 12) {
			error = 'Password must be at least 12 characters';
			return;
		}
		if (password !== confirmPassword) {
			error = 'Passwords do not match';
			return;
		}
		busy = true;
		try {
			const res = await api('/api/auth/password/reset', {
				method: 'POST',
				body: JSON.stringify({ token, new_password: password })
			});
			if (!res.ok) {
				error = await responseError(res, 'Could not reset password');
				return;
			}
			await loadMe(true);
			await goto(defaultProjectHref(session.me), { replaceState: true });
		} catch {
			error = 'API unreachable';
		} finally {
			busy = false;
		}
	}
</script>

<AuthShell>
	<p class="auth-title">Choose a new password</p>
	<form onsubmit={submit}>
		<label>
			New password
			<input
				type="password"
				required
				minlength="12"
				bind:value={password}
				autocomplete="new-password"
			/>
		</label>
		<label>
			Confirm new password
			<input
				type="password"
				required
				minlength="12"
				bind:value={confirmPassword}
				autocomplete="new-password"
			/>
		</label>
		{#if error}
			<p class="error">{error}</p>
		{/if}
		<button type="submit" disabled={busy}>
			{busy ? 'Saving…' : 'Reset password'}
		</button>
		<a class="link" href="/login">Back to sign in</a>
	</form>
</AuthShell>
