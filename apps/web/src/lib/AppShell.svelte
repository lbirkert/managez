<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { ChevronDown, Plus, Server, Settings, Users } from '@lucide/svelte';
	import Logo from '#lib/Logo.svelte';
	import ProjectIcon from '#lib/ProjectIcon.svelte';
	import { roleLabel, type Agent, type Me } from '#lib/state.svelte.js';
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

	async function openNewProject() {
		projectMenuOpen = false;
		await goto('/projects/new');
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
					<ProjectIcon name={project.project_name} iconUrl={project.icon_url} size={20} />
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
							<ProjectIcon name={item.project_name} iconUrl={item.icon_url} size={18} />
							<span class="project-menu-name">{item.project_name}</span>
							<span class="project-menu-role">{roleLabel(item.role)}</span>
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
