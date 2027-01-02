<script lang="ts">
	import { page } from '$app/state';
	import { ArrowLeft, FolderKanban, Menu, Server, ShieldCheck, Users, X } from '@lucide/svelte';
	import Avatar from '#lib/Avatar.svelte';
	import Logo from '#lib/Logo.svelte';
	import Popup from '#lib/Popup.svelte';
	import UserSettings from '#lib/UserSettings.svelte';
	import { hasPermission, type Agent, type Me } from '#lib/state.svelte.js';
	import { onMount, type Snippet } from 'svelte';

	const SIDEBAR_DEFAULT_WIDTH = 248;
	const SIDEBAR_COLLAPSED_WIDTH = 56;
	const SIDEBAR_MIN_WIDTH = 190;
	const SIDEBAR_MAX_WIDTH = 420;
	const SIDEBAR_COLLAPSE_THRESHOLD = 140;
	const SIDEBAR_STORAGE_KEY = 'managez.sidebarWidth';

	type Props = {
		me: Me;
		activeProjectId: string;
		agents?: Agent[];
		agentsLoading?: boolean;
		children: Snippet;
	};

	let { me, activeProjectId, agents = [], agentsLoading = false, children }: Props = $props();

	let sidebarWidth = $state(SIDEBAR_DEFAULT_WIDTH);
	let resizingSidebar = $state(false);
	let settingsOpen = $state(false);
	let mobileViewport = $state(false);
	let mobileNavOpen = $state(false);
	let resizeStartX = 0;
	let resizeStartWidth = SIDEBAR_DEFAULT_WIDTH;
	let lastPath = '';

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
	const showProjectNav = $derived(
		Boolean(activeProjectId && project && path !== '/projects' && path !== '/projects/new')
	);
	const canReadPermissions = $derived(hasPermission(project, 'members.read'));
	const canReadAgents = $derived(hasPermission(project, 'agents.read'));
	const canViewMetrics = $derived(hasPermission(project, 'agents.metrics.read'));
	const sidebarCollapsed = $derived(sidebarWidth <= SIDEBAR_COLLAPSED_WIDTH);

	$effect(() => {
		const currentPath = path;
		if (currentPath !== lastPath) {
			lastPath = currentPath;
			mobileNavOpen = false;
		}
	});

	onMount(() => {
		const media = window.matchMedia('(max-width: 860px)');
		mobileViewport = media.matches;

		function handleMediaChange(event: MediaQueryListEvent) {
			mobileViewport = event.matches;
			if (!event.matches) mobileNavOpen = false;
		}

		function handleKeydown(event: KeyboardEvent) {
			if (event.key === 'Escape') mobileNavOpen = false;
		}

		function handleDocumentClick(event: MouseEvent) {
			if (!mobileNavOpen) return;
			const target = event.target as HTMLElement | null;
			if (target?.closest('#project-sidebar a')) mobileNavOpen = false;
		}

		media.addEventListener('change', handleMediaChange);
		window.addEventListener('keydown', handleKeydown);
		document.addEventListener('click', handleDocumentClick);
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
			media.removeEventListener('change', handleMediaChange);
			window.removeEventListener('keydown', handleKeydown);
			document.removeEventListener('click', handleDocumentClick);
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

</script>

<div
	class={`app-body${sidebarCollapsed && !mobileViewport ? ' sidebar-collapsed' : ''}${mobileNavOpen ? ' mobile-nav-open' : ''}`}
	style={`--sidebar-width: ${sidebarWidth}px`}
>
	<header class="mobile-header">
		<a class="mobile-brand" href="/projects" title="managez">
			<Logo size={26} />
			<span>managez</span>
		</a>
		<button
			type="button"
			class="mobile-menu-button"
			aria-label={mobileNavOpen ? 'Close navigation' : 'Open navigation'}
			aria-expanded={mobileNavOpen}
			aria-controls="project-sidebar"
			onclick={() => (mobileNavOpen = !mobileNavOpen)}
		>
			{#if mobileNavOpen}
				<X size={20} strokeWidth={2} aria-hidden="true" />
			{:else}
				<Menu size={20} strokeWidth={2} aria-hidden="true" />
			{/if}
		</button>
	</header>

	<aside id="project-sidebar" class="sidebar" aria-label="Project navigation">
		<a class="sidebar-brand" href="/projects" title="managez">
			<Logo size={28} />
			<h1>managez</h1>
		</a>

		{#if showProjectNav && project}
			<nav class="sidebar-nav" aria-label="Project sections">
				<a class="sidebar-item sidebar-back" href="/projects" title="Back to Projects">
					<ArrowLeft class="nav-icon" size={15} strokeWidth={1.8} aria-hidden="true" />
					<span class="sidebar-label">Back to Projects</span>
				</a>
				<a
					class={`sidebar-item sidebar-project-link${path === `${projectBase}/settings` ? ' active' : ''}`}
					href={`${projectBase}/settings`}
					title="Project settings"
				>
					<Avatar name={project.project_name} url={project.icon_url} size={20} />
					<span class="sidebar-project-name">{project.project_name}</span>
				</a>
				{#if canReadPermissions}
					<a
						class={path === `${projectBase}/members` ? 'sidebar-item active' : 'sidebar-item'}
						href={`${projectBase}/members`}
						title="Members"
					>
						<Users class="nav-icon" size={15} strokeWidth={1.8} aria-hidden="true" />
						<span class="sidebar-label">Members</span>
					</a>
					<a
						class={path === `${projectBase}/permissions` ? 'sidebar-item active' : 'sidebar-item'}
						href={`${projectBase}/permissions`}
						title="Permissions"
					>
						<ShieldCheck class="nav-icon" size={15} strokeWidth={1.8} aria-hidden="true" />
						<span class="sidebar-label">Permissions</span>
					</a>
				{/if}

				{#if canReadAgents}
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
									{#if canViewMetrics && agent.online && agent.cpu_percent != null}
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
										{#if canViewMetrics && !resourceUnavailable(agent, resource) && resource.cpu_percent != null}
											<span class="sidebar-machine-meta">
												{Math.round(resource.cpu_percent)}%
											</span>
										{/if}
									</a>
								{/each}
							{/each}
						{/if}
					</div>
				{/if}
			</nav>
		{:else}
			<nav class="sidebar-nav" aria-label="Navigation">
				<a
					class={`sidebar-item${path === '/projects' || path === '/projects/new' ? ' active' : ''}`}
					href="/projects"
					title="Projects"
				>
					<FolderKanban class="nav-icon" size={15} strokeWidth={1.8} aria-hidden="true" />
					<span class="sidebar-label">Projects</span>
					<span class="nav-count">{me.projects.length}</span>
				</a>
				<div class="sidebar-tree-children" aria-label="Projects">
					{#if me.projects.length === 0}
						<p class="sidebar-empty muted small">No projects yet.</p>
					{:else}
						{#each me.projects as item (item.project_id)}
							<a
								class={`sidebar-item sidebar-machine sidebar-project-item${activeProjectId === item.project_id && path !== `/projects/${item.project_id}/settings` ? ' active' : ''}`}
								href={`/projects/${item.project_id}/machines`}
								title={item.project_name}
							>
								<Avatar name={item.project_name} url={item.icon_url} size={20} />
								<span class="sidebar-machine-name">{item.project_name}</span>
							</a>
						{/each}
					{/if}
				</div>
			</nav>
		{/if}

		<div class="sidebar-footer">
			<button
				type="button"
				class={`sidebar-account${settingsOpen ? ' active' : ''}`}
				aria-haspopup="dialog"
				title="Open user settings"
				onclick={() => {
					settingsOpen = true;
					mobileNavOpen = false;
				}}
			>
				<Avatar
					name={me.user.display_name || me.user.email}
					url={me.user.avatar_url}
					size={20}
				/>
				<span class="sidebar-account-text">
					<span class="sidebar-user">{me.user.display_name}</span>
				</span>
			</button>
		</div>
	</aside>

	<button
		type="button"
		class="mobile-nav-backdrop"
		aria-label="Close navigation"
		tabindex={mobileNavOpen ? 0 : -1}
		onclick={() => (mobileNavOpen = false)}
	></button>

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
</div>

{#if settingsOpen}
	<Popup
		open={settingsOpen}
		title="User settings"
		size="lg"
		class="settings-popup"
		onclose={() => (settingsOpen = false)}
	>
		<UserSettings />
	</Popup>
{/if}
