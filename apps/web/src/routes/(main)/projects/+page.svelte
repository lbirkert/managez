<script lang="ts">
	import { goto } from '$app/navigation';
	import { Plus } from '@lucide/svelte';
	import { onMount } from 'svelte';
	import Avatar from '#lib/Avatar.svelte';
	import Popup from '#lib/Popup.svelte';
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
	let createDialogOpen = $state(false);
	let searchQuery = $state('');

	const searchTerm = $derived(searchQuery.trim().toLowerCase());
	const active = $derived(
		projects.filter(
			(project) =>
				!project.dismissed &&
				(!searchTerm ||
					project.name.toLowerCase().includes(searchTerm) ||
					project.slug.toLowerCase().includes(searchTerm))
		)
	);
	const dismissed = $derived(
		projects.filter(
			(project) =>
				project.dismissed &&
				(!searchTerm ||
					project.name.toLowerCase().includes(searchTerm) ||
					project.slug.toLowerCase().includes(searchTerm))
		)
	);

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

	function openCreateDialog() {
		newName = '';
		createError = '';
		createDialogOpen = true;
	}

	function closeCreateDialog() {
		if (createBusy) return;
		createDialogOpen = false;
		createError = '';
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
		createError = '';
		createDialogOpen = false;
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
	</div>
	<div class="section-actions">
		<input
			class="search-input projects-search"
			type="search"
			placeholder="Search projects"
			aria-label="Search projects"
			bind:value={searchQuery}
		/>
		<button type="button" class="secondary" onclick={() => loadProjects()} disabled={loading}>
			{loading ? 'Refreshing…' : 'Refresh'}
		</button>
		{#if !session.me?.user.is_guest}
			<button type="button" onclick={openCreateDialog}>
				<Plus size={14} strokeWidth={2.4} aria-hidden="true" />
				Create
			</button>
		{/if}
	</div>
</section>

{#if error}
	<p class="error">{error}</p>
{/if}

{#if loading && projects.length === 0}
	<div class="card"><p class="muted">Loading projects…</p></div>
{:else}
	{#if active.length === 0}
		<div class="card empty">
			<h3>{searchTerm ? 'No matching projects' : 'No projects yet'}</h3>
			{#if !searchTerm}
				<p class="muted">Create a project to start adding machines and permissions.</p>
			{/if}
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

<Popup
	open={createDialogOpen}
	title="Create project"
	size="sm"
	onclose={closeCreateDialog}
>
	<form
		id="create-project-form"
		class="popup-form"
		onsubmit={(event) => {
			event.preventDefault();
			void submitCreate(event);
		}}
	>
		<label>
			Project name
			<input
				type="text"
				required
				maxlength="100"
				placeholder="e.g. Production"
				bind:value={newName}
				autocomplete="organization"
			/>
		</label>
		{#if createError}
			<p class="error small">{createError}</p>
		{/if}
	</form>
	{#snippet footer()}
		<button
			type="button"
			class="secondary small-btn"
			disabled={createBusy}
			onclick={closeCreateDialog}
		>
			Cancel
		</button>
		<button
			type="submit"
			form="create-project-form"
			class="small-btn"
			disabled={createBusy || !newName.trim()}
		>
			{createBusy ? 'Creating…' : 'Create project'}
		</button>
	{/snippet}
</Popup>
