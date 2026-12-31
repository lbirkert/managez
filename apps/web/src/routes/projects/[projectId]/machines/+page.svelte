<script lang="ts">
	import { onDestroy } from 'svelte';
	import { page } from '$app/state';
	import Avatar from '#lib/Avatar.svelte';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import {
		api,
		apiBase,
		formatBytes,
		formatDuration,
		formatRelative,
		loadAgents,
		projectState,
		providerLabel,
		responseError,
		session,
		type Agent,
		type VirtualResource,
		usagePercent
	} from '#lib/state.svelte.js';

	type InstallMode = 'system' | 'user' | 'transient' | 'transient-root';

	type InstallTarget = {
		target: string;
		label: string;
		available?: boolean;
		commands?: Partial<Record<InstallMode, string | null>>;
		command?: string | null;
	};

	type IssuedToken = {
		id: string;
		token: string;
		expires_at: string;
		created_at?: string;
		install_command: string | null;
		install_commands?: InstallTarget[];
	};

	const projectId = $derived(page.params.projectId ?? '');
	const project = $derived(
		session.me?.projects.find((item) => item.project_id === projectId) ?? null
	);
	const canManageAgents = $derived(project ? ['owner', 'admin'].includes(project.role) : false);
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
		let cpuCount = 0;
		let cpuSum = 0;
		let memoryUsed = 0;
		let memoryTotal = 0;
		let diskUsed = 0;
		let diskTotal = 0;
		for (const row of machineRows) {
			if (!row.online) continue;
			online += 1;
			if (row.cpu != null) {
				cpuSum += row.cpu;
				cpuCount += 1;
			}
			memoryUsed += row.memoryUsed ?? 0;
			memoryTotal += row.memoryTotal ?? 0;
			diskUsed += row.diskUsed ?? 0;
			diskTotal += row.diskTotal ?? 0;
		}
		return {
			online,
			total: machineRows.length,
			avgCpu: cpuCount > 0 ? cpuSum / cpuCount : null,
			memoryUsed,
			memoryTotal,
			diskUsed,
			diskTotal
		};
	});

	let enrollMinutes = $state(60);
	let tokenBusy = $state(false);
	let issuedToken = $state<IssuedToken | null>(null);
	let pendingTokens = $state<IssuedToken[]>([]);
	let pendingLoading = $state(false);
	let pendingError = $state('');
	let pendingBusyId = $state<string | null>(null);
	let selectedInstallTarget = $state('');
	let selectedInstallMode = $state<InstallMode>('system');
	let tokenError = $state('');
	let copyStatus = $state('');
	let copyTimer: ReturnType<typeof setTimeout> | undefined;
	let pendingProjectId = '';

	const installTargets = $derived(issuedToken?.install_commands ?? []);
	const activeInstallTarget = $derived(
		installTargets.find((target) => target.target === selectedInstallTarget) ??
			installTargets[0] ??
			null
	);
	const installBase = $derived(
		(apiBase || (typeof window !== 'undefined' ? window.location.origin : '')).replace(
			/\/$/,
			''
		)
	);
	const installCommand = $derived.by(() => {
		if (!issuedToken || !activeInstallTarget) return '';
		const fromTarget =
			activeInstallTarget.commands?.[selectedInstallMode] ?? activeInstallTarget.command ?? null;
		if (fromTarget) return fromTarget;
		const base = installBase;
		if (activeInstallTarget.target === 'windows') {
			const psQuote = (value: string) => `'${value.replace(/'/g, "''")}'`;
			return `powershell -NoProfile -ExecutionPolicy Bypass -Command "& ([scriptblock]::Create((Invoke-RestMethod -UseBasicParsing ${psQuote(`${base}/api/agent/install.ps1`)}))) -Token ${psQuote(issuedToken.token)} -Mode ${psQuote(selectedInstallMode)}"`;
		}
		const quote = (value: string) => `'${value.replace(/'/g, "'\\''")}'`;
		const runner =
			selectedInstallMode === 'system' || selectedInstallMode === 'transient-root' ? 'sudo sh' : 'sh';
		return `curl -fsSL ${quote(base)}/api/agent/install.sh | ${runner} -s -- --token ${quote(issuedToken.token)} --mode ${selectedInstallMode}`;
	});
	const uninstallCommand = $derived.by(() => {
		const base = installBase;
		const mode = selectedInstallMode === 'system' ? 'system' : 'user';
		if (activeInstallTarget?.target === 'windows') {
			const psQuote = (value: string) => `'${value.replace(/'/g, "''")}'`;
			return `powershell -NoProfile -ExecutionPolicy Bypass -Command "& ([scriptblock]::Create((Invoke-RestMethod -UseBasicParsing ${psQuote(`${base}/api/agent/uninstall.ps1`)}))) -Mode ${psQuote(mode)}"`;
		}
		const quote = (value: string) => `'${value.replace(/'/g, "'\\''")}'`;
		const runner = mode === 'system' ? 'sudo sh' : 'sh';
		return `curl -fsSL ${quote(base)}/api/agent/uninstall.sh | ${runner} -s -- --mode ${mode}`;
	});
	const installModes: { value: InstallMode; label: string; hint: string }[] = [
		{
			value: 'system',
			label: 'System service',
			hint: 'Requires sudo; installs a systemd/launchd service.'
		},
		{
			value: 'user',
			label: 'User service',
			hint: 'No root; installs a user systemd/launchd service.'
		},
		{
			value: 'transient',
			label: 'Transient',
			hint: 'Test mode: no install or config; removed from the dashboard when stopped.'
		},
		{
			value: 'transient-root',
			label: 'Transient (root)',
			hint: 'Test mode as root (sudo): no install or config; enables automatic host setup.'
		}
	];

	$effect(() => {
		if (projectId && projectState.loadedProjectId !== projectId && !projectState.loading) {
			void loadAgents(projectId);
		}
	});

	$effect(() => {
		if (!projectId || !canManageAgents) return;
		if (pendingProjectId === projectId) return;
		pendingProjectId = projectId;
		void loadPendingTokens();
	});

	onDestroy(() => {
		if (copyTimer) clearTimeout(copyTimer);
	});

	async function loadPendingTokens() {
		if (!projectId) return;
		pendingLoading = true;
		pendingError = '';
		try {
			const res = await api(`/api/projects/${projectId}/agents/enrollment-tokens`);
			if (!res.ok) {
				pendingError = await responseError(res, 'Failed to load pending links');
				return;
			}
			const payload = (await res.json()) as { tokens: IssuedToken[] };
			pendingTokens = payload.tokens;
		} catch {
			pendingError = 'API unreachable';
		} finally {
			pendingLoading = false;
		}
	}

	async function createEnrollmentToken(event: SubmitEvent) {
		event.preventDefault();
		if (!projectId) return;
		tokenBusy = true;
		tokenError = '';
		copyStatus = '';
		try {
			const res = await api(`/api/projects/${projectId}/agents/enrollment-tokens`, {
				method: 'POST',
				body: JSON.stringify({ expires_in_minutes: enrollMinutes })
			});
			if (!res.ok) {
				tokenError = await responseError(res, 'Request failed');
				return;
			}
			issuedToken = (await res.json()) as IssuedToken;
			const targets = issuedToken.install_commands ?? [];
			selectedInstallTarget = targets[0]?.target ?? '';
			selectedInstallMode = 'system';
			await loadPendingTokens();
		} catch {
			tokenError = 'API unreachable';
		} finally {
			tokenBusy = false;
		}
	}

	function showPendingToken(token: IssuedToken) {
		issuedToken = token;
		selectedInstallTarget = token.install_commands?.[0]?.target ?? '';
		selectedInstallMode = 'system';
		document.getElementById('install-command')?.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
	}

	async function deletePendingToken(token: IssuedToken) {
		const confirmed = await confirmAction({
			title: 'Remove pending link',
			message: 'Remove this pending add link? It will no longer be usable to enroll a machine.',
			confirmLabel: 'Remove',
			danger: true
		});
		if (!confirmed) return;
		pendingBusyId = token.id;
		pendingError = '';
		try {
			const res = await api(
				`/api/projects/${projectId}/agents/enrollment-tokens/${token.id}`,
				{ method: 'DELETE' }
			);
			if (!res.ok && res.status !== 204) {
				pendingError = await responseError(res, 'Could not remove pending link');
				return;
			}
			if (issuedToken?.id === token.id) issuedToken = null;
			await loadPendingTokens();
		} catch {
			pendingError = 'API unreachable';
		} finally {
			pendingBusyId = null;
		}
	}

	async function copyText(text: string, label: string) {
		try {
			await navigator.clipboard.writeText(text);
			copyStatus = `${label} copied`;
		} catch {
			copyStatus = 'Copy failed';
		}
		if (copyTimer) clearTimeout(copyTimer);
		copyTimer = setTimeout(() => (copyStatus = ''), 2000);
	}
