<script lang="ts">
	type Props = {
		name: string;
		iconUrl?: string | null;
		size?: number;
	};

	let { name, iconUrl, size = 20 }: Props = $props();
	let failed = $state(false);
	const initial = $derived((name.trim()[0] ?? '?').toUpperCase());

	$effect(() => {
		iconUrl;
		failed = false;
	});
</script>

<span
	class="project-icon"
	style={`--project-icon-size: ${size}px`}
	aria-hidden="true"
>
	{#if iconUrl && !failed}
		<img
			src={iconUrl}
			alt=""
			loading="lazy"
			referrerpolicy="no-referrer"
			onerror={() => (failed = true)}
		/>
	{:else}
		<span class="project-icon-fallback">{initial}</span>
	{/if}
</span>

<style>
	.project-icon {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		flex: none;
		width: var(--project-icon-size);
		height: var(--project-icon-size);
		overflow: hidden;
		border-radius: 3px;
		background: var(--surface-2);
		color: var(--text-2);
		font-size: calc(var(--project-icon-size) * 0.5);
		font-weight: 600;
		line-height: 1;
	}

	.project-icon img {
		display: block;
		width: 100%;
		height: 100%;
		object-fit: cover;
		filter: grayscale(1);
	}

	.project-icon-fallback {
		text-transform: uppercase;
	}
</style>
