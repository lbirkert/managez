<script lang="ts">
	import { goto } from '$app/navigation';
	import { onMount } from 'svelte';
	import Avatar from '#lib/Avatar.svelte';
	import {
		api,
		createProject,
		loadMe,
		responseError,
		roleLabel,
		session
	} from '#lib/state.svelte.js';

	type ProjectItem = {
		id: string;
		name: string;
		slug: string;
		icon_url: string;
		role: string;
		permissions: string[];
		shared: boolean;
		dismissed: 'once' | 'always' | null;
	};

	let projects = $state<ProjectItem[]>([]);
	let loading = $state(true);
	let error = $state('');
	let busyId = $state('');
	let newName = $state('');
	let createBusy = $state(false);
	let createError = $state('');

	const active = $derived(projects.filter((project) => !project.dismissed));
	const dismissed = $derived(projects.filter((project) => project.dismissed));

	onMount(() => {
		void loadProjects();
	});

	async function loadProjects(silent = false) {
		if (!silent) loading = true;
		error = '';
		try {
			const res = await api('/api/projects');
			if (!res.ok) {
				error = await responseError(res, 'Could not load projects');
				return;
			}
			const payload = (await res.json()) as { projects: ProjectItem[] };
			projects = payload.projects;
		} catch {
			error = 'API unreachable';
		} finally {
			if (!silent) loading = false;
		}
	}

	async function submitCreate(event: SubmitEvent) {
		event.preventDefault();
		const name = newName.trim();
		if (!name || createBusy) return;
		createBusy = true;
		createError = '';
		const result = await createProject(name);
		createBusy = false;
		if ('error' in result) {
			createError = result.error;
			return;
		}
		newName = '';
		await goto(`/projects/${result.project.id}/machines`);
	}

	async function dismissProject(project: ProjectItem, mode: 'once' | 'always') {
		if (busyId) return;
		busyId = project.id;
		error = '';
		try {
			const res = await api(`/api/projects/${project.id}/dismiss`, {
				method: 'POST',
				body: JSON.stringify({ mode })
			});
			if (!res.ok) {
				error = await responseError(res, 'Could not dismiss project');
				return;
			}
			await loadProjects(true);
			await loadMe(true);
		} catch {
			error = 'API unreachable';
		} finally {
			busyId = '';
		}
	}

	async function undismissProject(project: ProjectItem) {
		if (busyId) return;
		busyId = project.id;
		error = '';
		try {
			const res = await api(`/api/projects/${project.id}/dismiss`, { method: 'DELETE' });
			if (!res.ok) {
				error = await responseError(res, 'Could not undismiss project');
				return;
			}
			await loadProjects(true);
			await loadMe(true);
		} catch {
			error = 'API unreachable';
		} finally {
			busyId = '';
		}
	}
</script>

<section class="section-head">
	<div>
		<h2>Projects</h2>
		<p class="muted">Projects group machines, permissions and provider connections.</p>
	</div>
	<div class="section-actions">
		<button type="button" class="secondary" onclick={() => loadProjects()} disabled={loading}>
			{loading ? 'Refreshing…' : 'Refresh'}
		</button>
	</div>
</section>

{#if !session.me?.user.is_guest}
	<form class="card project-create-form" onsubmit={submitCreate}>
		<label>
			New project name
			<input
				type="text"
				required
				maxlength="100"
				placeholder="e.g. Production"
				bind:value={newName}
				autocomplete="organization"
			/>
		</label>
		<button type="submit" disabled={createBusy}>
			{createBusy ? 'Creating…' : 'Create project'}
		</button>
		{#if createError}
			<p class="error">{createError}</p>
		{/if}
	</form>
{/if}

{#if error}
	<p class="error">{error}</p>
{/if}

{#if loading && projects.length === 0}
	<div class="card"><p class="muted">Loading projects…</p></div>
{:else}
	{#if active.length === 0}
		<div class="card empty">
			<h3>No projects yet</h3>
			<p class="muted">Create a project to start adding machines and permissions.</p>
		</div>
	{:else}
		<div class="project-cards">
			{#each active as project (project.id)}
				<div class="card project-card">
					<a class="project-card-main" href={`/projects/${project.id}/machines`}>
						<Avatar name={project.name} url={project.icon_url} size={34} />
						<span class="project-card-text">
							<strong>{project.name}</strong>
							<span class="muted small">{project.slug}</span>
						</span>
						<span class="badge">{roleLabel(project.role)}</span>
						{#if project.shared}
							<span class="badge">Shared</span>
						{/if}
					</a>
					{#if project.shared && !session.me?.user.is_guest}
						<div class="project-card-actions">
							<button
								type="button"
								class="secondary small-btn"
								disabled={busyId === project.id}
								onclick={() => dismissProject(project, 'once')}
							>
								Dismiss once
							</button>
							<button
								type="button"
								class="secondary small-btn"
								disabled={busyId === project.id}
								onclick={() => dismissProject(project, 'always')}
							>
								Dismiss always
							</button>
						</div>
					{/if}
				</div>
			{/each}
		</div>
	{/if}

	{#if dismissed.length > 0 && !session.me?.user.is_guest}
		<div class="card project-dismissed">
			<h3>Dismissed shared projects</h3>
			<div class="list">
				{#each dismissed as project (project.id)}
					<div class="list-row">
						<div class="member-main">
							<Avatar name={project.name} url={project.icon_url} size={28} />
							<div class="member-text">
								<strong>{project.name}</strong>
								<span class="muted small">
									Dismissed {project.dismissed === 'always' ? 'always' : 'for this session'}
								</span>
							</div>
						</div>
						<button
							type="button"
							class="secondary small-btn"
							disabled={busyId === project.id}
							onclick={() => undismissProject(project)}
						>
							Undismiss
						</button>
					</div>
				{/each}
			</div>
		</div>
	{/if}
{/if}

{#if session.me?.user.is_guest}
	<p class="hint">You are browsing as a guest. Projects shared with guests are listed above.</p>
{/if}
