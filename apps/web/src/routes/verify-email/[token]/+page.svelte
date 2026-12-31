<script lang="ts">
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import AuthShell from '#lib/AuthShell.svelte';
	import { api, responseError } from '#lib/state.svelte.js';

	let busy = $state(true);
	let error = $state('');
	let done = $state(false);

	onMount(async () => {
		const token = page.params.token ?? '';
		try {
			const res = await api('/api/auth/email/verify', {
				method: 'POST',
				body: JSON.stringify({ token })
			});
			if (!res.ok) {
				error = await responseError(res, 'Could not verify email address');
				return;
			}
			done = true;
		} catch {
			error = 'API unreachable';
		} finally {
			busy = false;
		}
	});
</script>

<AuthShell>
	<p class="auth-title">Verify email address</p>
	{#if busy}
		<p class="muted">Verifying…</p>
	{:else if done}
		<p class="ok">Your email address has been verified. You can now sign in.</p>
		<a class="button-link" href="/login">Sign in</a>
	{:else}
		<p class="error">{error}</p>
		<a class="link" href="/login">Back to sign in</a>
	{/if}
</AuthShell>
