<script lang="ts">
	type Props = {
		name: string;
		iconUrl?: string | null;
		size?: number;
	};

	let { name, iconUrl, size = 20 }: Props = $props();
	let failed = $state(false);
	const initial = $derived((name.trim()[0] ?? '?').toUpperCase());
	const hue = $derived.by(() => {
		let hash = 0;
		for (const char of name) {
			hash = (hash * 31 + char.codePointAt(0)!) >>> 0;
		}
		return hash % 360;
	});

	$effect(() => {
		iconUrl;
		failed = false;
	});
</script>

<span
	class="project-icon"
	style={`--project-icon-size: ${size}px; --avatar-hue: ${hue}`}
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
	}

	.project-icon-fallback {
		display: grid;
		place-items: center;
		width: 100%;
		height: 100%;
		background: hsl(var(--avatar-hue) 55% 88%);
		color: hsl(var(--avatar-hue) 55% 25%);
		text-transform: uppercase;
	}
</style>
