<script lang="ts">
	import '../app.css';
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import AppShell from '#lib/AppShell.svelte';
	import ConfirmDialog from '#lib/ConfirmDialog.svelte';
	import {
		defaultProjectHref,
		loadAgents,
		loadMe,
		projectState,
		session
	} from '#lib/state.svelte.js';

	let { children } = $props();

	const path = $derived(page.url.pathname);
	const publicRoute = $derived(
		path === '/login' ||
			path === '/signup' ||
			path === '/config' ||
			path === '/forgot-password' ||
			path.startsWith('/invite/') ||
			path.startsWith('/reset-password/') ||
			path.startsWith('/verify-email/')
	);
	const bareRoute = $derived(publicRoute || path === '/');
	const routeProjectId = $derived.by(() => {
		const match = path.match(/^\/projects\/([^/]+)/);
		const id = match ? decodeURIComponent(match[1]) : '';
		return id === 'new' ? '' : id;
	});
	const activeProjectId = $derived.by(() => {
		if (!session.me) return '';
		if (
			routeProjectId &&
			session.me.projects.some((project) => project.project_id === routeProjectId)
		) {
			return routeProjectId;
		}
		if (path === '/settings' || path === '/projects/new') {
			return session.me.projects[0]?.project_id || '';
		}
		return '';
	});
	const visibleAgents = $derived(
		projectState.loadedProjectId === activeProjectId ? projectState.agents : []
	);

	onMount(() => {
		void loadMe();
		const interval = setInterval(() => {
			if (!session.me || document.hidden) return;
			const target =
				routeProjectId || (path === '/settings' ? activeProjectId : '');
			if (
				target &&
				session.me.projects.some((project) => project.project_id === target)
			) {
				void loadAgents(target, true);
			}
		}, 5000);
		return () => clearInterval(interval);
	});

	$effect(() => {
		if (session.loading) return;
		if (!session.me) {
			if (!publicRoute && path !== '/') {
				void goto('/login', { replaceState: true });
			}
			return;
		}
		if (path === '/login' || path === '/signup') {
			void goto(defaultProjectHref(session.me), { replaceState: true });
			return;
		}
		if (
			routeProjectId &&
			!session.me.projects.some((project) => project.project_id === routeProjectId)
		) {
			void goto(defaultProjectHref(session.me), { replaceState: true });
		}
	});

	$effect(() => {
		if (!session.me) return;
		const target =
			routeProjectId || (path === '/settings' ? activeProjectId : '');
		if (!target) return;
		if (!session.me.projects.some((project) => project.project_id === target)) return;
		void loadAgents(target);
	});
</script>

{#if bareRoute}
	{@render children()}
{:else if session.loading || !session.me}
	<main class="auth-main">
		<div class="loading-state">
			<p class="muted">{session.error || 'Loading…'}</p>
		</div>
	</main>
{:else}
	<AppShell
		me={session.me}
		{activeProjectId}
		agents={visibleAgents}
		agentsLoading={projectState.loading}
	>
		{@render children()}
	</AppShell>
{/if}

<ConfirmDialog />
