<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import Logo from '#lib/Logo.svelte';
	import {
		createProject,
		roleLabel,
		type Agent,
		type Me
	} from '#lib/state.svelte.js';
	import type { Snippet } from 'svelte';

	type Props = {
		me: Me;
		activeProjectId: string;
		agents?: Agent[];
		agentsLoading?: boolean;
		children: Snippet;
	};

	let { me, activeProjectId, agents = [], agentsLoading = false, children }: Props = $props();

	let machinesExpanded = $state(false);
	let newProjectOpen = $state(false);
	let newProjectName = $state('');
	let newProjectBusy = $state(false);
	let newProjectError = $state('');
	let avatarFailed = $state(false);

	const path = $derived(page.url.pathname);
	const project = $derived(
		me.projects.find((item) => item.project_id === activeProjectId) ?? null
	);
	const onlineAgents = $derived(agents.filter((agent) => agent.online));
	const machineId = $derived.by(() => {
		const match = path.match(/^\/projects\/[^/]+\/machines\/([^/]+)/);
		return match ? decodeURIComponent(match[1]) : '';
	});
	const currentAgent = $derived(agents.find((agent) => agent.id === machineId) ?? null);
	const userInitials = $derived(
		(me.user.display_name || me.user.email || '')
			.split(/\s+/)
			.filter(Boolean)
			.slice(0, 2)
			.map((part) => part[0]?.toUpperCase() ?? '')
			.join('') || '?'
	);

	const projectBase = $derived(activeProjectId ? `/projects/${activeProjectId}` : '');

	$effect(() => {
		if (machineId) machinesExpanded = true;
	});

	async function submitNewProject(event: SubmitEvent) {
		event.preventDefault();
		if (!newProjectName.trim()) return;
		newProjectBusy = true;
		newProjectError = '';
		const result = await createProject(newProjectName.trim());
		newProjectBusy = false;
		if ('error' in result) {
			newProjectError = result.error;
			return;
		}
		newProjectName = '';
		newProjectOpen = false;
		await goto(`/projects/${result.project.id}/machines`);
	}

	function switchProject(event: Event) {
		const id = (event.currentTarget as HTMLSelectElement).value;
		if (id) void goto(`/projects/${id}/machines`);
	}
</script>

