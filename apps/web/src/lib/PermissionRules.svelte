<script lang="ts">
	import {
		PERMISSION_OPTIONS,
		type PermissionRule
	} from '#lib/state.svelte.js';

	type Props = {
		rules: PermissionRule[];
		canEdit: boolean;
		onsave: (rules: PermissionRule[]) => Promise<string | null>;
		saveLabel?: string;
	};

	let { rules, canEdit, onsave, saveLabel = 'Save permissions' }: Props = $props();

	type TriState = 'none' | 'allow' | 'deny';

	let draft = $state<Record<string, TriState>>({});
	let busy = $state(false);
	let error = $state('');
	let saved = $state('');

	function buildDraft(source: PermissionRule[]): Record<string, TriState> {
		const next: Record<string, TriState> = {};
		for (const option of PERMISSION_OPTIONS) next[option.value] = 'none';
		for (const rule of source) {
			if (rule.permission in next) next[rule.permission] = rule.effect;
		}
		return next;
	}

	$effect(() => {
		draft = buildDraft(rules);
		saved = '';
	});

	function setEffect(permission: string, effect: TriState) {
		draft = { ...draft, [permission]: effect };
		saved = '';
		error = '';
	}

	function dirty() {
		const source = buildDraft(rules);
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
				const effect = draft[option.value] ?? 'none';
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
			{@const effect = draft[option.value] ?? 'none'}
			<div class="permission-grid-row">
				<div class="permission-grid-label">
					<strong>{option.label}</strong>
					<span class="muted small">{option.description}</span>
				</div>
				{#if canEdit}
					<div class="tri-state" role="group" aria-label={`${option.label} permission`}>
						<button
							type="button"
							class={`tri-option deny${effect === 'deny' ? ' active' : ''}`}
							aria-pressed={effect === 'deny'}
							onclick={() => setEffect(option.value, effect === 'deny' ? 'none' : 'deny')}
						>
							Deny
						</button>
						<button
							type="button"
							class={`tri-option allow${effect === 'allow' ? ' active' : ''}`}
							aria-pressed={effect === 'allow'}
							onclick={() => setEffect(option.value, effect === 'allow' ? 'none' : 'allow')}
						>
							Allow
						</button>
						<button
							type="button"
							class={`tri-option none${effect === 'none' ? ' active' : ''}`}
							aria-pressed={effect === 'none'}
							onclick={() => setEffect(option.value, 'none')}
						>
							None
						</button>
					</div>
				{:else}
					<span class={`badge rule-effect ${effect === 'none' ? 'none' : effect}`}>
						{effect === 'none' ? 'Inherited' : effect === 'allow' ? 'Allow' : 'Deny'}
					</span>
				{/if}
			</div>
		{/each}
	</div>

	{#if canEdit}
		<div class="permission-rules-actions">
			<button type="button" onclick={save} disabled={busy || !dirty()}>
				{busy ? 'Saving…' : saveLabel}
			</button>
			<span class="muted small">
				None inherits from lower-precedence rules. Higher roles override lower roles.
			</span>
		</div>
		{#if error}
			<p class="error small">{error}</p>
		{/if}
		{#if saved}
			<p class="ok small">{saved}</p>
		{/if}
	{/if}
</div>
