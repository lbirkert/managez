<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import AuthShell from '#lib/AuthShell.svelte';
	import { api, defaultProjectHref, loadMe, responseError, session } from '#lib/state.svelte.js';

	let email = $state('');
	let password = $state('');
	let error = $state('');
	let busy = $state(false);

	const redirect = $derived.by(() => {
		const value = page.url.searchParams.get('redirect') ?? '';
		return value.startsWith('/') && !value.startsWith('//') ? value : '';
	});
	const signupHref = $derived(redirect ? `/signup?redirect=${encodeURIComponent(redirect)}` : '/signup');

	async function submitAuth(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = '';
		try {
			const res = await api('/api/auth/login', {
				method: 'POST',
				body: JSON.stringify({ email: email.trim(), password })
			});
			if (!res.ok) {
				error = await responseError(res, 'Could not sign in');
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
</script>

<AuthShell>
	<p class="auth-title">Sign in to your account</p>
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
				autocomplete="current-password"
			/>
		</label>
		{#if error}
			<p class="error">{error}</p>
		{/if}
		<button type="submit" disabled={busy}>
			{busy ? 'Signing in…' : 'Sign in'}
		</button>
		<a class="link" href={signupHref}>Need an account? Register</a>
	</form>
</AuthShell>
