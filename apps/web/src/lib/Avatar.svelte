<script lang="ts">
	import { resolveAssetUrl } from '#lib/state.svelte.js';

	type Props = {
		name: string;
		url?: string | null;
		size?: number;
	};

	let { name, url, size = 32 }: Props = $props();
	let failed = $state(false);

	const initials = $derived.by(() => {
		const parts = name.trim().split(/\s+/).filter(Boolean);
		if (parts.length === 0) return '?';
		return parts
			.slice(0, 2)
			.map((part) => part[0]?.toUpperCase() ?? '')
			.join('');
	});

	const hue = $derived.by(() => {
		let hash = 0;
		for (const char of name) {
			hash = (hash * 31 + char.codePointAt(0)!) >>> 0;
		}
		return hash % 360;
	});

	const resolvedUrl = $derived(resolveAssetUrl(url));

	$effect(() => {
		resolvedUrl;
		failed = false;
	});
</script>

<span
	class="entity-avatar"
	style={`--avatar-size: ${size}px; --avatar-hue: ${hue}`}
	title={name}
	aria-hidden="true"
>
	{#if resolvedUrl && !failed}
		<img
			src={resolvedUrl}
			alt=""
			loading="lazy"
			referrerpolicy="no-referrer"
			onerror={() => (failed = true)}
		/>
	{:else}
		<span class="entity-avatar-initials">{initials}</span>
	{/if}
</span>
