<script lang="ts">
	import { onDestroy, onMount } from 'svelte';
	import { PUBLIC_API_URL } from '$app/env/public';
	import Terminal from '#lib/Terminal.svelte';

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

	type Agent = {
		id: string;
		organization_id: string;
		name: string;
		hostname: string;
		os: string;
		arch: string;
		agent_version: string | null;
		status: string;
		online: boolean;
		last_seen_at: string | null;
		uptime_seconds: number | null;
		cpu_percent: number | null;
		memory_used_bytes: number | null;
		memory_total_bytes: number | null;
		disk_used_bytes: number | null;
		disk_total_bytes: number | null;
		created_at: string;
		updated_at: string;
	};

	type IssuedToken = {
		id: string;
		token: string;
		name: string | null;
		expires_at: string;
		install_command: string | null;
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

	let selectedOrgId = $state('');
	const selectedMembership = $derived(
		me?.memberships.find((m) => m.organization_id === selectedOrgId) ?? null
	);
	const canManageAgents = $derived(
		selectedMembership ? ['owner', 'admin'].includes(selectedMembership.role) : false
	);
	const canOpenConsole = $derived(
		selectedMembership ? ['owner', 'admin', 'operator'].includes(selectedMembership.role) : false
	);
	let agents = $state<Agent[]>([]);
	const onlineAgents = $derived(agents.filter((agent) => agent.online));
	const avgCpu = $derived.by(() => {
		const values = onlineAgents
			.map((agent) => agent.cpu_percent)
			.filter((value): value is number => value != null);
		if (values.length === 0) return null;
		return values.reduce((sum, value) => sum + value, 0) / values.length;
	});
	const memoryUsed = $derived(
		onlineAgents.reduce((sum, agent) => sum + (agent.memory_used_bytes ?? 0), 0)
	);
	const memoryTotal = $derived(
		onlineAgents.reduce((sum, agent) => sum + (agent.memory_total_bytes ?? 0), 0)
	);
	const diskUsed = $derived(
		onlineAgents.reduce((sum, agent) => sum + (agent.disk_used_bytes ?? 0), 0)
	);
	const diskTotal = $derived(
		onlineAgents.reduce((sum, agent) => sum + (agent.disk_total_bytes ?? 0), 0)
	);
	let agentsLoading = $state(false);
	let agentsError = $state('');
	let enrollName = $state('');
	let enrollMinutes = $state(60);
	let tokenBusy = $state(false);
	let issuedToken = $state<IssuedToken | null>(null);
	let tokenError = $state('');
	let copyStatus = $state('');
	let terminalAgent = $state<Agent | null>(null);

	const installCommand = $derived.by(() => {
		if (!issuedToken) return '';
		if (issuedToken.install_command) return issuedToken.install_command;
		const base = (
			apiBase || (typeof window !== 'undefined' ? window.location.origin : '')
		).replace(/\/$/, '');
		const quote = (value: string) => `'${value.replace(/'/g, "'\\''")}'`;
		let command = `curl -fsSL ${quote(base)}/api/agent/install.sh | sudo sh -s -- --server ${quote(base)} --token ${quote(issuedToken.token)}`;
		if (issuedToken.name) command += ` --name ${quote(issuedToken.name)}`;
		return command;
	});

	let refreshTimer: ReturnType<typeof setInterval> | undefined;
	let copyTimer: ReturnType<typeof setTimeout> | undefined;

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
				const exists = me?.memberships.some((m) => m.organization_id === selectedOrgId);
				if (!exists && me && me.memberships.length > 0) {
					selectedOrgId = me.memberships[0].organization_id;
				}
			} else if (res.status !== 401) {
				error = `Failed to load session (${res.status})`;
			}
		} catch {
			error = 'API unreachable';
		} finally {
			loading = false;
		}
	}

	async function loadAgents(orgId = selectedOrgId, silent = false) {
		if (!orgId) return;
		if (!silent) agentsLoading = true;
		agentsError = '';
		try {
			const res = await api(`/api/organizations/${orgId}/agents`);
			if (!res.ok) {
				const payload = await res.json().catch(() => null);
				agentsError = payload?.error?.message ?? `Failed to load machines (${res.status})`;
				return;
			}
			const payload = (await res.json()) as { agents: Agent[] };
			if (orgId === selectedOrgId) agents = payload.agents;
		} catch {
			agentsError = 'API unreachable';
		} finally {
			if (!silent) agentsLoading = false;
		}
	}

	function selectOrganization(event: Event) {
		selectedOrgId = (event.currentTarget as HTMLSelectElement).value;
		issuedToken = null;
		tokenError = '';
		copyStatus = '';
	}

	async function submitAuth(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = '';
		try {
			const path = mode === 'login' ? '/api/auth/login' : '/api/auth/register';
			const body =
				mode === 'login'
					? { email, password }
					: {
							email,
							password,
							display_name: displayName,
							organization_name: organizationName
						};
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
		selectedOrgId = '';
		agents = [];
		issuedToken = null;
	}

	async function createEnrollmentToken(event: SubmitEvent) {
		event.preventDefault();
		if (!selectedOrgId) return;
		tokenBusy = true;
		tokenError = '';
		copyStatus = '';
		try {
			const res = await api(`/api/organizations/${selectedOrgId}/agents/enrollment-tokens`, {
				method: 'POST',
				body: JSON.stringify({
					name: enrollName.trim() || undefined,
					expires_in_minutes: enrollMinutes
				})
			});
			if (!res.ok) {
				const payload = await res.json().catch(() => null);
				tokenError = payload?.error?.message ?? `Request failed (${res.status})`;
				return;
			}
			issuedToken = await res.json();
			enrollName = '';
		} catch {
			tokenError = 'API unreachable';
		} finally {
			tokenBusy = false;
		}
	}

	async function deleteAgent(agent: Agent) {
		if (!window.confirm(`Remove machine "${agent.name}" from mangez?`)) return;
		agentsError = '';
		try {
			const res = await api(`/api/organizations/${selectedOrgId}/agents/${agent.id}`, {
				method: 'DELETE'
			});
			if (!res.ok && res.status !== 204) {
				const payload = await res.json().catch(() => null);
				agentsError = payload?.error?.message ?? `Delete failed (${res.status})`;
				return;
			}
			agents = agents.filter((a) => a.id !== agent.id);
		} catch {
			agentsError = 'API unreachable';
		}
	}

	async function copyInstallCommand() {
		try {
			await navigator.clipboard.writeText(installCommand);
			copyStatus = 'Copied';
		} catch {
			copyStatus = 'Copy failed';
		}
		if (copyTimer) clearTimeout(copyTimer);
		copyTimer = setTimeout(() => (copyStatus = ''), 2000);
	}

	function formatBytes(value: number | null | undefined) {
		if (value == null) return '—';
		const units = ['B', 'KB', 'MB', 'GB', 'TB'];
		let size = value;
		let unit = 0;
		while (size >= 1024 && unit < units.length - 1) {
			size /= 1024;
			unit += 1;
		}
		return `${size.toFixed(unit === 0 ? 0 : 1)} ${units[unit]}`;
	}

	function usagePercent(used: number | null | undefined, total: number | null | undefined) {
		if (used == null || !total) return 0;
		return Math.min(100, Math.max(0, (used / total) * 100));
	}

	function formatDuration(seconds: number | null | undefined) {
		if (seconds == null) return '—';
		const days = Math.floor(seconds / 86400);
		const hours = Math.floor((seconds % 86400) / 3600);
		const minutes = Math.floor((seconds % 3600) / 60);
		if (days > 0) return `${days}d ${hours}h`;
		if (hours > 0) return `${hours}h ${minutes}m`;
		return `${minutes}m`;
	}

	function formatRelative(iso: string | null | undefined) {
		if (!iso) return 'never';
		const timestamp = new Date(iso).getTime();
		if (Number.isNaN(timestamp)) return 'unknown';
		const seconds = Math.max(0, Math.floor((Date.now() - timestamp) / 1000));
		if (seconds < 60) return `${seconds}s ago`;
		if (seconds < 3600) return `${Math.floor(seconds / 60)}m ago`;
		if (seconds < 86400) return `${Math.floor(seconds / 3600)}h ago`;
		return `${Math.floor(seconds / 86400)}d ago`;
	}

	$effect(() => {
		const orgId = selectedOrgId;
		if (!me || !orgId) {
			agents = [];
			return;
		}
		void loadAgents(orgId);
	});

	onMount(() => {
		void loadMe();
		refreshTimer = setInterval(() => {
			if (me && selectedOrgId && document.visibilityState === 'visible') {
				void loadAgents(selectedOrgId, true);
			}
		}, 5000);
	});

	onDestroy(() => {
		if (refreshTimer) clearInterval(refreshTimer);
		if (copyTimer) clearTimeout(copyTimer);
	});
</script>

<main>
	<header class="topbar">
		<div>
			<h1>mangez</h1>
			<p class="muted">Host management for standalone machines, Docker and Proxmox VE.</p>
		</div>
		{#if me}
			<div class="session">
				<span class="muted">{me.user.display_name} · {me.user.email}</span>
				<button class="secondary" onclick={logout}>Sign out</button>
			</div>
		{/if}
	</header>

	{#if loading}
		<p class="muted">Loading…</p>
	{:else if me}
		{#if me.memberships.length === 0}
			<div class="card">
				<p class="muted">You are not a member of any organization yet.</p>
			</div>
		{:else}
			<div class="org-bar card">
				<label>
					Organization
					<select value={selectedOrgId} onchange={selectOrganization}>
						{#each me.memberships as membership (membership.organization_id)}
							<option value={membership.organization_id}>
								{membership.organization_name} ({membership.role})
							</option>
						{/each}
					</select>
				</label>
				{#if selectedMembership}
					<span class="muted">Role: {selectedMembership.role}</span>
				{/if}
			</div>

			<div class="overview-grid" aria-label="Live fleet overview">
				<div class="stat-card">
					<span class="stat-label">Machines online</span>
					<strong>{onlineAgents.length} / {agents.length}</strong>
				</div>
				<div class="stat-card">
					<span class="stat-label">Average CPU</span>
					<strong>{avgCpu != null ? `${avgCpu.toFixed(1)}%` : '—'}</strong>
				</div>
				<div class="stat-card">
					<span class="stat-label">Memory (online)</span>
					<strong>{formatBytes(memoryUsed)} / {formatBytes(memoryTotal)}</strong>
				</div>
				<div class="stat-card">
					<span class="stat-label">Disk (online)</span>
					<strong>{formatBytes(diskUsed)} / {formatBytes(diskTotal)}</strong>
				</div>
			</div>

			<section class="section-head">
				<div>
					<h2>Machines</h2>
					<p class="muted">
						Agents connect outbound to mangez. No inbound firewall rules are required.
					</p>
				</div>
				<button class="secondary" onclick={() => loadAgents(selectedOrgId)} disabled={agentsLoading}>
					{agentsLoading ? 'Refreshing…' : 'Refresh'}
				</button>
			</section>

			{#if agentsError}
				<p class="error">{agentsError}</p>
			{/if}

			{#if agents.length === 0 && !agentsLoading}
				<div class="card empty">
					<h3>No machines yet</h3>
					<p class="muted">
						Generate a one-time enrollment command below and run it on the machine you want to
						manage.
					</p>
				</div>
			{:else}
				<div class="agents-grid">
					{#each agents as agent (agent.id)}
						<article class="agent-card {agent.online ? '' : 'offline'}">
							<div class="agent-head">
								<div>
									<h3>{agent.name}</h3>
									<p class="muted small">
										{agent.hostname} · {agent.os}/{agent.arch}
										{#if agent.agent_version}· v{agent.agent_version}{/if}
									</p>
								</div>
								<span class="badge {agent.online ? 'badge-online' : ''}">
									{agent.online ? 'online' : 'offline'}
								</span>
							</div>

							<p class="muted small">
								Last seen {formatRelative(agent.last_seen_at)} · Uptime
								{formatDuration(agent.uptime_seconds)}
							</p>

							<div class="metrics">
								<div class="metric">
									<div class="metric-label">
										<span>CPU</span>
										<span>
											{agent.cpu_percent != null ? `${agent.cpu_percent.toFixed(1)}%` : '—'}
										</span>
									</div>
									<div class="bar">
										<span style={`width: ${usagePercent(agent.cpu_percent, 100)}%`}></span>
									</div>
								</div>
								<div class="metric">
									<div class="metric-label">
										<span>Memory</span>
										<span>
											{formatBytes(agent.memory_used_bytes)} / {formatBytes(
												agent.memory_total_bytes
											)}
										</span>
									</div>
									<div class="bar">
										<span
											style={`width: ${usagePercent(
												agent.memory_used_bytes,
												agent.memory_total_bytes
											)}%`}
										></span>
									</div>
								</div>
								<div class="metric">
									<div class="metric-label">
										<span>Disk</span>
										<span>
											{formatBytes(agent.disk_used_bytes)} / {formatBytes(agent.disk_total_bytes)}
										</span>
									</div>
									<div class="bar">
										<span
											style={`width: ${usagePercent(
												agent.disk_used_bytes,
												agent.disk_total_bytes
											)}%`}
										></span>
									</div>
								</div>
							</div>

							{#if canOpenConsole || canManageAgents}
								<div class="agent-actions">
									{#if canOpenConsole}
										<button
											class="secondary small-btn"
											disabled={!agent.online}
											title={agent.online ? 'Open web terminal' : 'Agent is offline'}
											onclick={() => (terminalAgent = agent)}
										>
											Terminal
										</button>
									{/if}
									{#if canManageAgents}
										<button class="danger small-btn" onclick={() => deleteAgent(agent)}>Remove</button>
									{/if}
								</div>
							{/if}
						</article>
					{/each}
				</div>
			{/if}

			{#if canManageAgents}
				<div class="card">
					<h2>Add a machine</h2>
					<p class="muted small">
						Create a one-time enrollment token, then run the generated command as root on the
						target machine.
					</p>
					<form class="enroll-form" onsubmit={createEnrollmentToken}>
						<div class="form-row">
							<label>
								Machine name (optional)
								<input
									type="text"
									maxlength="100"
									placeholder="e.g. web-1"
									bind:value={enrollName}
								/>
							</label>
							<label>
								Token expires in
								<select bind:value={enrollMinutes}>
									<option value={15}>15 minutes</option>
									<option value={60}>1 hour</option>
									<option value={360}>6 hours</option>
									<option value={1440}>24 hours</option>
								</select>
							</label>
						</div>
						{#if tokenError}
							<p class="error">{tokenError}</p>
						{/if}
						<div>
							<button type="submit" disabled={tokenBusy}>
								{tokenBusy ? 'Generating…' : 'Generate install command'}
							</button>
						</div>
					</form>

					{#if issuedToken}
						<div class="install-box">
							<div class="install-head">
								<strong>Install command</strong>
								<span class="muted small">Expires {formatRelative(issuedToken.expires_at)}</span>
							</div>
							{#if !issuedToken.install_command}
								<p class="hint">
									PUBLIC_URL is not configured on the API server, so the command is using the
									current origin. Set PUBLIC_URL to your public API URL for a ready-to-share
									command.
								</p>
							{/if}
							<pre class="command">{installCommand}</pre>
							<div class="install-actions">
								<button type="button" onclick={copyInstallCommand}>
									{copyStatus || 'Copy command'}
								</button>
								<button
									type="button"
									class="secondary"
									onclick={() => (issuedToken = null)}
								>
									Dismiss
								</button>
								<span class="muted small">Token: {issuedToken.token}</span>
							</div>
						</div>
					{/if}
				</div>
			{:else}
				<p class="muted small">
					Your role can view machines but does not have permission to enroll or remove them.
				</p>
			{/if}
		{/if}
	{:else}
		<div class="card">
			<p>
				{mode === 'login' ? 'Sign in to your account' : 'Create an account and organization'}
			</p>
			<form onsubmit={submitAuth}>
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

	{#if terminalAgent}
		<Terminal
			organizationId={selectedOrgId}
			agentId={terminalAgent.id}
			agentName={terminalAgent.name}
			onclose={() => (terminalAgent = null)}
		/>
	{/if}
</main>
