<script lang="ts">
	import { Check, Minus, X } from '@lucide/svelte';
	import { PERMISSION_OPTIONS, type PermissionOption, type PermissionRule } from '#lib/state.svelte.js';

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

	const categories = Array.from(
		PERMISSION_OPTIONS.reduce((groups, option) => {
			const existing = groups.get(option.category);
			if (existing) existing.push(option);
			else groups.set(option.category, [option]);
			return groups;
		}, new Map<string, PermissionOption[]>()),
		([name, options]) => ({ name, options })
	);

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

	function categoryEffect(options: PermissionOption[]): TriState | null {
		const effects = options.map(
			(option) => draft[option.value] ?? (disableNone ? 'deny' : 'none')
		);
		const first = effects[0];
		return first && effects.every((effect) => effect === first) ? first : null;
	}

	function setCategoryEffect(options: PermissionOption[], effect: TriState) {
		if (!canEdit || (disableNone && effect === 'none')) return;
		const next = { ...draft };
		for (const option of options) next[option.value] = effect;
		draft = next;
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
	{#snippet triState(
		label: string,
		effect: TriState | null,
		apply: (value: TriState) => void
	)}
		<div
			class="tri-state"
			class:mixed={effect === null}
			role="group"
			aria-label={label}
		>
			<button
				type="button"
				class={`tri-option deny${effect === 'deny' ? ' active' : ''}`}
				aria-label={`Deny ${label}`}
				title="Deny"
				aria-pressed={effect === 'deny'}
				disabled={!canEdit}
				onclick={() => apply('deny')}
			>
				<X size={16} strokeWidth={2.4} aria-hidden="true" />
			</button>
			<button
				type="button"
				class={`tri-option none${effect === 'none' ? ' active' : ''}`}
				aria-label={`Inherit ${label}`}
				title={disableNone ? 'Base permissions must be explicitly set' : 'None'}
				aria-pressed={effect === 'none'}
				disabled={!canEdit || disableNone}
				onclick={() => apply('none')}
			>
				<Minus size={16} strokeWidth={2.4} aria-hidden="true" />
			</button>
			<button
				type="button"
				class={`tri-option allow${effect === 'allow' ? ' active' : ''}`}
				aria-label={`Allow ${label}`}
				title="Allow"
				aria-pressed={effect === 'allow'}
				disabled={!canEdit}
				onclick={() => apply('allow')}
			>
				<Check size={16} strokeWidth={2.4} aria-hidden="true" />
			</button>
		</div>
	{/snippet}

	<div class="permission-grid" class:readonly={!canEdit}>
		{#each categories as category (category.name)}
			{@const categoryState = categoryEffect(category.options)}
			<section class="permission-category">
				<div class="permission-category-head">
					<h4>{category.name}</h4>
					{@render triState(`${category.name} category permissions`, categoryState, (value) =>
						setCategoryEffect(category.options, value)
					)}
				</div>
				{#each category.options as option (option.value)}
					{@const effect = draft[option.value] ?? (disableNone ? 'deny' : 'none')}
					<div class="permission-grid-row">
						<div class="permission-grid-label">
							<strong>{option.label}</strong>
							<span class="muted small">{option.description}</span>
						</div>
						{@render triState(`${option.label} permission`, effect, (value) =>
							setEffect(option.value, value)
						)}
					</div>
				{/each}
			</section>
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
