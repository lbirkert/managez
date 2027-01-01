<script lang="ts">
	import {
		PERMISSION_OPTIONS,
		permissionLabel,
		type PermissionRule
	} from '#lib/state.svelte.js';

	type Props = {
		rules: PermissionRule[];
		canEdit: boolean;
		onsave: (rules: PermissionRule[]) => Promise<string | null>;
		saveLabel?: string;
	};

	let { rules, canEdit, onsave, saveLabel = 'Save rules' }: Props = $props();

	let draft = $state<PermissionRule[]>([]);
	let newPermission = $state(PERMISSION_OPTIONS[0].value);
	let newEffect = $state<'allow' | 'deny'>('allow');
	let busy = $state(false);
	let error = $state('');
	let saved = $state('');

	$effect(() => {
		draft = rules.map((rule) => ({ ...rule }));
		saved = '';
	});

	function addRule() {
		saved = '';
		error = '';
		draft = [...draft, { permission: newPermission, effect: newEffect }];
	}

	function removeRule(index: number) {
		saved = '';
		error = '';
		draft = draft.filter((_, current) => current !== index);
	}

	function changeRulePermission(index: number, permission: string) {
		saved = '';
		draft = draft.map((rule, current) =>
			current === index ? { ...rule, permission } : rule
		);
	}

	function changeRuleEffect(index: number, effect: 'allow' | 'deny') {
		saved = '';
		draft = draft.map((rule, current) =>
			current === index ? { ...rule, effect } : rule
		);
	}

	async function save() {
		if (busy) return;
		busy = true;
		error = '';
		saved = '';
		try {
			const failure = await onsave(draft.map((rule) => ({ ...rule })));
			if (failure) {
				error = failure;
				return;
			}
			saved = 'Rules saved.';
		} finally {
			busy = false;
		}
	}
</script>

<div class="permission-rules">
	{#if draft.length === 0}
		<p class="muted small">No permission rules. The role defaults apply.</p>
	{:else}
		<div class="rule-list">
			{#each draft as rule, index (index)}
				<div class="rule-row">
					{#if canEdit}
						<select
							value={rule.permission}
							aria-label="Rule permission"
							onchange={(event) => changeRulePermission(index, event.currentTarget.value)}
						>
							{#each PERMISSION_OPTIONS as option (option.value)}
								<option value={option.value}>{option.label}</option>
							{/each}
						</select>
						<select
							value={rule.effect}
							aria-label="Rule effect"
							onchange={(event) =>
								changeRuleEffect(index, event.currentTarget.value as 'allow' | 'deny')}
						>
							<option value="allow">Allow</option>
							<option value="deny">Deny</option>
						</select>
						<button type="button" class="secondary small-btn" onclick={() => removeRule(index)}>
							Remove
						</button>
					{:else}
						<span class="rule-label">{permissionLabel(rule.permission)}</span>
						<span class={`badge rule-effect ${rule.effect}`}>{rule.effect}</span>
					{/if}
				</div>
			{/each}
		</div>
	{/if}

	{#if canEdit}
		<div class="rule-add">
			<select bind:value={newPermission} aria-label="New rule permission">
				{#each PERMISSION_OPTIONS as option (option.value)}
					<option value={option.value}>{option.label}</option>
				{/each}
			</select>
			<select bind:value={newEffect} aria-label="New rule effect">
				<option value="allow">Allow</option>
				<option value="deny">Deny</option>
			</select>
			<button type="button" class="secondary small-btn" onclick={addRule}>Add rule</button>
			<button type="button" class="small-btn" onclick={save} disabled={busy}>
				{busy ? 'Saving…' : saveLabel}
			</button>
		</div>
		{#if error}
			<p class="error small">{error}</p>
		{/if}
		{#if saved}
			<p class="ok small">{saved}</p>
		{/if}
	{/if}
</div>
