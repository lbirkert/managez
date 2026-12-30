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
	<rect x="1" y="1" width="62" height="62" rx="4" fill="var(--inverse-bg)" />
	<circle cx="32" cy="32" r="12.5" fill="none" stroke="var(--text-inverse)" stroke-width="3" />
	<circle cx="32" cy="32" r="6" fill="none" stroke="var(--text-inverse)" stroke-width="2" />
	<path
		d="M7 10H9.2V24H10.9V10H13.1V24H14.8V10H17V26L14.8 29V54H9.2V29L7 26Z"
		fill="var(--text-inverse)"
	/>
	<path
		d="M48 54V34L46 30V12L52 8L56 12V28L54 32V54H48Z"
		fill="var(--text-inverse)"
	/>
	<circle cx="39" cy="20" r="4" fill="var(--inverse-bg)" />
	<circle cx="44" cy="24" r="3.2" fill="var(--inverse-bg)" />
</svg>

<style>
	.mangez-logo {
		display: block;
		flex: none;
	}
</style>
