<script lang="ts">
	import { X } from '@lucide/svelte';
	import type { Snippet } from 'svelte';

	type Props = {
		open: boolean;
		title: string;
		onclose: () => void;
		size?: 'sm' | 'md' | 'lg';
		class?: string;
		children: Snippet;
		footer?: Snippet;
	};

	let { open, title, onclose, size = 'md', class: className = '', children, footer }: Props =
		$props();

	function handleKeydown(event: KeyboardEvent) {
		if (open && event.key === 'Escape') {
			event.preventDefault();
			onclose();
		}
	}
</script>

<svelte:window onkeydown={handleKeydown} />

{#if open}
	<div
		class="modal-overlay"
		role="presentation"
		onclick={(event) => {
			if (event.target === event.currentTarget) onclose();
		}}
	>
		<div
			class={`modal popup popup-${size} ${className}`}
			role="dialog"
			aria-modal="true"
			aria-label={title}
			tabindex="-1"
		>
			<div class="modal-header">
				<div class="modal-title">
					<h3>{title}</h3>
				</div>
				<button
					type="button"
					class="popup-close"
					aria-label="Close popup"
					title="Close"
					onclick={onclose}
				>
					<X size={15} strokeWidth={2} aria-hidden="true" />
				</button>
			</div>
			<div class="popup-body">
				{@render children()}
			</div>
			{#if footer}
				<div class="popup-footer">
					{@render footer()}
				</div>
			{/if}
		</div>
	</div>
{/if}
