<script lang="ts">
	import Popup from '#lib/Popup.svelte';
	import { confirmState, resolveConfirm } from '#lib/confirm.svelte.js';

	const current = $derived(confirmState.current);
</script>

<Popup
	open={Boolean(current)}
	title={current?.title ?? ''}
	onclose={() => resolveConfirm(false)}
	size="sm"
>
	{#if current}
		<p class="confirm-message">{current.message}</p>
	{/if}
	{#snippet footer()}
		<button type="button" class="secondary" onclick={() => resolveConfirm(false)}>
			{current?.cancelLabel ?? 'Cancel'}
		</button>
		<button
			type="button"
			class={current?.danger ? 'danger' : ''}
			onclick={() => resolveConfirm(true)}
		>
			{current?.confirmLabel ?? 'Confirm'}
		</button>
	{/snippet}
</Popup>
