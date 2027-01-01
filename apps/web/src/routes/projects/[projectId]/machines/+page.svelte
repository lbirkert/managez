<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { Plus } from '@lucide/svelte';
	import Avatar from '#lib/Avatar.svelte';
	import {
		agentProviders,
		api,
		formatBytes,
		formatDuration,
		formatRelative,
		hasPermission,
		loadAgents,
		projectState,
		providerLabel,
		resourceProviderKind,
		responseError,
		session,
		type Agent,
		type VirtualResource,
		usagePercent
	} from '#lib/state.svelte.js';

	const projectId = $derived(page.params.projectId ?? '');
	const project = $derived(
		session.me?.projects.find((item) => item.project_id === projectId) ?? null
	);
	const canReadAgents = $derived(hasPermission(project, 'agents.read'));
	const canManageAgents = $derived(hasPermission(project, 'agents.manage'));
	const canViewDetails = $derived(hasPermission(project, 'agents.details.read'));
	const canViewMetrics = $derived(hasPermission(project, 'agents.metrics.read'));
	const agents = $derived(
		projectState.loadedProjectId === projectId ? projectState.agents : []
	);
	type MachineRow = {
		key: string;
		isAgent: boolean;
		agent: Agent;
		resource: VirtualResource | null;
		online: boolean;
		name: string;
		avatarUrl: string | undefined;
		cpu: number | null;
		memoryUsed: number | null;
		memoryTotal: number | null;
		diskUsed: number | null;
		diskTotal: number | null;
		href: string;
	};
	const machineRows = $derived.by<MachineRow[]>(() =>
		agents.flatMap((agent) => {
			const rows: MachineRow[] = [
				{
					key: `agent-${agent.id}`,
					isAgent: true,
					agent,
					resource: null,
					online: agent.online,
					name: agent.name,
					avatarUrl: agent.avatar_url,
					cpu: agent.cpu_percent,
					memoryUsed: agent.memory_used_bytes,
					memoryTotal: agent.memory_total_bytes,
					diskUsed: agent.disk_used_bytes,
					diskTotal: agent.disk_total_bytes,
					href: `/projects/${projectId}/machines/${agent.id}`
				}
			];
			for (const resource of agent.resources ?? []) {
				rows.push({
					key: `resource-${resource.id}`,
					isAgent: false,
					agent,
					resource,
					online: agent.online && resource.state === 'running',
					name: resource.name,
					avatarUrl: resource.avatar_url,
					cpu: resource.cpu_percent ?? null,
					memoryUsed: resource.memory_used_bytes ?? null,
					memoryTotal: resource.memory_total_bytes ?? null,
					diskUsed: resource.disk_used_bytes ?? null,
					diskTotal: resource.disk_total_bytes ?? null,
					href: `/projects/${projectId}/machines/${resource.id}`
				});
			}
			return rows;
		})
	);
	const machineStats = $derived.by(() => {
		let online = 0;
		let cpuSum = 0;
		let cpuCores = 0;
		let memoryUsed = 0;
		let memoryTotal = 0;
		let diskUsed = 0;
		let diskTotal = 0;
		for (const row of machineRows) {
			if (row.online) online += 1;
			// Child resources live inside their host machine, so summing their
			// usage together with the host would double-count memory and disk.
			if (!row.online || !row.isAgent) continue;
			cpuSum += row.cpu ?? 0;
			cpuCores += row.agent.host_info?.cpu_logical_cores ?? 0;
			memoryUsed += row.memoryUsed ?? 0;
			memoryTotal += row.memoryTotal ?? 0;
			diskUsed += row.diskUsed ?? 0;
			diskTotal += row.diskTotal ?? 0;
		}
		return {
			online,
			total: machineRows.length,
			cpuSum,
			cpuCores,
			memoryUsed,
			memoryTotal,
			diskUsed,
			diskTotal
		};
	});

	let addBusy = $state(false);
	let addError = $state('');

	$effect(() => {
		if (
			projectId &&
			canReadAgents &&
			projectState.loadedProjectId !== projectId &&
			!projectState.loading
		) {
			void loadAgents(projectId);
		}
	});

	async function addMachine() {
		if (!projectId || addBusy) return;
		addBusy = true;
		addError = '';
		try {
			const res = await api(`/api/projects/${projectId}/machines`, {
				method: 'POST',
				body: JSON.stringify({})
			});
			if (!res.ok) {
				addError = await responseError(res, 'Could not add machine');
				return;
			}
			const created = (await res.json()) as { id: string };
			await loadAgents(projectId, true);
			await goto(`/projects/${projectId}/machines/${created.id}`);
		} catch {
			addError = 'API unreachable';
		} finally {
			addBusy = false;
		}
	}
</script>

