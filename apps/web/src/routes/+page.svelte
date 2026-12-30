<script lang="ts">
	import { onMount } from 'svelte';
	import { PUBLIC_API_URL } from '$app/env/public';

	type Membership = {
		organization_id: string;
		organization_name: string;
		organization_slug: string;
		role: string;
	};

	type Me = {
		user: { id: string; email: string; display_name: string };
		memberships: Membership[];
	};

	const apiBase = (PUBLIC_API_URL ?? '').replace(/\/$/, '');

	let me = $state<Me | null>(null);
	let loading = $state(true);
	let mode = $state<'login' | 'register'>('login');
	let error = $state('');
	let busy = $state(false);

	let email = $state('');
	let password = $state('');
	let displayName = $state('');
	let organizationName = $state('');

	async function api(path: string, init: RequestInit = {}) {
		return fetch(`${apiBase}${path}`, {
			credentials: 'include',
			headers: { 'content-type': 'application/json', ...(init.headers ?? {}) },
			...init
		});
	}

	async function loadMe() {
		loading = true;
		error = '';
		try {
			const res = await fetch(`${apiBase}/api/auth/me`, { credentials: 'include' });
			if (res.ok) {
				me = await res.json();
			} else if (res.status !== 401) {
				error = `Failed to load session (${res.status})`;
			}
		} catch {
			error = 'API unreachable';
		} finally {
			loading = false;
		}
	}

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = '';
		try {
			const path = mode === 'login' ? '/api/auth/login' : '/api/auth/register';
			const body =
				mode === 'login'
					? { email, password }
					: { email, password, display_name: displayName, organization_name: organizationName };
			const res = await api(path, { method: 'POST', body: JSON.stringify(body) });
			if (!res.ok) {
				const payload = await res.json().catch(() => null);
				error = payload?.error?.message ?? `Request failed (${res.status})`;
				return;
			}
			password = '';
			await loadMe();
		} catch {
			error = 'API unreachable';
		} finally {
			busy = false;
		}
	}

	async function logout() {
		await api('/api/auth/logout', { method: 'POST' });
		me = null;
	}

	onMount(loadMe);
</script>

<main>
	<h1>mangez</h1>
	<p class="muted">Minimal control plane for Proxmox VE, Docker and standalone machines.</p>

	{#if loading}
		<p class="muted">Loading…</p>
	{:else if me}
		<div class="card">
			<p>
				Signed in as <strong>{me.user.display_name}</strong> ({me.user.email})
			</p>
			<ul>
				{#each me.memberships as membership (membership.organization_id)}
					<li>
						{membership.organization_name}
						<span class="muted">· {membership.role}</span>
					</li>
				{/each}
			</ul>
			<button class="secondary" onclick={logout}>Sign out</button>
		</div>
	{:else}
		<div class="card">
			<p>
				{mode === 'login' ? 'Sign in to your account' : 'Create an account and organization'}
			</p>
			<form onsubmit={submit}>
				<label>
					Email
					<input type="email" required bind:value={email} autocomplete="email" />
				</label>
				<label>
					Password
					<input
						type="password"
						required
						minlength="12"
						bind:value={password}
						autocomplete={mode === 'login' ? 'current-password' : 'new-password'}
					/>
				</label>
				{#if mode === 'register'}
					<label>
						Display name
						<input type="text" required bind:value={displayName} autocomplete="name" />
					</label>
					<label>
						Organization name
						<input type="text" required bind:value={organizationName} autocomplete="organization" />
					</label>
				{/if}
				{#if error}
					<p class="error">{error}</p>
				{/if}
				<button type="submit" disabled={busy}>
					{busy ? 'Working…' : mode === 'login' ? 'Sign in' : 'Create account'}
				</button>
				<button
					class="link"
					type="button"
					onclick={() => {
						mode = mode === 'login' ? 'register' : 'login';
						error = '';
					}}
				>
					{mode === 'login' ? 'Need an account? Register' : 'Already have an account? Sign in'}
				</button>
			</form>
		</div>
	{/if}
</main>
