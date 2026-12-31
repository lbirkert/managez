<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import Avatar from '#lib/Avatar.svelte';
	import AvatarControls from '#lib/AvatarControls.svelte';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import {
		api,
		defaultProjectHref,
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
	const canManageProject = $derived(project?.role === 'owner');

	let projectRename = $state('');
	let lastProjectId = '';
	let projectRenameBusy = $state(false);
	let projectRenameError = $state('');
	let projectRenameSaved = $state('');
	let projectDeleteBusy = $state(false);
	let projectDeleteError = $state('');

	$effect(() => {
		if (project && project.project_id !== lastProjectId) {
			lastProjectId = project.project_id;
			projectRename = project.project_name;
			projectRenameSaved = '';
			projectRenameError = '';
			projectDeleteError = '';
		}
	});

	async function saveProjectName(event: SubmitEvent) {
		event.preventDefault();
		if (!projectId || !projectRename.trim()) return;
		projectRenameBusy = true;
		projectRenameError = '';
		projectRenameSaved = '';
		try {
			const res = await api(`/api/projects/${projectId}`, {
				method: 'PATCH',
				body: JSON.stringify({ name: projectRename.trim() })
			});
			if (!res.ok) {
				projectRenameError = await responseError(res, 'Could not rename project');
				return;
			}
			await loadMe(true);
			projectRenameSaved = 'Project name saved.';
		} catch {
			projectRenameError = 'API unreachable';
		} finally {
			projectRenameBusy = false;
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
		<a class="btn" href="/projects/new">Create project</a>
	</div>
{:else}
	<section class="section-head">
		<div>
			<div class="machine-title">
				<Avatar name={project.project_name} url={project.icon_url} size={28} />
				<h2>Project settings</h2>
			</div>
			<p class="muted">Manage {project.project_name} and its access.</p>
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
			<h3>General</h3>
			<form class="project-settings-form" onsubmit={saveProjectName}>
				<label>
					Project name
					<input type="text" required maxlength="100" bind:value={projectRename} />
				</label>
				{#if projectRenameError}
					<p class="error">{projectRenameError}</p>
				{/if}
				{#if projectRenameSaved}
					<p class="ok">{projectRenameSaved}</p>
				{/if}
				<div class="inline-actions">
					<button type="submit" disabled={projectRenameBusy}>
						{projectRenameBusy ? 'Saving…' : 'Save name'}
					</button>
				</div>
			</form>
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
		<p class="hint">Only project owners can rename or delete this project.</p>
	{/if}
{/if}
