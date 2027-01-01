<script lang="ts">
	import { page } from '$app/state';
	import VSCodeWorkbench from '#lib/VSCodeWorkbench.svelte';

	const projectId = $derived(page.url.searchParams.get('projectId') ?? '');
	const agentId = $derived(page.url.searchParams.get('agentId') ?? '');
	const resourceId = $derived(page.url.searchParams.get('resourceId') ?? '');
	const canWrite = $derived(page.url.searchParams.get('canWrite') === '1');
	const label = $derived(page.url.searchParams.get('label') ?? 'Files');
	const missingTarget = $derived(!projectId || !agentId);
</script>

<svelte:head>
	<title>{label} — Files</title>
</svelte:head>

<div class="files-embed-page">
	{#if missingTarget}
		<div class="files-embed-error">Missing project or machine identifier.</div>
	{:else}
		<VSCodeWorkbench {projectId} {agentId} {resourceId} {canWrite} {label} />
	{/if}
</div>

<style>
	:global(html),
	:global(body) {
		margin: 0;
		padding: 0;
		width: 100%;
		height: 100%;
		overflow: hidden;
		background: #1e1e1e;
	}

	.files-embed-page {
		position: fixed;
		inset: 0;
		width: 100vw;
		height: 100vh;
		overflow: hidden;
		background: #1e1e1e;
	}

	.files-embed-error {
		display: flex;
		align-items: center;
		justify-content: center;
		width: 100%;
		height: 100%;
		color: #f48771;
		font-family: var(--font-sans, system-ui, sans-serif);
		font-size: 0.85rem;
	}
</style>
