<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { defaultProjectHref, session } from '#lib/state.svelte.js';

	$effect(() => {
		const invite = page.url.searchParams.get('invite');
		if (invite) {
			void goto(`/invite/${encodeURIComponent(invite)}`, { replaceState: true });
			return;
		}
		if (session.loading) return;
		if (!session.me) {
			void goto('/login', { replaceState: true });
			return;
		}
		void goto(defaultProjectHref(session.me), { replaceState: true });
	});
</script>

<main class="auth-main">
	<div class="loading-state">
		<p class="muted">{session.error || 'Redirecting…'}</p>
	</div>
</main>