</script>

{#if !project}
	<div class="card empty">
		<h3>Project unavailable</h3>
		<p class="muted">Create a project first.</p>
		<a class="btn" href="/projects/new">Create project</a>
	</div>
{:else}
	<div class="overview-grid" aria-label="Live fleet overview">
		<div class="stat-card">
			<span class="stat-label">Machines online</span>
			<strong>{machineStats.online} / {machineStats.total}</strong>
		</div>
		<div class="stat-card">
			<span class="stat-label">Average CPU</span>
			<strong>{machineStats.avgCpu != null ? `${machineStats.avgCpu.toFixed(1)}%` : '—'}</strong>
		</div>
		<div class="stat-card">
			<span class="stat-label">Memory (online)</span>
			<strong>{formatBytes(machineStats.memoryUsed)} / {formatBytes(machineStats.memoryTotal)}</strong>
		</div>
		<div class="stat-card">
			<span class="stat-label">Disk (online)</span>
			<strong>{formatBytes(machineStats.diskUsed)} / {formatBytes(machineStats.diskTotal)}</strong>
		</div>
	</div>

	<section class="section-head">
		<div>
			<h2>Machines</h2>
			<p class="muted">
				Agents connect outbound to mangez. No inbound firewall rules are required.
			</p>
		</div>
		<button
			class="secondary"
			onclick={() => loadAgents(projectId)}
			disabled={projectState.loading}
		>
			{projectState.loading ? 'Refreshing…' : 'Refresh'}
		</button>
	</section>

	{#if projectState.error}
		<p class="error">{projectState.error}</p>
	{/if}

	{#if agents.length === 0 && !projectState.loading}
		<div class="card empty">
			<h3>No machines yet</h3>
			<p class="muted">
				Generate a one-time enrollment command below and run it on the machine you want to
				manage.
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
								{#if row.isAgent && row.agent.transient}
									<span class="badge">transient</span>
								{/if}
								{#if row.isAgent && row.agent.update_available}
									<span class="badge badge-update">update available</span>
								{/if}
								{#if row.isAgent && row.agent.provider_kind}
									<span class="badge badge-provider">{providerLabel(row.agent.provider_kind)}</span>
								{/if}
								{#if !row.isAgent && row.resource}
									<span class="badge">{row.resource.kind}</span>
									{#if row.agent.provider_kind}
										<span class="badge badge-provider">
											{providerLabel(row.agent.provider_kind)}
										</span>
									{/if}
								{/if}
							</span>
						</div>
						{#if row.isAgent}
							<p class="muted small">
								{row.agent.hostname} · {row.agent.os}/{row.agent.arch}
								{#if row.agent.agent_version}· v{row.agent.agent_version}{/if}
							</p>
							<p class="muted small">
								Last seen {formatRelative(row.agent.last_seen_at)} · Uptime
								{formatDuration(row.agent.uptime_seconds)}
							</p>
						{:else if row.resource}
							<p class="muted small">
								{#if row.resource.image}{row.resource.image}{/if}
								{#if row.resource.node}
									{row.resource.image ? ' · ' : ''}{row.resource.node}
								{/if}
								{#if row.resource.uptime_seconds != null}
									· Uptime {formatDuration(row.resource.uptime_seconds)}
								{/if}
							</p>
							<p class="muted small">Host: {row.agent.name}</p>
						{/if}
					</div>

					<div class="metrics agent-row-metrics">
						<div class="metric">
							<div class="metric-label">
								<span>CPU</span>
								<span>{row.cpu != null ? `${row.cpu.toFixed(1)}%` : '—'}</span>
							</div>
							<div class="bar">
								<span style={`width: ${usagePercent(row.cpu, 100)}%`}></span>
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
				</a>
			{/each}
		</div>
	{/if}

	{#if canManageAgents}
		<div class="card">
			<h2>Add a machine</h2>
			<p class="muted small">
				Create a one-time enrollment token, then run the generated command on the target
				machine.
			</p>
			<form class="enroll-form" onsubmit={createEnrollmentToken}>
				<div class="form-row">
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

			<div class="pending-links">
				<div class="pending-head">
					<h3>Pending add links</h3>
					<span class="muted small">
						{pendingLoading ? 'Loading…' : `${pendingTokens.length} pending`}
					</span>
				</div>
				{#if pendingError}
					<p class="error">{pendingError}</p>
				{/if}
				{#if pendingTokens.length === 0 && !pendingLoading}
					<p class="muted small">No pending enrollment links.</p>
				{:else}
					<div class="pending-list">
						{#each pendingTokens as token (token.id)}
							<div class="pending-row">
								<div class="pending-main">
									<strong>Enrollment link</strong>
									<span class="muted small">
										Expires {formatRelative(token.expires_at)} · {token.token}
									</span>
								</div>
								<div class="inline-actions">
									<button
										type="button"
										class="secondary small-btn"
										onclick={() => showPendingToken(token)}
									>
										Show command
									</button>
									<button
										type="button"
										class="danger small-btn"
										disabled={pendingBusyId === token.id}
										onclick={() => deletePendingToken(token)}
									>
										{pendingBusyId === token.id ? 'Removing…' : 'Remove'}
									</button>
								</div>
							</div>
						{/each}
					</div>
				{/if}
			</div>

			{#if issuedToken}
				<div class="install-box" id="install-command">
					<div class="install-head">
						<strong>Install command</strong>
						<span class="muted small">
							Expires {formatRelative(issuedToken.expires_at)}
						</span>
					</div>
					{#if activeInstallTarget && !activeInstallTarget.commands?.system}
						<p class="hint">
							PUBLIC_URL is not configured on the API server, so the command uses the current
							origin and embeds the server URL when downloaded.
						</p>
					{/if}
					{#if installTargets.length > 0}
						<div class="segmented install-options" role="group" aria-label="Install target and run mode">
							{#each installTargets as target (target.target)}
								<button
									type="button"
									class={`segment${selectedInstallTarget === target.target ? ' active' : ''}`}
									aria-pressed={selectedInstallTarget === target.target}
									title={`Install on ${target.label}`}
									onclick={() => (selectedInstallTarget = target.target)}
								>
									{target.label}
								</button>
							{/each}
							<span class="segment-divider" aria-hidden="true"></span>
							{#each installModes as installMode (installMode.value)}
								<button
									type="button"
									class={`segment${selectedInstallMode === installMode.value ? ' active' : ''}`}
									aria-pressed={selectedInstallMode === installMode.value}
									title={installMode.hint}
									onclick={() => (selectedInstallMode = installMode.value)}
								>
									{installMode.label}
								</button>
							{/each}
						</div>
					{/if}
					<pre class="command">{installCommand}</pre>
					<div class="install-actions">
						<button type="button" onclick={() => copyText(installCommand, 'Command')}>
							{copyStatus || 'Copy command'}
						</button>
						<button type="button" class="secondary" onclick={() => (issuedToken = null)}>
							Dismiss
						</button>
						<span class="muted small">Token: {issuedToken.token}</span>
					</div>
					{#if selectedInstallMode === 'system' || selectedInstallMode === 'user'}
						<details class="uninstall-details">
							<summary>Uninstall command</summary>
							<p class="muted small">
								Remove the launcher, configuration, and service for the selected run mode.
							</p>
							<pre class="command">{uninstallCommand}</pre>
							<button
								type="button"
								class="secondary small-btn"
								onclick={() => copyText(uninstallCommand, 'Uninstall command')}
							>
								Copy uninstall command
							</button>
						</details>
					{/if}
				</div>
			{/if}
		</div>
	{:else}
		<p class="muted small">
			Your role can view machines but does not have permission to enroll or remove them.
		</p>
	{/if}
{/if}
