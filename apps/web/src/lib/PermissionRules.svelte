<script lang="ts">
	import { Check, Minus, X } from '@lucide/svelte';
	import { PERMISSION_OPTIONS, type PermissionRule } from '#lib/state.svelte.js';

	type Props = {
		rules: PermissionRule[];
		canEdit: boolean;
		onsave: (rules: PermissionRule[]) => Promise<string | null>;
		saveLabel?: string;
		disableNone?: boolean;
	};

	let {
		rules,
		canEdit,
		onsave,
		saveLabel = 'Save permissions',
		disableNone = false
	}: Props = $props();

	type TriState = 'none' | 'allow' | 'deny';

	let draft = $state<Record<string, TriState>>({});
	let busy = $state(false);
	let error = $state('');
	let saved = $state('');

	function buildDraft(source: PermissionRule[], noNone: boolean): Record<string, TriState> {
		const next: Record<string, TriState> = {};
		for (const option of PERMISSION_OPTIONS) {
			next[option.value] = noNone ? 'deny' : 'none';
		}
		for (const rule of source) {
			if (rule.permission in next) next[rule.permission] = rule.effect;
		}
		return next;
	}

	$effect(() => {
		draft = buildDraft(rules, disableNone);
		saved = '';
		error = '';
	});

	function setEffect(permission: string, effect: TriState) {
		draft = { ...draft, [permission]: effect };
		saved = '';
		error = '';
	}

	function dirty() {
		const source = buildDraft(rules, disableNone);
		return PERMISSION_OPTIONS.some((option) => source[option.value] !== draft[option.value]);
	}

	async function save() {
		if (busy) return;
		busy = true;
		error = '';
		saved = '';
		try {
			const next: PermissionRule[] = [];
			for (const option of PERMISSION_OPTIONS) {
				const effect = draft[option.value] ?? (disableNone ? 'deny' : 'none');
				if (effect !== 'none') {
					next.push({ permission: option.value, effect });
				}
			}
			const failure = await onsave(next);
			if (failure) {
				error = failure;
				return;
			}
			saved = 'Permissions saved.';
		} finally {
			busy = false;
		}
	}
</script>

<div class="permission-rules">
	<div class="permission-grid" class:readonly={!canEdit}>
		{#each PERMISSION_OPTIONS as option (option.value)}
			{@const effect = draft[option.value] ?? (disableNone ? 'deny' : 'none')}
			<div class="permission-grid-row">
				<div class="permission-grid-label">
					<strong>{option.label}</strong>
					<span class="muted small">{option.description}</span>
				</div>
				<div class="tri-state" role="group" aria-label={`${option.label} permission`}>
					<button
						type="button"
						class={`tri-option deny${effect === 'deny' ? ' active' : ''}`}
						aria-label={`Deny ${option.label}`}
						title="Deny"
						aria-pressed={effect === 'deny'}
						disabled={!canEdit}
						onclick={() => setEffect(option.value, 'deny')}
					>
						<X size={16} strokeWidth={2.4} aria-hidden="true" />
					</button>
					<button
						type="button"
						class={`tri-option none${effect === 'none' ? ' active' : ''}`}
						aria-label={`Inherit ${option.label}`}
						title={disableNone ? 'Base permissions must be explicitly set' : 'None'}
						aria-pressed={effect === 'none'}
						disabled={!canEdit || disableNone}
						onclick={() => setEffect(option.value, 'none')}
					>
						<Minus size={16} strokeWidth={2.4} aria-hidden="true" />
					</button>
					<button
						type="button"
						class={`tri-option allow${effect === 'allow' ? ' active' : ''}`}
						aria-label={`Allow ${option.label}`}
						title="Allow"
						aria-pressed={effect === 'allow'}
						disabled={!canEdit}
						onclick={() => setEffect(option.value, 'allow')}
					>
						<Check size={16} strokeWidth={2.4} aria-hidden="true" />
					</button>
				</div>
			</div>
		{/each}
	</div>

	{#if canEdit}
		<div class="permission-rules-actions">
			<button type="button" onclick={save} disabled={busy || !dirty()}>
				{busy ? 'Saving…' : saveLabel}
			</button>
			{#if error}
				<p class="error small">{error}</p>
			{/if}
			{#if saved}
				<p class="ok small">{saved}</p>
			{/if}
		</div>
	{/if}
</div>
