<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { ChevronDown, Plus, Server, Settings, Users } from '@lucide/svelte';
	import Avatar from '#lib/Avatar.svelte';
	import Logo from '#lib/Logo.svelte';
	import Popup from '#lib/Popup.svelte';
	import { createProject, type Agent, type Me } from '#lib/state.svelte.js';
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

	let projectMenuOpen = $state(false);
	let projectMenuEl: HTMLDivElement | undefined;
	let createProjectOpen = $state(false);
	let createProjectName = $state('');
	let createProjectBusy = $state(false);
	let createProjectError = $state('');
	let createProjectInput: HTMLInputElement | undefined;
	let sidebarWidth = $state(SIDEBAR_DEFAULT_WIDTH);
	let resizingSidebar = $state(false);
	let resizeStartX = 0;
	let resizeStartWidth = SIDEBAR_DEFAULT_WIDTH;

	const path = $derived(page.url.pathname);
	const project = $derived(
		me.projects.find((item) => item.project_id === activeProjectId) ?? null
	);
	const machineId = $derived.by(() => {
		const match = path.match(/^\/projects\/[^/]+\/machines\/([^/]+)/);
		return match ? decodeURIComponent(match[1]) : '';
	});
	const machineCount = $derived(
		agents.reduce((sum, agent) => sum + 1 + (agent.resources?.length ?? 0), 0)
	);

	function resourceUnavailable(agent: Agent, resource: NonNullable<Agent['resources']>[number]) {
		return !agent.online || resource.state === 'offline';
	}

	const projectBase = $derived(activeProjectId ? `/projects/${activeProjectId}` : '');
	const sidebarCollapsed = $derived(sidebarWidth <= SIDEBAR_COLLAPSED_WIDTH);

		onMount(() => {
		function handleProjectMenuPointer(event: PointerEvent) {
			if (!projectMenuOpen) return;
			if (projectMenuEl && !projectMenuEl.contains(event.target as Node)) {
				projectMenuOpen = false;
			}
		}

		function handleProjectMenuKey(event: KeyboardEvent) {
			if (event.key === 'Escape') projectMenuOpen = false;
		}

		window.addEventListener('pointerdown', handleProjectMenuPointer);
		window.addEventListener('keydown', handleProjectMenuKey);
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
			window.removeEventListener('pointerdown', handleProjectMenuPointer);
			window.removeEventListener('keydown', handleProjectMenuKey);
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

	async function selectProject(projectId: string) {
		projectMenuOpen = false;
		if (projectId !== activeProjectId) {
			await goto(`/projects/${projectId}/machines`);
		}
	}

	$effect(() => {
		if (!createProjectOpen) return;
		requestAnimationFrame(() => createProjectInput?.focus());
	});

	function openNewProject() {
		projectMenuOpen = false;
		createProjectName = '';
		createProjectError = '';
		createProjectOpen = true;
	}

	function closeNewProject() {
		if (createProjectBusy) return;
		createProjectOpen = false;
		createProjectError = '';
	}

	async function submitNewProject(event: SubmitEvent) {
		event.preventDefault();
		const name = createProjectName.trim();
		if (!name || createProjectBusy) return;
		createProjectBusy = true;
		createProjectError = '';
		const result = await createProject(name);
		createProjectBusy = false;
		if ('error' in result) {
			createProjectError = result.error;
			return;
		}
		createProjectOpen = false;
		await goto(`/projects/${result.project.id}/machines`);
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

		<div class="sidebar-project" bind:this={projectMenuEl}>
			<button
				type="button"
				class="project-switcher"
				aria-haspopup="menu"
				aria-expanded={projectMenuOpen}
				onclick={() => (projectMenuOpen = !projectMenuOpen)}
			>
				{#if project}
					<Avatar name={project.project_name} url={project.icon_url} size={20} />
					<span class="project-switcher-name">{project.project_name}</span>
				{:else}
					<span class="project-switcher-name muted">No project</span>
				{/if}
				<ChevronDown
					class="project-switcher-chevron"
					size={14}
					strokeWidth={1.8}
					aria-hidden="true"
				/>
			</button>

			{#if projectMenuOpen}
				<div class="project-menu" role="menu">
					{#each me.projects as item (item.project_id)}
						<button
							type="button"
							role="menuitemradio"
							aria-checked={item.project_id === activeProjectId}
							class={`project-menu-item${item.project_id === activeProjectId ? ' active' : ''}`}
							onclick={() => selectProject(item.project_id)}
						>
							<Avatar name={item.project_name} url={item.icon_url} size={18} />
							<span class="project-menu-name">{item.project_name}</span>
						</button>
					{/each}
					{#if me.projects.length > 0}
						<div class="project-menu-sep" role="separator"></div>
					{/if}
					<button
						type="button"
						role="menuitem"
						class="project-menu-item project-menu-create"
						onclick={openNewProject}
					>
						<span class="project-create-icon">
							<Plus size={14} strokeWidth={2} aria-hidden="true" />
						</span>
						<span class="project-menu-name">Create project</span>
					</button>
				</div>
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
					<span class="nav-count">{machineCount}</span>
				</a>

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
								<span class="sidebar-machine-avatar">
									<Avatar name={agent.name} url={agent.avatar_url} size={20} />
									<span class={agent.online ? 'status-dot active' : 'status-dot'}></span>
								</span>
								<span class="sidebar-machine-name">{agent.name}</span>
								{#if agent.online && agent.cpu_percent != null}
									<span class="sidebar-machine-meta">
										{Math.round(agent.cpu_percent)}%
									</span>
								{/if}
							</a>
							{#each agent.resources ?? [] as resource (resource.id)}
								<a
									class={`sidebar-item sidebar-machine${machineId === resource.id ? ' active' : ''}${resourceUnavailable(agent, resource) ? ' unavailable' : ''}`}
									href={`${projectBase}/machines/${resource.id}`}
									title={`${resource.name} · ${resourceUnavailable(agent, resource) ? 'unavailable' : resource.state}`}
								>
									<span class="sidebar-machine-avatar">
										<Avatar name={resource.name} url={resource.avatar_url} size={20} />
										<span
											class={agent.online && resource.state === 'running'
												? 'status-dot active'
												: 'status-dot'}
										></span>
									</span>
									<span class="sidebar-machine-name">{resource.name}</span>
									{#if resourceUnavailable(agent, resource)}
										<span class="sidebar-machine-meta sidebar-machine-unavailable">
											unavailable
										</span>
									{:else if resource.cpu_percent != null}
										<span class="sidebar-machine-meta">
											{Math.round(resource.cpu_percent)}%
										</span>
									{/if}
								</a>
							{/each}
						{/each}
					{/if}
				</div>
			</nav>
		{/if}

		<div class="sidebar-footer">
			<a
				class={`sidebar-account${path === '/settings' ? ' active' : ''}`}
				href="/settings"
				title="Open user settings"
			>
				<Avatar
					name={me.user.display_name || me.user.email}
					url={me.user.avatar_url}
					size={20}
				/>
				<span class="sidebar-account-text">
					<span class="sidebar-user">{me.user.display_name}</span>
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
		{@render children()}
	</main>

	<Popup
		open={createProjectOpen}
		title="Create project"
		onclose={closeNewProject}
		size="sm"
	>
		<form id="create-project-popup-form" class="popup-form" onsubmit={submitNewProject}>
			<p class="muted small">Projects group machines, providers, and team members.</p>
			<label>
				Project name
				<input
					bind:this={createProjectInput}
					type="text"
					required
					maxlength="100"
					placeholder="e.g. Production"
					bind:value={createProjectName}
					autocomplete="organization"
				/>
			</label>
			{#if createProjectError}
				<p class="error">{createProjectError}</p>
			{/if}
		</form>
		{#snippet footer()}
			<button
				type="button"
				class="secondary"
				disabled={createProjectBusy}
				onclick={closeNewProject}
			>
				Cancel
			</button>
			<button type="submit" form="create-project-popup-form" disabled={createProjectBusy}>
				{createProjectBusy ? 'Creating…' : 'Create project'}
			</button>
		{/snippet}
	</Popup>
</div>