<div class="app-body">
	<aside class="sidebar" aria-label="Project navigation">
		<a class="sidebar-brand" href="/">
			<Logo size={28} />
			<h1>mangez</h1>
		</a>

		<div class="sidebar-panel">
			<span class="sidebar-heading">Project</span>
			{#if me.projects.length > 0}
				<select
					value={activeProjectId || me.projects[0].project_id}
					onchange={switchProject}
					aria-label="Select project"
				>
					{#each me.projects as item (item.project_id)}
						<option value={item.project_id}>
							{item.project_name} ({item.role})
						</option>
					{/each}
				</select>
				<div class="sidebar-project-meta">
					{#if project}
						<span class="badge">{roleLabel(project.role)}</span>
					{/if}
					<button
						class="secondary small-btn"
						onclick={() => {
							newProjectOpen = !newProjectOpen;
							newProjectError = '';
						}}
					>
						{newProjectOpen ? 'Cancel' : 'New project'}
					</button>
				</div>
			{:else}
				<p class="muted small">No projects yet.</p>
				{#if !newProjectOpen}
					<button
						class="small-btn"
						onclick={() => {
							newProjectOpen = true;
							newProjectError = '';
						}}
					>
						Create project
					</button>
				{/if}
			{/if}

			{#if newProjectOpen}
				<form class="sidebar-project-form" onsubmit={submitNewProject}>
					<label>
						Project name
						<input
							type="text"
							required
							maxlength="100"
							placeholder="e.g. Production"
							bind:value={newProjectName}
						/>
					</label>
					{#if newProjectError}
						<p class="error">{newProjectError}</p>
					{/if}
					<div class="inline-actions">
						<button type="submit" disabled={newProjectBusy}>
							{newProjectBusy ? 'Creating…' : 'Create'}
						</button>
						<button
							type="button"
							class="secondary"
							onclick={() => {
								newProjectOpen = false;
								newProjectError = '';
							}}
						>
							Cancel
						</button>
					</div>
				</form>
			{/if}
		</div>

		{#if activeProjectId}
			<nav class="sidebar-nav" aria-label="Project sections">
				<span class="sidebar-heading">Workspace</span>
				<a
					class={path === `${projectBase}/settings` ? 'sidebar-item active' : 'sidebar-item'}
					href={`${projectBase}/settings`}
				>
					<svg class="nav-icon" viewBox="0 0 16 16" fill="none" aria-hidden="true">
						<circle cx="8" cy="8" r="2.25" stroke="currentColor" stroke-width="1.2" />
						<path
							d="M8 1.75v2M8 12.25v2M1.75 8h2M12.25 8h2M3.6 3.6l1.4 1.4M11 11l1.4 1.4M12.4 3.6 11 5M5 11l-1.4 1.4"
							stroke="currentColor"
							stroke-width="1.2"
							stroke-linecap="round"
						/>
					</svg>
					<span>Project settings</span>
				</a>

				<div class="sidebar-tree-row">
					<a
						class={path === `${projectBase}/machines` || machineId
							? 'sidebar-item active'
							: 'sidebar-item'}
						href={`${projectBase}/machines`}
					>
						<svg class="nav-icon" viewBox="0 0 16 16" fill="none" aria-hidden="true">
							<rect
								x="2"
								y="2.5"
								width="12"
								height="4.5"
								rx="1"
								stroke="currentColor"
								stroke-width="1.2"
							/>
							<rect
								x="2"
								y="9"
								width="12"
								height="4.5"
								rx="1"
								stroke="currentColor"
								stroke-width="1.2"
							/>
							<circle cx="4.5" cy="4.75" r="0.8" fill="currentColor" />
							<circle cx="4.5" cy="11.25" r="0.8" fill="currentColor" />
						</svg>
						<span>Machines</span>
						<span class="nav-count">{agents.length}</span>
					</a>
					<button
						type="button"
						class="tree-toggle"
						aria-expanded={machinesExpanded}
						aria-label={machinesExpanded ? 'Collapse machines' : 'Expand machines'}
						title={machinesExpanded ? 'Collapse machines' : 'Expand machines'}
						onclick={() => (machinesExpanded = !machinesExpanded)}
					>
						<svg
							class={machinesExpanded ? 'tree-chevron expanded' : 'tree-chevron'}
							viewBox="0 0 12 12"
							fill="none"
							aria-hidden="true"
						>
							<path
								d="M4 2.5 7.5 6 4 9.5"
								stroke="currentColor"
								stroke-width="1.4"
								stroke-linecap="round"
								stroke-linejoin="round"
							/>
						</svg>
					</button>
				</div>
				{#if machinesExpanded}
					<div class="sidebar-tree-children" aria-label="Project machines">
						{#if agents.length === 0}
							<p class="sidebar-empty muted small">
								{agentsLoading ? 'Loading…' : 'No machines yet.'}
							</p>
						{:else}
							{#each agents as agent (agent.id)}
								<a
									class={`sidebar-machine${machineId === agent.id ? ' active' : ''}`}
									href={`${projectBase}/machines/${agent.id}`}
									title={`${agent.name} · ${agent.online ? 'online' : 'offline'}`}
								>
									<span class={agent.online ? 'status-dot active' : 'status-dot'}></span>
									<span class="sidebar-machine-name">{agent.name}</span>
									{#if agent.online && agent.cpu_percent != null}
										<span class="sidebar-machine-meta">
											{Math.round(agent.cpu_percent)}%
										</span>
									{/if}
								</a>
							{/each}
						{/if}
					</div>
				{/if}

				<a
					class={path === `${projectBase}/members` ? 'sidebar-item active' : 'sidebar-item'}
					href={`${projectBase}/members`}
				>
					<svg class="nav-icon" viewBox="0 0 16 16" fill="none" aria-hidden="true">
						<circle cx="6" cy="5" r="2.25" stroke="currentColor" stroke-width="1.2" />
						<path
							d="M2 13c0-2 1.8-3.5 4-3.5s4 1.5 4 3.5"
							stroke="currentColor"
							stroke-width="1.2"
							stroke-linecap="round"
						/>
						<path
							d="M11 3.4a2.1 2.1 0 0 1 0 4.1M11.5 9.8c1.5.2 2.5 1.4 2.5 3.2"
							stroke="currentColor"
							stroke-width="1.2"
							stroke-linecap="round"
						/>
					</svg>
					<span>Members</span>
				</a>
			</nav>
		{/if}

		<div class="sidebar-footer">
			<div class="sidebar-status">
				<span class={onlineAgents.length > 0 ? 'status-dot active' : 'status-dot'}></span>
				<span>{onlineAgents.length} of {agents.length} machines online</span>
			</div>
			<a
				class={`sidebar-account${path === '/settings' ? ' active' : ''}`}
				href="/settings"
				title="Open user settings"
			>
				<span class="avatar-frame">
					{#if me.user.avatar_url && !avatarFailed}
						<img
							src={me.user.avatar_url}
							alt=""
							loading="lazy"
							referrerpolicy="no-referrer"
							onerror={() => (avatarFailed = true)}
						/>
					{:else}
						<span>{userInitials}</span>
					{/if}
				</span>
				<span class="sidebar-account-text">
					<span class="sidebar-user">{me.user.display_name}</span>
					<span class="sidebar-email">{me.user.email}</span>
				</span>
			</a>
		</div>
	</aside>

	<main class="content">
		<div class="content-breadcrumb">
			<a href="/">Projects</a>
			{#if project}
				<span aria-hidden="true">/</span>
				<a href={`${projectBase}/machines`}>{project.project_name}</a>
			{/if}
			{#if path === '/settings'}
				<span aria-hidden="true">/</span>
				<span class="current">User settings</span>
			{:else if path === '/projects/new'}
				<span aria-hidden="true">/</span>
				<span class="current">New project</span>
			{:else if project && path === `${projectBase}/settings`}
				<span aria-hidden="true">/</span>
				<span class="current">Project settings</span>
			{:else if project && path === `${projectBase}/members`}
				<span aria-hidden="true">/</span>
				<span class="current">Members</span>
			{:else if project && (path === `${projectBase}/machines` || machineId)}
				<span aria-hidden="true">/</span>
				{#if machineId}
					<a href={`${projectBase}/machines`}>Machines</a>
					<span aria-hidden="true">/</span>
					<span class="current">{currentAgent?.name ?? 'Machine'}</span>
				{:else}
					<span class="current">Machines</span>
				{/if}
			{/if}
		</div>
		{@render children()}
	</main>
</div>
