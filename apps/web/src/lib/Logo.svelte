<script lang="ts">
	let { size = 30 }: { size?: number } = $props();
</script>

<svg
	class="mangez-logo"
	width={size}
	height={size}
	viewBox="0 0 64 64"
	fill="none"
	role="img"
	aria-label="mangez"
>
	<rect x="1.5" y="1.5" width="61" height="61" rx="4" fill="var(--inverse-bg)" />
	<path
		d="M11 48V16h9l12 14.5L44 16h9v32h-8V29.5L32 44 19 29.5V48h-8Z"
		fill="var(--text-inverse)"
	/>
	<rect x="29" y="7" width="6" height="5" fill="var(--text-inverse)" />
</svg>

<style>
	.mangez-logo {
		display: block;
		flex: none;
	}
</style>
