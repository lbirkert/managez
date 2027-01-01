<script lang="ts">
	import { onDestroy } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import Avatar from '#lib/Avatar.svelte';
	import AvatarControls from '#lib/AvatarControls.svelte';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import {
		api,
		defaultProjectHref,
		hasPermission,
		loadMe,
		responseError,
		roleLabel,
		session,
		setProjectIcon
	} from '#lib/state.svelte.js';

	const projectId = $derived(page.params.projectId ?? '');
	const project = $derived(
		session.me?.projects.find((item) => item.project_id === projectId) ?? null
	);
	const canManageProject = $derived(hasPermission(project, 'project.manage'));

	let nameDraft = $state('');
	let nameFocused = $state(false);
	let nameBusy = $state(false);
	let nameError = $state('');
	let nameTimer: ReturnType<typeof setTimeout> | undefined;
	let nameBase = '';
	let lastProjectId = '';
	let projectDeleteBusy = $state(false);
	let projectDeleteError = $state('');

	$effect(() => {
		if (!project) return;
		if (project.project_id !== lastProjectId) {
			lastProjectId = project.project_id;
			nameDraft = project.project_name;
			nameBase = project.project_name;
			nameError = '';
			projectDeleteError = '';
		} else if (!nameFocused && !nameBusy && nameBase !== project.project_name) {
			nameBase = project.project_name;
			nameDraft = project.project_name;
		}
	});

	onDestroy(() => {
		if (nameTimer) clearTimeout(nameTimer);
	});

	function scheduleNameSave() {
		if (nameTimer) clearTimeout(nameTimer);
		nameTimer = setTimeout(() => {
			nameTimer = undefined;
			void saveProjectName();
		}, 700);
	}

	async function saveProjectName() {
		if (!project || !projectId || nameBusy || !canManageProject) return;
		if (nameTimer) {
			clearTimeout(nameTimer);
			nameTimer = undefined;
		}
		const nextName = nameDraft.trim();
		if (nextName === project.project_name) {
			nameDraft = project.project_name;
			nameError = '';
			return;
		}
		if (!nextName) {
			nameError = 'Project name cannot be empty.';
			return;
		}
		if (nextName.length > 100) {
			nameError = 'Project name must be at most 100 characters.';
			return;
		}
		nameBusy = true;
		nameError = '';
		try {
			const res = await api(`/api/projects/${projectId}`, {
				method: 'PATCH',
				body: JSON.stringify({ name: nextName })
			});
			if (!res.ok) {
				nameError = await responseError(res, 'Could not rename project');
				return;
			}
			nameDraft = nextName;
			nameBase = nextName;
			await loadMe(true);
		} catch {
			nameError = 'API unreachable';
		} finally {
			nameBusy = false;
		}
	}

	function handleNameBlur() {
		nameFocused = false;
		if (nameTimer) {
			clearTimeout(nameTimer);
			nameTimer = undefined;
		}
		if (!nameDraft.trim()) {
			nameDraft = project?.project_name ?? '';
			nameError = '';
			return;
		}
		void saveProjectName();
	}

	function handleNameKeydown(event: KeyboardEvent) {
		if (event.key === 'Enter') {
			event.preventDefault();
			event.currentTarget instanceof HTMLElement && event.currentTarget.blur();
		} else if (event.key === 'Escape') {
			event.preventDefault();
			nameDraft = project?.project_name ?? '';
			nameError = '';
			if (event.currentTarget instanceof HTMLElement) event.currentTarget.blur();
		}
	}

	async function deleteProject() {
		if (!project || !projectId) return;
		const confirmed = await confirmAction({
			title: 'Delete project',
			message: `Delete project "${project.project_name}" and all of its machines and invitations?`,
			confirmLabel: 'Delete project',
			danger: true
		});
		if (!confirmed) return;
		projectDeleteBusy = true;
		projectDeleteError = '';
		try {
			const res = await api(`/api/projects/${projectId}`, { method: 'DELETE' });
			if (!res.ok && res.status !== 204) {
				projectDeleteError = await responseError(res, 'Could not delete project');
				return;
			}
			await loadMe(true);
			await goto(defaultProjectHref(session.me), { replaceState: true });
		} catch {
			projectDeleteError = 'API unreachable';
		} finally {
			projectDeleteBusy = false;
		}
	}
</script>

{#if !project}
	<div class="card empty">
		<h3>Project unavailable</h3>
		<p class="muted">Create a project first.</p>
		<a class="btn" href="/projects">Back to projects</a>
	</div>
{:else}
	<section class="section-head">
		<div>
			<div class="machine-title">
				<Avatar name={project.project_name} url={project.icon_url} size={34} />
				{#if canManageProject}
					<input
						class="machine-title-input"
						type="text"
						maxlength="100"
						aria-label="Project name"
						spellcheck="false"
						value={nameDraft}
						onfocus={() => {
							nameFocused = true;
							nameError = '';
						}}
						oninput={(event) => {
							nameDraft = event.currentTarget.value;
							scheduleNameSave();
						}}
						onblur={handleNameBlur}
						onkeydown={handleNameKeydown}
					/>
				{:else}
					<h2>{project.project_name}</h2>
				{/if}
			</div>
			<p class="muted">Project settings and access.</p>
			{#if nameError}
				<p class="error small">{nameError}</p>
			{/if}
		</div>
	</section>

	{#if canManageProject}
		<div class="card">
			<h3>Project icon</h3>
			<AvatarControls
				kind="project"
				ownerId={project.project_id}
				name={project.project_name}
				url={project.icon_url}
				onchange={(url) => setProjectIcon(project.project_id, url)}
			/>
		</div>
	{/if}

	<div class="card">
		<h3>Details</h3>
		<div class="meta-grid">
			<div>
				<span class="meta-label">Project ID</span>
				<code>{project.project_id}</code>
			</div>
			<div>
				<span class="meta-label">Slug</span>
				<code>{project.project_slug}</code>
			</div>
			<div>
				<span class="meta-label">Your role</span>
				<span class="badge">{roleLabel(project.role)}</span>
			</div>
		</div>
	</div>

	{#if canManageProject}
		<div class="card">
			<h3>Danger zone</h3>
			<div class="danger-zone">
				<p class="muted small">
					Deleting the project also removes its machines, invitations, and audit history.
				</p>
				{#if projectDeleteError}
					<p class="error">{projectDeleteError}</p>
				{/if}
				<button class="danger" onclick={deleteProject} disabled={projectDeleteBusy}>
					{projectDeleteBusy ? 'Deleting…' : 'Delete project'}
				</button>
			</div>
		</div>
	{:else}
		<p class="hint">You need the Manage project permission to rename or delete this project.</p>
	{/if}
{/if}
