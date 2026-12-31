<script lang="ts">
	import { onDestroy } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { Check, Copy, X } from '@lucide/svelte';
	import Avatar from '#lib/Avatar.svelte';
	import AvatarControls from '#lib/AvatarControls.svelte';
	import MetricChart from '#lib/MetricChart.svelte';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import Terminal from '#lib/Terminal.svelte';
	import VirtualResources from '#lib/VirtualResources.svelte';
	import Vnc from '#lib/Vnc.svelte';
	import {
		api,
		formatBytes,
		formatDateTime,
		formatDuration,
		formatRelative,
		loadAgents,
		projectState,
		providerLabel,
		responseError,
		session,
		setAgentAvatar,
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
	let updateBusy = $state(false);
	let removeBusy = $state(false);
	let consoleMode = $state<'vnc' | 'terminal' | null>(null);
	let nameDraft = $state('');
	let renameFocused = $state(false);
	let renameBusy = $state(false);
	let renameError = $state('');
	let renameTimer: ReturnType<typeof setTimeout> | undefined;
	let renameBase = '';
	let metricsTimer: ReturnType<typeof setInterval> | undefined;
	let loadedKey = '';
	let detailsCopied = $state(false);
	let detailsCopyTimer: ReturnType<typeof setTimeout> | undefined;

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
	const hostInfo = $derived(agent?.host_info ?? null);
	const osDisplay = $derived.by(() => {
		const name = hostInfo?.os_name?.trim();
		const version = hostInfo?.os_version?.trim();
		if (name && version && !name.toLowerCase().includes(version.toLowerCase())) {
			return `${name} ${version}`;
		}
		return name || version || `${agent?.os ?? 'unknown'}/${agent?.arch ?? 'unknown'}`;
	});
	const cpuDisplay = $derived.by(() => {
		const model = hostInfo?.cpu_model?.trim();
		const physical = hostInfo?.cpu_physical_cores;
		const logical = hostInfo?.cpu_logical_cores;
		const counts =
			physical && logical && physical !== logical
				? `${physical} cores / ${logical} threads`
				: physical
					? `${physical} cores`
					: logical
						? `${logical} threads`
						: '';
		if (model && counts) return `${model} · ${counts}`;
		return model || counts || null;
	});
	const memoryDisplay = $derived.by(() => {
		const total = hostInfo?.memory_total_bytes ?? agent?.memory_total_bytes;
		return total != null ? formatBytes(total) : null;
	});
	const memoryTypeDisplay = $derived.by(() => {
		const type = hostInfo?.memory_type?.trim();
		const speed = hostInfo?.memory_speed_mhz;
		if (type && speed) return `${type} · ${speed} MHz`;
		if (type) return type;
		if (speed) return `${speed} MHz`;
		return null;
	});
	const storageDevices = $derived(
		Array.isArray(hostInfo?.storage_devices) ? hostInfo.storage_devices : []
	);
	const providerInfoFields = $derived(
		Array.isArray(agent?.provider_info) ? agent.provider_info : []
	);
	const resourceHeading = $derived(
		agent?.provider_kind === 'docker' ? 'Containers' : 'Virtual machines & containers'
	);
	const detailLines = $derived.by(() => {
		if (!agent) return [];
		const lines: { label: string; value: string }[] = [
			{ label: 'OS', value: osDisplay },
			...(hostInfo?.kernel_version ? [{ label: 'Kernel', value: hostInfo.kernel_version }] : []),
			...(hostInfo?.machine_model
				? [{ label: 'Machine model', value: hostInfo.machine_model }]
				: []),
			{ label: 'Hostname', value: agent.hostname },
			{ label: 'Platform', value: `${agent.os}/${agent.arch}` },
			{
				label: 'Virtualization',
				value: agent.provider_kind ? providerLabel(agent.provider_kind) : 'None detected'
			},
			{ label: 'Agent version', value: agent.agent_version ?? 'unknown' },
			{ label: 'Machine ID', value: agent.id },
			{ label: 'Last seen', value: formatDateTime(agent.last_seen_at) },
			{ label: 'Enrolled', value: formatDateTime(agent.created_at) },
			{ label: 'CPU', value: cpuDisplay ?? '—' },
			{ label: 'Memory', value: memoryDisplay ?? '—' },
			{ label: 'RAM type', value: memoryTypeDisplay ?? 'unknown' }
		];
		for (const device of storageDevices) {
			const parts = [device.name];
			if (device.model) parts.push(device.model);
			if (device.kind) parts.push(device.kind);
			if (device.size_bytes != null) parts.push(formatBytes(device.size_bytes));
			if (device.mount_point) parts.push(device.mount_point);
			if (device.file_system) parts.push(device.file_system);
			lines.push({ label: 'Storage', value: parts.join(' · ') });
		}
		return lines;
	});
	const detailLinesText = $derived(
		detailLines.map((line) => `${line.label}: ${line.value}`).join('\n')
	);

	$effect(() => {
		const current = agent;
		if (!current) return;
		if (!renameFocused) {
			if (renameBase !== current.name) {
				renameBase = current.name;
				nameDraft = current.name;
			}
		} else {
			renameBase = current.name;
		}
	});

	$effect(() => {
		const key = `${projectId}/${agentId}`;
		if (!projectId || !agentId || loadedKey === key) return;
		loadedKey = key;
		samples = [];
		metricsError = '';
		actionMessage = '';
		actionError = '';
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
		if (renameTimer) clearTimeout(renameTimer);
		if (detailsCopyTimer) clearTimeout(detailsCopyTimer);
	});

	async function copyDetails() {
		try {
			await navigator.clipboard.writeText(detailLinesText);
			detailsCopied = true;
		} catch {
			detailsCopied = false;
		}
		if (detailsCopyTimer) clearTimeout(detailsCopyTimer);
		detailsCopyTimer = setTimeout(() => (detailsCopied = false), 2000);
	}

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
		const confirmed = await confirmAction({
			title: action === 'shutdown' ? 'Shutdown machine' : 'Reboot machine',
			message: `Are you sure you want to ${label} "${agent.name}"?`,
			confirmLabel: action === 'shutdown' ? 'Shutdown' : 'Reboot',
			danger: action === 'shutdown'
		});
		if (!confirmed) return;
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

	async function updateAgent() {
		if (!agent || !agent.online || agent.transient) return;
		const confirmed = await confirmAction({
			title: 'Update agent',
			message: `Update agent on "${agent.name}"? The agent will restart and fetch the version matching the server.`,
			confirmLabel: 'Update agent'
		});
		if (!confirmed) return;
		updateBusy = true;
		actionMessage = '';
		actionError = '';
		try {
			const res = await api(`/api/projects/${projectId}/agents/${agentId}/update`, {
				method: 'POST'
			});
			if (!res.ok) {
				actionError = await responseError(res, 'Could not update agent');
				return;
			}
			actionMessage = 'Update requested. The agent is restarting.';
		} catch {
			actionError = 'API unreachable';
		} finally {
			updateBusy = false;
		}
	}

	function scheduleRename() {
		if (renameTimer) clearTimeout(renameTimer);
		renameTimer = setTimeout(() => {
			renameTimer = undefined;
			void saveRename();
		}, 700);
	}

	async function saveRename() {
		if (!agent || !projectId || !agentId || renameBusy || !canManageAgents) return;
		if (renameTimer) {
			clearTimeout(renameTimer);
			renameTimer = undefined;
		}
		const nextName = nameDraft.trim();
		if (nextName === agent.name) {
			nameDraft = agent.name;
			renameError = '';
			return;
		}
		if (!nextName) {
			renameError = 'Machine name cannot be empty.';
			return;
		}
		if (nextName.length > 100) {
			renameError = 'Machine name must be at most 100 characters.';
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
			nameDraft = nextName;
			await loadAgents(projectId, true);
		} catch {
			renameError = 'API unreachable';
		} finally {
			renameBusy = false;
		}
	}

	function handleNameBlur() {
		renameFocused = false;
		if (renameTimer) {
			clearTimeout(renameTimer);
			renameTimer = undefined;
		}
		if (!nameDraft.trim()) {
			nameDraft = agent?.name ?? '';
			renameError = '';
			return;
		}
		void saveRename();
	}

	function handleNameKeydown(event: KeyboardEvent) {
		if (event.key === 'Enter') {
			event.preventDefault();
			event.currentTarget instanceof HTMLElement && event.currentTarget.blur();
		} else if (event.key === 'Escape') {
			event.preventDefault();
			nameDraft = agent?.name ?? '';
			renameError = '';
			if (event.currentTarget instanceof HTMLElement) event.currentTarget.blur();
		}
	}

	async function removeAgent() {
		if (!agent) return;
		const confirmed = await confirmAction({
			title: 'Remove machine',
			message: `Remove machine "${agent.name}" from mangez?`,
			confirmLabel: 'Remove machine',
			danger: true
		});
		if (!confirmed) return;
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
			<Avatar name={agent.name} url={agent.avatar_url} size={38} />
			<div class="machine-ident">
				<div class="machine-name-line">
					{#if canManageAgents}
						<input
							class="machine-title-input"
							type="text"
							maxlength="100"
							aria-label="Machine name"
							spellcheck="false"
							value={nameDraft}
							onfocus={() => {
								renameFocused = true;
								renameError = '';
							}}
							oninput={(event) => {
								nameDraft = event.currentTarget.value;
								scheduleRename();
							}}
							onblur={handleNameBlur}
							onkeydown={handleNameKeydown}
						/>
					{:else}
						<h2>{agent.name}</h2>
					{/if}
				</div>
				{#if renameError}
					<p class="error small">{renameError}</p>
				{/if}
			</div>
			<span class={`badge ${agent.online ? 'badge-online' : 'badge-offline'}`}>
				{agent.online ? 'online' : 'offline'}
			</span>
			{#if agent.update_available}
				<span class="badge badge-update">update available</span>
			{/if}
			{#if agent.provider_kind}
				<span class="badge badge-provider">{providerLabel(agent.provider_kind)}</span>
			{/if}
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
		{#if canManageAgents && !agent.transient}
			<button
				class="secondary"
				disabled={!agent.online || activeAction != null || updateBusy}
				title={agent.online
					? agent.update_available
						? 'Fetch the server-matching agent version'
						: 'Re-fetch and restart agent'
					: 'Agent is offline'}
				onclick={updateAgent}
			>
				{updateBusy ? 'Requesting…' : 'Update agent'}
			</button>
		{/if}
		{#if canManageAgents}
			<button class="danger secondary" disabled={removeBusy} onclick={removeAgent}>
				{removeBusy ? 'Removing…' : 'Remove machine'}
			</button>
		{/if}
	</div>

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

	{#if canManageAgents}
		<div class="card">
			<h3>Machine avatar</h3>
			<AvatarControls
				kind="agent"
				ownerId={agent.id}
				name={agent.name}
				url={agent.avatar_url}
				onchange={(url) => setAgentAvatar(agent.id, url)}
			/>
		</div>
	{/if}

	<div class="card machine-details-card">
		<div class="card-head">
			<h3>Machine details</h3>
			<button type="button" class="secondary small-btn details-copy" onclick={copyDetails}>
				{#if detailsCopied}
					<Check size={13} strokeWidth={2} aria-hidden="true" />
					Copied
				{:else}
					<Copy size={13} strokeWidth={2} aria-hidden="true" />
					Copy
				{/if}
			</button>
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

	{#if agent.provider_kind}
		<div class="card virtualization-card">
			<div class="card-head">
				<div>
					<h3>{providerLabel(agent.provider_kind)}</h3>
					<p class="muted small">Virtualization host detected by the agent</p>
				</div>
				<span class="muted small">
					{#if agent.provider_version}v{agent.provider_version}{/if}
				</span>
			</div>
			{#if providerInfoFields.length > 0}
				<div class="meta-grid provider-info-grid">
					{#each providerInfoFields as field (field.label)}
						<div>
							<span class="meta-label">{field.label}</span>
							<code>{field.value}</code>
						</div>
					{/each}
				</div>
			{/if}
			<div class="detail-section">
				<h4 class="detail-subhead">
					{resourceHeading} ({agent.resources?.length ?? 0})
				</h4>
				{#if agent.resources && agent.resources.length > 0}
					<VirtualResources
						projectId={projectId}
						agentId={agent.id}
						resources={agent.resources}
						canControl={canControl}
						online={agent.online}
						onchange={() => loadAgents(projectId, true)}
					/>
				{:else}
					<p class="muted small">
						No {resourceHeading.toLowerCase()} reported by the {providerLabel(agent.provider_kind)} host yet.
					</p>
				{/if}
			</div>
		</div>
	{/if}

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
				<div class="console-embed">
					<button
						type="button"
						class="console-close"
						title="Close console"
						aria-label="Close console"
						onclick={() => (consoleMode = null)}
					>
						<X size={14} strokeWidth={2} aria-hidden="true" />
					</button>
					{#if consoleMode === 'vnc'}
						<Vnc projectId={projectId} agentId={agent.id} agentName={agent.name} />
					{:else}
						<Terminal projectId={projectId} agentId={agent.id} />
					{/if}
				</div>
			{/if}
		</section>
	{/if}
{/if}
