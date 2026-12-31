<script lang="ts">
	import { page } from '$app/state';
	import { X } from '@lucide/svelte';
	import Avatar from '#lib/Avatar.svelte';
	import Terminal from '#lib/Terminal.svelte';
	import {
		api,
		formatBytes,
		formatDateTime,
		formatDuration,
		loadAgents,
		projectState,
		providerLabel,
		responseError,
		session,
		usagePercent,
	} from '#lib/state.svelte.js';

	const projectId = $derived(page.params.projectId ?? '');
	const agentId = $derived(page.params.agentId ?? '');
	const resourceId = $derived(page.params.resourceId ?? '');
	const project = $derived(
		session.me?.projects.find((item) => item.project_id === projectId) ?? null
	);
	const agents = $derived(
		projectState.loadedProjectId === projectId ? projectState.agents : []
	);
	const loaded = $derived(projectState.loadedProjectId === projectId);
	const agent = $derived(agents.find((item) => item.id === agentId) ?? null);
	const resource = $derived(
		agent?.resources?.find((item) => item.id === resourceId) ?? null
	);
	const canControl = $derived(
		project ? ['owner', 'admin', 'operator'].includes(project.role) : false
	);
	const canConsole = $derived(
		Boolean(
			agent?.online &&
				resource &&
				((agent.provider_kind === 'docker' && resource.kind === 'container') ||
					(agent.provider_kind === 'proxmox' && resource.kind === 'lxc'))
		)
	);
	const consoleUnavailableReason = $derived.by(() => {
		if (!agent?.online) return 'Host agent is offline';
		if (agent.provider_kind === 'docker' && resource?.kind !== 'container') {
			return 'Console is only available for Docker containers';
		}
		if (agent.provider_kind === 'proxmox' && resource?.kind === 'qemu') {
			return 'Shell console is only available for Proxmox LXC containers';
		}
		return 'Console is not available for this resource';
	});
	const detailLines = $derived.by(() => {
		if (!resource || !agent) return [];
		const lines: { label: string; value: string }[] = [
			{ label: 'Name', value: resource.name },
			{ label: 'Type', value: resource.kind },
			{ label: 'State', value: resource.state },
			{ label: 'Host', value: agent.name },
			{ label: 'Provider', value: providerLabel(agent.provider_kind) },
			{ label: 'Resource ID', value: resource.id }
		];
		if (resource.status) lines.push({ label: 'Status', value: resource.status });
		if (resource.image) lines.push({ label: 'Image', value: resource.image });
		if (resource.node) lines.push({ label: 'Node', value: resource.node });
		if (resource.vmid != null) lines.push({ label: 'VM ID', value: String(resource.vmid) });
		if (resource.uptime_seconds != null) {
			lines.push({ label: 'Uptime', value: formatDuration(resource.uptime_seconds) });
		}
		if (resource.memory_total_bytes != null) {
			lines.push({
				label: 'Memory',
				value: `${formatBytes(resource.memory_used_bytes)} / ${formatBytes(resource.memory_total_bytes)}`
			});
		}
		if (resource.disk_total_bytes != null) {
			lines.push({
				label: 'Disk',
				value: `${formatBytes(resource.disk_used_bytes)} / ${formatBytes(resource.disk_total_bytes)}`
			});
		}
		if (agent.last_seen_at) {
			lines.push({ label: 'Host last seen', value: formatDateTime(agent.last_seen_at) });
		}
		return lines;
	});

	let activeAction = $state<'start' | 'stop' | 'restart' | null>(null);
	let actionMessage = $state('');
	let actionError = $state('');
	let consoleOpen = $state(false);
	let syncing = $state(false);

	$effect(() => {
		if (projectId && projectState.loadedProjectId !== projectId && !projectState.loading) {
			void loadAgents(projectId);
		}
	});

	$effect(() => {
		if (!resource?.id) return;
		if (!canConsole) consoleOpen = false;
	});

	async function runAction(action: 'start' | 'stop' | 'restart') {
		if (!resource || !agent || !agent.online) return;
		activeAction = action;
		actionMessage = '';
		actionError = '';
		try {
			const res = await api(
				`/api/projects/${projectId}/agents/${agentId}/resources/${encodeURIComponent(resource.id)}/actions`,
				{ method: 'POST', body: JSON.stringify({ action }) }
			);
			if (!res.ok) {
				actionError = await responseError(res, `Could not ${action} resource`);
				return;
			}
			actionMessage = `${action.charAt(0).toUpperCase() + action.slice(1)} requested.`;
			await syncAgents();
		} catch {
			actionError = 'API unreachable';
		} finally {
			activeAction = null;
		}
	}

	async function syncAgents() {
		syncing = true;
		try {
			await loadAgents(projectId, true);
		} finally {
			syncing = false;
		}
	}
</script>

