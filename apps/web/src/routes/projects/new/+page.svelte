<script lang="ts">
	import { goto } from '$app/navigation';
	import { createProject, session } from '#lib/state.svelte.js';

	let name = $state('');
	let busy = $state(false);
	let error = $state('');

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		if (!name.trim()) return;
		busy = true;
		error = '';
		const result = await createProject(name.trim());
		busy = false;
		if ('error' in result) {
			error = result.error;
			return;
		}
		await goto(`/projects/${result.project.id}/machines`);
	}
</script>

<section class="section-head">
	<div>
		<h2>New project</h2>
		<p class="muted">Projects group machines, providers, and team members.</p>
	</div>
</section>

<div class="card">
	<form class="project-settings-form" onsubmit={submit}>
		<label>
			Project name
			<input
				type="text"
				required
				maxlength="100"
				placeholder="e.g. Production"
				bind:value={name}
				autocomplete="organization"
			/>
		</label>
		{#if error}
			<p class="error">{error}</p>
		{/if}
		<div class="inline-actions">
			<button type="submit" disabled={busy}>
				{busy ? 'Creating…' : 'Create project'}
			</button>
			{#if session.me?.projects.length}
				<a class="btn secondary" href="/">Cancel</a>
			{/if}
		</div>
	</form>
</div>
