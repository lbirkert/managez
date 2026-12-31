<script lang="ts">
	import { onDestroy } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { Pencil } from '@lucide/svelte';
	import MetricChart from '#lib/MetricChart.svelte';
	import Terminal from '#lib/Terminal.svelte';
	import Vnc from '#lib/Vnc.svelte';
	import {
		api,
		formatBytes,
		formatDateTime,
		formatDuration,
		formatRelative,
		loadAgents,
		projectState,
		responseError,
		session,
		usagePercent,
		type MetricSample
	} from '#lib/state.svelte.js';

	const projectId = $derived(page.params.projectId ?? '');
	const agentId = $derived(page.params.agentId ?? '');
	const project = $derived(
		session.me?.projects.find((item) => item.project_id === projectId) ?? null
	);
	const agents = $derived(
		projectState.loadedProjectId === projectId ? projectState.agents : []
	);
	const agent = $derived(agents.find((item) => item.id === agentId) ?? null);
	const loaded = $derived(projectState.loadedProjectId === projectId);

	const canOpenConsole = $derived(
		project ? ['owner', 'admin', 'operator'].includes(project.role) : false
	);
	const canControl = $derived(
		project ? ['owner', 'admin', 'operator'].includes(project.role) : false
	);
	const canManageAgents = $derived(project ? ['owner', 'admin'].includes(project.role) : false);

	let samples = $state<MetricSample[]>([]);
	let metricsLoading = $state(false);
	let metricsError = $state('');
	let lastMetricsAt = $state('');
	let activeAction = $state<'shutdown' | 'reboot' | null>(null);
	let actionMessage = $state('');
	let actionError = $state('');
	let removeBusy = $state(false);
	let consoleMode = $state<'vnc' | 'terminal' | null>(null);
	let editingName = $state(false);
	let nameDraft = $state('');
	let renameBusy = $state(false);
	let renameError = $state('');
	let metricsTimer: ReturnType<typeof setInterval> | undefined;
	let loadedKey = '';

	const cpuSeries = $derived(
		samples.map((sample) => ({ timestamp: sample.recorded_at, value: sample.cpu_percent }))
	);
	const memorySeries = $derived(
		samples.map((sample) => ({
			timestamp: sample.recorded_at,
			value: usagePercent(sample.memory_used_bytes, sample.memory_total_bytes)
		}))
	);
	const diskSeries = $derived(
		samples.map((sample) => ({
			timestamp: sample.recorded_at,
			value: usagePercent(sample.disk_used_bytes, sample.disk_total_bytes)
		}))
	);
	const latestSample = $derived(samples.length > 0 ? samples[samples.length - 1] : null);

	$effect(() => {
		const key = `${projectId}/${agentId}`;
		if (!projectId || !agentId || loadedKey === key) return;
		loadedKey = key;
		samples = [];
		metricsError = '';
		actionMessage = '';
		actionError = '';
		editingName = false;
		renameError = '';
		consoleMode = null;
		if (projectState.loadedProjectId !== projectId) {
			void loadAgents(projectId);
		}
		void loadMetrics();
		if (metricsTimer) clearInterval(metricsTimer);
		metricsTimer = setInterval(() => {
			if (document.visibilityState === 'visible') void loadMetrics(true);
		}, 10000);
	});

	onDestroy(() => {
		if (metricsTimer) clearInterval(metricsTimer);
	});

	async function loadMetrics(silent = false) {
		if (!projectId || !agentId) return;
		if (!silent) metricsLoading = true;
		metricsError = '';
		const requestedKey = `${projectId}/${agentId}`;
		try {
			const res = await api(
				`/api/projects/${projectId}/agents/${agentId}/metrics?minutes=60`
			);
			if (requestedKey !== loadedKey) return;
			if (!res.ok) {
				metricsError = await responseError(res, 'Failed to load metrics');
				return;
			}
			const payload = (await res.json()) as { samples: MetricSample[] };
			if (requestedKey !== loadedKey) return;
			samples = payload.samples;
			lastMetricsAt = new Date().toISOString();
		} catch {
			if (requestedKey === loadedKey) metricsError = 'API unreachable';
		} finally {
			if (!silent && requestedKey === loadedKey) metricsLoading = false;
		}
	}

	async function runAction(action: 'shutdown' | 'reboot') {
		if (!agent || !agent.online) return;
		const label = action === 'shutdown' ? 'shut down' : 'reboot';
		if (!window.confirm(`${label[0].toUpperCase()}${label.slice(1)} "${agent.name}"?`)) return;
		activeAction = action;
		actionMessage = '';
		actionError = '';
		try {
			const res = await api(`/api/projects/${projectId}/agents/${agentId}/actions`, {
				method: 'POST',
				body: JSON.stringify({ action })
			});
			if (!res.ok) {
				actionError = await responseError(res, `Could not ${label} machine`);
				return;
			}
			actionMessage = `${action === 'shutdown' ? 'Shutdown' : 'Reboot'} requested.`;
		} catch {
			actionError = 'API unreachable';
		} finally {
			activeAction = null;
		}
	}

	function startRename() {
		if (!agent) return;
		nameDraft = agent.name;
		renameError = '';
		editingName = true;
	}

	async function renameAgent(event: SubmitEvent) {
		event.preventDefault();
		if (!agent || !projectId || !agentId) return;
		const nextName = nameDraft.trim();
		if (!nextName) {
			renameError = 'Machine name cannot be empty.';
			return;
		}
		renameBusy = true;
		renameError = '';
		try {
			const res = await api(`/api/projects/${projectId}/agents/${agentId}`, {
				method: 'PATCH',
				body: JSON.stringify({ name: nextName })
			});
			if (!res.ok) {
				renameError = await responseError(res, 'Could not rename machine');
				return;
			}
			await loadAgents(projectId, true);
			editingName = false;
		} catch {
			renameError = 'API unreachable';
		} finally {
			renameBusy = false;
		}
	}

	async function removeAgent() {
		if (!agent) return;
		if (!window.confirm(`Remove machine "${agent.name}" from mangez?`)) return;
		removeBusy = true;
		actionError = '';
		try {
			const res = await api(`/api/projects/${projectId}/agents/${agentId}`, {
				method: 'DELETE'
			});
			if (!res.ok && res.status !== 204) {
				actionError = await responseError(res, 'Delete failed');
				return;
			}
			await loadAgents(projectId, true);
			await goto(`/projects/${projectId}/machines`, { replaceState: true });
		} catch {
			actionError = 'API unreachable';
		} finally {
			removeBusy = false;
		}
	}