{#if !project}
	<div class="card empty">
		<h3>Project unavailable</h3>
		<p class="muted">Create a project first.</p>
		<a class="btn" href="/projects/new">Create project</a>
	</div>
{:else if !loaded}
	<div class="card empty">
		<h3>Loading resource…</h3>
	</div>
{:else if !agent || !resource}
	<div class="card empty">
		<h3>Machine resource unavailable</h3>
		<p class="muted">
			This container or virtual machine is no longer reported by its host agent.
		</p>
		<a class="btn secondary" href={agent ? `/projects/${projectId}/machines/${agent.id}` : `/projects/${projectId}/machines`}>
			{agent ? 'Back to host machine' : 'All machines'}
		</a>
	</div>
{:else}
	<section class="section-head machine-head">
		<div class="machine-title">
			<Avatar name={resource.name} size={34} />
			<div>
				<h2>{resource.name}</h2>
				<p class="muted small">
					{resource.kind} on <a class="link" href={`/projects/${projectId}/machines/${agent.id}`}>{agent.name}</a>
					{#if agent.provider_version} · v{agent.provider_version}{/if}
				</p>
			</div>
		</div>
		<div class="machine-head-badges">
			<span class={`badge ${resource.state === 'running' ? 'badge-online' : 'badge-offline'}`}>
				{resource.state}
			</span>
			<span class="badge badge-provider">{providerLabel(agent.provider_kind)}</span>
		</div>
		<a class="btn secondary small-btn" href={`/projects/${projectId}/machines/${agent.id}`}>
			Host machine
		</a>
	</section>

	{#if actionError}
		<p class="error">{actionError}</p>
	{/if}
	{#if actionMessage}
		<p class="ok">{actionMessage}</p>
	{/if}

	<div class="machine-toolbar">
		{#if canControl}
			<button
				class="secondary"
				disabled={!agent.online || activeAction != null || resource.state === 'running'}
				onclick={() => runAction('start')}
			>
				{activeAction === 'start' ? 'Requesting…' : 'Start'}
			</button>
			<button
				class="danger"
				disabled={!agent.online || activeAction != null || resource.state === 'stopped'}
				onclick={() => runAction('stop')}
			>
				{activeAction === 'stop' ? 'Requesting…' : 'Stop'}
			</button>
			<button
				class="secondary"
				disabled={!agent.online || activeAction != null}
				onclick={() => runAction('restart')}
			>
				{activeAction === 'restart' ? 'Requesting…' : 'Restart'}
			</button>
		{/if}
		<button class="secondary" disabled={syncing} onclick={syncAgents}>
			{syncing ? 'Refreshing…' : 'Refresh'}
		</button>
	</div>

	<div class="overview-grid" aria-label="Current resource metrics">
		<div class="stat-card">
			<span class="stat-label">CPU</span>
			<strong>{resource.cpu_percent != null ? `${resource.cpu_percent.toFixed(1)}%` : '—'}</strong>
		</div>
		<div class="stat-card">
			<span class="stat-label">Memory</span>
			<strong>
				{formatBytes(resource.memory_used_bytes)} / {formatBytes(resource.memory_total_bytes)}
			</strong>
		</div>
		<div class="stat-card">
			<span class="stat-label">Disk</span>
			<strong>
				{formatBytes(resource.disk_used_bytes)} / {formatBytes(resource.disk_total_bytes)}
			</strong>
		</div>
		<div class="stat-card">
			<span class="stat-label">Uptime</span>
			<strong>{formatDuration(resource.uptime_seconds)}</strong>
		</div>
	</div>

	{#if resource.cpu_percent != null || resource.memory_total_bytes != null || resource.disk_total_bytes != null}
		<div class="card resource-meters">
			<div class="metrics">
				<div class="metric">
					<div class="metric-label">
						<span>CPU</span>
						<span>{resource.cpu_percent != null ? `${resource.cpu_percent.toFixed(1)}%` : '—'}</span>
					</div>
					<div class="bar">
						<span style={`width: ${usagePercent(resource.cpu_percent, 100)}%`}></span>
					</div>
				</div>
				<div class="metric">
					<div class="metric-label">
						<span>Memory</span>
						<span>
							{formatBytes(resource.memory_used_bytes)} / {formatBytes(resource.memory_total_bytes)}
						</span>
					</div>
					<div class="bar">
						<span
							style={`width: ${usagePercent(resource.memory_used_bytes, resource.memory_total_bytes)}%`}
						></span>
					</div>
				</div>
				<div class="metric">
					<div class="metric-label">
						<span>Disk</span>
						<span>
							{formatBytes(resource.disk_used_bytes)} / {formatBytes(resource.disk_total_bytes)}
						</span>
					</div>
					<div class="bar">
						<span
							style={`width: ${usagePercent(resource.disk_used_bytes, resource.disk_total_bytes)}%`}
						></span>
					</div>
				</div>
			</div>
		</div>
	{/if}

	<div class="card machine-details-card">
		<div class="card-head">
			<h3>Resource details</h3>
		</div>
		<dl class="property-list">
			{#each detailLines as line, index (`${line.label}-${index}`)}
				<div class="property-row">
					<dt>{line.label}</dt>
					<dd>{line.value}</dd>
				</div>
			{/each}
		</dl>
	</div>

	{#if canControl || agent.online}
		<section class="console-panel" aria-label="Resource console">
			{#if !consoleOpen}
				<div class="console-idle">
					<button
						type="button"
						class="console-launch"
						disabled={!canConsole}
						title={canConsole ? 'Open container console' : consoleUnavailableReason}
						onclick={() => (consoleOpen = true)}
					>
						Console
					</button>
					{#if !canConsole}
						<p class="muted small console-unavailable">{consoleUnavailableReason}</p>
					{/if}
				</div>
			{:else}
				<div class="console-embed">
					<button
						type="button"
						class="console-close"
						title="Close console"
						aria-label="Close console"
						onclick={() => (consoleOpen = false)}
					>
						<X size={14} strokeWidth={2} aria-hidden="true" />
					</button>
					<Terminal projectId={projectId} agentId={agent.id} resourceId={resource.id} />
				</div>
			{/if}
		</section>
	{/if}
{/if}
