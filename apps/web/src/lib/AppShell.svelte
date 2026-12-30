<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { Server, Settings, Users } from '@lucide/svelte';
	import Logo from '#lib/Logo.svelte';
	import {
		createProject,
		roleLabel,
		type Agent,
		type Me
	} from '#lib/state.svelte.js';
	import { onMount, type Snippet } from 'svelte';

	const SIDEBAR_DEFAULT_WIDTH = 248;
	const SIDEBAR_COLLAPSED_WIDTH = 56;
	const SIDEBAR_MIN_WIDTH = 190;
	const SIDEBAR_MAX_WIDTH = 420;
	const SIDEBAR_COLLAPSE_THRESHOLD = 140;
	const SIDEBAR_STORAGE_KEY = 'mangez.sidebarWidth';

	type Props = {
		me: Me;
		activeProjectId: string;
		agents?: Agent[];
		agentsLoading?: boolean;
		children: Snippet;
	};

	let { me, activeProjectId, agents = [], agentsLoading = false, children }: Props = $props();

	let newProjectOpen = $state(false);
	let newProjectName = $state('');
	let newProjectBusy = $state(false);
	let newProjectError = $state('');
	let avatarFailed = $state(false);
	let sidebarWidth = $state(SIDEBAR_DEFAULT_WIDTH);
	let resizingSidebar = $state(false);
	let resizeStartX = 0;
	let resizeStartWidth = SIDEBAR_DEFAULT_WIDTH;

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
	const sidebarCollapsed = $derived(sidebarWidth <= SIDEBAR_COLLAPSED_WIDTH);
	const machinesSectionActive = $derived(
		Boolean(projectBase) && (path === `${projectBase}/machines` || Boolean(machineId))
	);

	onMount(() => {
		const stored = Number(localStorage.getItem(SIDEBAR_STORAGE_KEY));
		if (Number.isFinite(stored) && stored >= SIDEBAR_COLLAPSED_WIDTH && stored <= SIDEBAR_MAX_WIDTH) {
			sidebarWidth = stored;
		}

		function handlePointerMove(event: PointerEvent) {
			if (!resizingSidebar) return;
			const raw = resizeStartWidth + (event.clientX - resizeStartX);
			if (raw < SIDEBAR_COLLAPSE_THRESHOLD) {
				sidebarWidth = SIDEBAR_COLLAPSED_WIDTH;
				return;
			}
			sidebarWidth = Math.round(
				Math.min(SIDEBAR_MAX_WIDTH, Math.max(SIDEBAR_MIN_WIDTH, raw))
			);
		}

		function finishResize() {
			if (!resizingSidebar) return;
			resizingSidebar = false;
			document.body.classList.remove('resizing-sidebar');
			localStorage.setItem(SIDEBAR_STORAGE_KEY, String(sidebarWidth));
		}

		window.addEventListener('pointermove', handlePointerMove);
		window.addEventListener('pointerup', finishResize);
		window.addEventListener('pointercancel', finishResize);
		return () => {
			window.removeEventListener('pointermove', handlePointerMove);
			window.removeEventListener('pointerup', finishResize);
			window.removeEventListener('pointercancel', finishResize);
			document.body.classList.remove('resizing-sidebar');
		};
	});

	function startSidebarResize(event: PointerEvent) {
		if (event.button !== 0) return;
		event.preventDefault();
		resizingSidebar = true;
		resizeStartX = event.clientX;
		resizeStartWidth = sidebarWidth <= SIDEBAR_COLLAPSED_WIDTH
			? SIDEBAR_COLLAPSED_WIDTH
			: sidebarWidth;
		document.body.classList.add('resizing-sidebar');
	}

	function toggleSidebar() {
		sidebarWidth = sidebarCollapsed ? SIDEBAR_DEFAULT_WIDTH : SIDEBAR_COLLAPSED_WIDTH;
		localStorage.setItem(SIDEBAR_STORAGE_KEY, String(sidebarWidth));
	}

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

<div
	class={sidebarCollapsed ? 'app-body sidebar-collapsed' : 'app-body'}
	style={`--sidebar-width: ${sidebarWidth}px`}
>
	<aside class="sidebar" aria-label="Project navigation">
		<a class="sidebar-brand" href="/" title="mangez">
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
					title="Project settings"
				>
					<Settings class="nav-icon" size={15} strokeWidth={1.8} aria-hidden="true" />
					<span class="sidebar-label">Project settings</span>
				</a>

				<a
					class={path === `${projectBase}/members` ? 'sidebar-item active' : 'sidebar-item'}
					href={`${projectBase}/members`}
					title="Members"
				>
					<Users class="nav-icon" size={15} strokeWidth={1.8} aria-hidden="true" />
					<span class="sidebar-label">Members</span>
				</a>

				<a
					class={path === `${projectBase}/machines` ? 'sidebar-item active' : 'sidebar-item'}
					href={`${projectBase}/machines`}
					title="Machines"
				>
					<Server class="nav-icon" size={15} strokeWidth={1.8} aria-hidden="true" />
					<span class="sidebar-label">Machines</span>
					<span class="nav-count">{agents.length}</span>
				</a>

				{#if machinesSectionActive}
					<div class="sidebar-tree-children" aria-label="Project machines">
						{#if agents.length === 0}
							<p class="sidebar-empty muted small">
								{agentsLoading ? 'Loading…' : 'No machines yet.'}
							</p>
						{:else}
							{#each agents as agent (agent.id)}
								<a
									class={`sidebar-item sidebar-machine${machineId === agent.id ? ' active' : ''}`}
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
			</nav>
		{/if}

		<div class="sidebar-footer">
			<div
				class="sidebar-status"
				title={`${onlineAgents.length} of ${agents.length} machines online`}
			>
				<span class={onlineAgents.length > 0 ? 'status-dot active' : 'status-dot'}></span>
				<span class="sidebar-label">{onlineAgents.length} of {agents.length} machines online</span>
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

	<div
		class="sidebar-resizer"
		role="separator"
		aria-orientation="vertical"
		aria-label="Resize sidebar"
		title="Drag to resize sidebar, double-click to collapse or expand"
		onpointerdown={startSidebarResize}
		ondblclick={toggleSidebar}
	></div>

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