{#if !project}
	<div class="card empty">
		<h3>Project unavailable</h3>
		<p class="muted">Create a project first.</p>
		<a class="btn" href="/projects/new">Create project</a>
	</div>
{:else if !canReadAgents}
	<div class="card empty">
		<h3>Permission required</h3>
		<p class="muted">You need the Read machines permission to view machines.</p>
		<a class="btn" href="/projects">Back to projects</a>
	</div>
{:else}
	<section class="section-head">
		<div>
			<h2>Machines</h2>
			<p class="muted">
				Agents connect outbound to managez. No inbound firewall rules are required.
			</p>
		</div>
		<div class="section-actions">
			<button
				type="button"
				class="secondary"
				onclick={() => loadAgents(projectId)}
				disabled={projectState.loading}
			>
				{projectState.loading ? 'Refreshing…' : 'Refresh'}
			</button>
			{#if canManageAgents}
				<button type="button" onclick={addMachine} disabled={addBusy}>
					<Plus size={14} strokeWidth={2} aria-hidden="true" />
					{addBusy ? 'Adding…' : 'Add machine'}
				</button>
			{/if}
		</div>
	</section>

	<div class="overview-grid" aria-label="Live fleet overview">
		<div class="stat-card">
			<span class="stat-label">Machines online</span>
			<strong>{machineStats.online} / {machineStats.total}</strong>
		</div>
		{#if canViewMetrics}
			<div class="stat-card">
				<span class="stat-label">CPU (cores online)</span>
				<strong>
					{machineStats.cpuCores > 0
						? `${machineStats.cpuSum.toFixed(1)}% / ${machineStats.cpuCores} Cores`
						: '—'}
				</strong>
			</div>
			<div class="stat-card">
				<span class="stat-label">Memory (online)</span>
				<strong>{formatBytes(machineStats.memoryUsed)} / {formatBytes(machineStats.memoryTotal)}</strong>
			</div>
			<div class="stat-card">
				<span class="stat-label">Disk (online)</span>
				<strong>{formatBytes(machineStats.diskUsed)} / {formatBytes(machineStats.diskTotal)}</strong>
			</div>
		{/if}
	</div>

	{#if addError}
		<p class="error">{addError}</p>
	{/if}
	{#if projectState.error}
		<p class="error">{projectState.error}</p>
	{/if}

	{#if agents.length === 0 && !projectState.loading}
		<div class="card empty">
			<h3>No machines yet</h3>
			<p class="muted">
				Click <strong>Add machine</strong>, then use the <strong>Install Agent</strong> popup
				on its page to install the agent.
			</p>
		</div>
	{:else}
		<div class="agents-list">
			{#each machineRows as row (row.key)}
				<a class={`agent-row ${row.online ? 'online' : 'offline'}`} href={row.href}>
					<div class="agent-row-main">
						<div class="agent-row-title">
							<Avatar name={row.name} url={row.avatarUrl} size={30} />
							<h3>{row.name}</h3>
							<span class="badge-line">
								<span class={`badge ${row.online ? 'badge-online' : 'badge-offline'}`}>
									{row.isAgent
										? row.agent.online
											? 'online'
											: 'offline'
										: row.resource?.state}
								</span>
								{#if row.isAgent && canViewDetails && !row.agent.hostname}
									<span class="badge">install pending</span>
								{/if}
								{#if row.isAgent && row.agent.transient}
									<span class="badge">transient</span>
								{/if}
								{#if row.isAgent && row.agent.updating_version}
									<span class="badge badge-update">updating…</span>
								{:else if row.isAgent && row.agent.update_available}
									<span class="badge badge-update">update available</span>
								{/if}
								{#if row.isAgent}
									{#each agentProviders(row.agent) as provider (provider.provider)}
										<span class="badge badge-provider">{providerLabel(provider.provider)}</span>
									{/each}
								{/if}
								{#if !row.isAgent && row.resource}
									<span class="badge">{row.resource.kind}</span>
									{#if resourceProviderKind(row.resource.kind)}
										<span class="badge badge-provider">
											{providerLabel(resourceProviderKind(row.resource.kind))}
										</span>
									{/if}
								{/if}
							</span>
						</div>
						{#if row.isAgent}
							{#if canViewDetails}
								{#if row.agent.hostname}
									<p class="muted small">
										{row.agent.hostname} · {row.agent.os}/{row.agent.arch}
										{#if row.agent.agent_version}· v{row.agent.agent_version}{/if}
									</p>
									<p class="muted small">
										Last seen {formatRelative(row.agent.last_seen_at)} · Uptime
										{formatDuration(row.agent.uptime_seconds)}
									</p>
								{:else}
									<p class="muted small">Agent not installed yet — open this machine to install it.</p>
								{/if}
							{/if}
						{:else if row.resource}
							{#if canViewDetails}
								<p class="muted small">
									{#if row.resource.image}{row.resource.image}{/if}
									{#if row.resource.node}
										{row.resource.image ? ' · ' : ''}{row.resource.node}
									{/if}
									{#if row.resource.uptime_seconds != null}
										· Uptime {formatDuration(row.resource.uptime_seconds)}
									{/if}
								</p>
							{/if}
							<p class="muted small">Host: {row.agent.name}</p>
						{/if}
					</div>

					{#if canViewMetrics}
						<div class="metrics agent-row-metrics">
						<div class="metric">
							<div class="metric-label">
								<span>CPU</span>
								<span>{row.cpu != null ? `${row.cpu.toFixed(1)}%` : '—'}</span>
							</div>
							<div class="bar">
								<span
									style={`width: ${usagePercent(row.cpu, Math.max(100, (row.agent.host_info?.cpu_logical_cores ?? 1) * 100))}%`}
								></span>
							</div>
						</div>
						<div class="metric">
							<div class="metric-label">
								<span>Memory</span>
								<span>{formatBytes(row.memoryUsed)} / {formatBytes(row.memoryTotal)}</span>
							</div>
							<div class="bar">
								<span style={`width: ${usagePercent(row.memoryUsed, row.memoryTotal)}%`}>
								</span>
							</div>
						</div>
						<div class="metric">
							<div class="metric-label">
								<span>Disk</span>
								<span>{formatBytes(row.diskUsed)} / {formatBytes(row.diskTotal)}</span>
							</div>
							<div class="bar">
								<span style={`width: ${usagePercent(row.diskUsed, row.diskTotal)}%`}></span>
							</div>
						</div>
						</div>
					{/if}
				</a>
			{/each}
		</div>
	{/if}
{/if}