</script>

{#if !project}
	<div class="card empty">
		<h3>Project unavailable</h3>
		<p class="muted">Create a project first.</p>
		<a class="btn" href="/projects/new">Create project</a>
	</div>
{:else if !loaded && !agent}
	<div class="card"><p class="muted">Loading machine…</p></div>
{:else if !agent}
	<div class="card empty">
		<h3>Machine not found</h3>
		<p class="muted">This machine does not exist in the project or was removed.</p>
		<a class="btn" href={`/projects/${projectId}/machines`}>Back to machines</a>
	</div>
{:else}
	<section class="section-head">
		<div class="machine-title">
			<div class="machine-ident">
				{#if editingName}
					<form class="machine-rename-form" onsubmit={renameAgent}>
						<input
							type="text"
							maxlength="100"
							aria-label="Machine name"
							bind:value={nameDraft}
							required
						/>
						<button type="submit" class="small-btn" disabled={renameBusy}>
							{renameBusy ? 'Saving…' : 'Save'}
						</button>
						<button
							type="button"
							class="secondary small-btn"
							disabled={renameBusy}
							onclick={() => {
								editingName = false;
								renameError = '';
							}}
						>
							Cancel
						</button>
					</form>
				{:else}
					<div class="machine-name-line">
						<h2>{agent.name}</h2>
						{#if canManageAgents}
							<button
								type="button"
								class="secondary small-btn machine-rename-btn"
								title="Rename machine"
								aria-label="Rename machine"
								onclick={startRename}
							>
								<Pencil size={14} />
							</button>
						{/if}
					</div>
				{/if}
				{#if renameError}
					<p class="error small">{renameError}</p>
				{/if}
				<p class="muted small">
					{agent.hostname} · {agent.os}/{agent.arch}
					{#if agent.agent_version}· v{agent.agent_version}{/if}
				</p>
			</div>
			<span class={`badge ${agent.online ? 'badge-online' : 'badge-offline'}`}>
				{agent.online ? 'online' : 'offline'}
			</span>
		</div>
		<a class="btn secondary small-btn" href={`/projects/${projectId}/machines`}>
			All machines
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
				disabled={!agent.online || activeAction != null}
				title={agent.online ? 'Reboot machine' : 'Agent is offline'}
				onclick={() => runAction('reboot')}
			>
				{activeAction === 'reboot' ? 'Requesting…' : 'Reboot'}
			</button>
			<button
				class="danger"
				disabled={!agent.online || activeAction != null}
				title={agent.online ? 'Shut down machine' : 'Agent is offline'}
				onclick={() => runAction('shutdown')}
			>
				{activeAction === 'shutdown' ? 'Requesting…' : 'Shutdown'}
			</button>
		{/if}
		{#if canManageAgents}
			<button class="danger secondary" disabled={removeBusy} onclick={removeAgent}>
				{removeBusy ? 'Removing…' : 'Remove machine'}
			</button>
		{/if}
	</div>

	{#if canOpenConsole}
		<section class="console-panel" aria-label="Machine console">
			{#if consoleMode === null}
				<div class="console-idle">
					<button
						type="button"
						class="console-launch"
						disabled={!agent.online}
						title={agent.online ? 'Open VNC console' : 'Agent is offline'}
						onclick={() => (consoleMode = 'vnc')}
					>
						VNC
					</button>
					<button
						type="button"
						class="console-launch"
						disabled={!agent.online}
						title={agent.online ? 'Open web terminal' : 'Agent is offline'}
						onclick={() => (consoleMode = 'terminal')}
					>
						Console
					</button>
				</div>
			{:else}
				<div class="console-bar">
					<div class="console-tabs" role="group" aria-label="Console mode">
						<button
							type="button"
							class={consoleMode === 'vnc' ? 'active' : ''}
							aria-pressed={consoleMode === 'vnc'}
							onclick={() => (consoleMode = 'vnc')}
						>
							VNC
						</button>
						<button
							type="button"
							class={consoleMode === 'terminal' ? 'active' : ''}
							aria-pressed={consoleMode === 'terminal'}
							onclick={() => (consoleMode = 'terminal')}
						>
							Console
						</button>
					</div>
					<button
						type="button"
						class="console-close"
						aria-label="Close console"
						onclick={() => (consoleMode = null)}
					>
						Close
					</button>
				</div>
				<div class="console-embed">
					{#if consoleMode === 'vnc'}
						<Vnc projectId={projectId} agentId={agent.id} agentName={agent.name} />
					{:else}
						<Terminal projectId={projectId} agentId={agent.id} />
					{/if}
				</div>
			{/if}
		</section>
	{/if}

	<div class="overview-grid" aria-label="Current machine metrics">
		<div class="stat-card">
			<span class="stat-label">CPU</span>
			<strong>{agent.cpu_percent != null ? `${agent.cpu_percent.toFixed(1)}%` : '—'}</strong>
		</div>
		<div class="stat-card">
			<span class="stat-label">Memory</span>
			<strong>
				{formatBytes(agent.memory_used_bytes)} / {formatBytes(agent.memory_total_bytes)}
			</strong>
		</div>
		<div class="stat-card">
			<span class="stat-label">Disk</span>
			<strong>
				{formatBytes(agent.disk_used_bytes)} / {formatBytes(agent.disk_total_bytes)}
			</strong>
		</div>
		<div class="stat-card">
			<span class="stat-label">Uptime</span>
			<strong>{formatDuration(agent.uptime_seconds)}</strong>
		</div>
	</div>

	<section class="section-head">
		<div>
			<h2>Resource history</h2>
			<p class="muted small">
				Last seen {formatRelative(agent.last_seen_at)}{#if lastMetricsAt}· updated {formatRelative(
						lastMetricsAt
					)}{/if}
			</p>
		</div>
		<button class="secondary small-btn" onclick={() => loadMetrics()} disabled={metricsLoading}>
			{metricsLoading ? 'Refreshing…' : 'Refresh'}
		</button>
	</section>

	{#if metricsError}
		<p class="error">{metricsError}</p>
	{/if}

	<div class="histogram-grid">
		<MetricChart
			title="CPU usage"
			subtitle="Last 60 minutes"
			samples={cpuSeries}
			unit="%"
			max={100}
			tone="cpu"
		/>
		<MetricChart
			title="Memory usage"
			subtitle="Used of total"
			samples={memorySeries}
			unit="%"
			max={100}
			tone="memory"
			detail={latestSample
				? `${formatBytes(latestSample.memory_used_bytes)} / ${formatBytes(latestSample.memory_total_bytes)}`
				: ''}
		/>
		<MetricChart
			title="Disk usage"
			subtitle="Used of total"
			samples={diskSeries}
			unit="%"
			max={100}
			tone="disk"
			detail={latestSample
				? `${formatBytes(latestSample.disk_used_bytes)} / ${formatBytes(latestSample.disk_total_bytes)}`
				: ''}
		/>
	</div>

	<div class="card">
		<h3>Machine details</h3>
		<div class="meta-grid">
			<div>
				<span class="meta-label">Machine ID</span>
				<code>{agent.id}</code>
			</div>
			<div>
				<span class="meta-label">Hostname</span>
				<code>{agent.hostname}</code>
			</div>
			<div>
				<span class="meta-label">Platform</span>
				<code>{agent.os}/{agent.arch}</code>
			</div>
			<div>
				<span class="meta-label">Agent version</span>
				<code>{agent.agent_version ?? 'unknown'}</code>
			</div>
			<div>
				<span class="meta-label">Last seen</span>
				<code>{formatDateTime(agent.last_seen_at)}</code>
			</div>
			<div>
				<span class="meta-label">Enrolled</span>
				<code>{formatDateTime(agent.created_at)}</code>
			</div>
		</div>
	</div>
{/if}
