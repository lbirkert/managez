<script lang="ts">
	import Logo from '#lib/Logo.svelte';
	import type { Snippet } from 'svelte';

	let { children }: { children: Snippet } = $props();
</script>

<main class="auth-main">
	<div class="card auth-card">
		<div class="auth-brand">
			<Logo size={38} />
			<div>
				<h1>lbirkert.com/managez</h1>
				<p class="auth-brand-sub">Host management</p>
			</div>
		</div>
		{@render children()}
	</div>
</main>
