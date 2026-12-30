<script lang="ts">
	import { onDestroy } from 'svelte';
	import { page } from '$app/state';
	import Avatar from '#lib/Avatar.svelte';
	import Terminal from '#lib/Terminal.svelte';
	import Vnc from '#lib/Vnc.svelte';
	import {
		api,
		apiBase,
		formatBytes,
		formatDuration,
		formatRelative,
		loadAgents,
		projectState,
		responseError,
		session,
		usagePercent,
		type Agent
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
		name: string | null;
		expires_at: string;
		install_command: string | null;
		install_commands?: InstallTarget[];
	};

	const projectId = $derived(page.params.projectId ?? '');
	const project = $derived(
		session.me?.projects.find((item) => item.project_id === projectId) ?? null
	);
	const canManageAgents = $derived(project ? ['owner', 'admin'].includes(project.role) : false);
	const canOpenConsole = $derived(
		project ? ['owner', 'admin', 'operator'].includes(project.role) : false
	);
	const agents = $derived(
		projectState.loadedProjectId === projectId ? projectState.agents : []
	);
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

	let enrollName = $state('');
	let enrollMinutes = $state(60);
	let tokenBusy = $state(false);
	let issuedToken = $state<IssuedToken | null>(null);
	let selectedInstallTarget = $state('');
	let selectedInstallMode = $state<InstallMode>('system');
	let tokenError = $state('');
	let copyStatus = $state('');
	let deleteError = $state('');
	let terminalAgent = $state<Agent | null>(null);
	let vncAgent = $state<Agent | null>(null);
	let copyTimer: ReturnType<typeof setTimeout> | undefined;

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
			let command = `powershell -NoProfile -ExecutionPolicy Bypass -Command "& ([scriptblock]::Create((Invoke-RestMethod -UseBasicParsing ${psQuote(`${base}/api/agent/install.ps1`)}))) -Server ${psQuote(base)} -Token ${psQuote(issuedToken.token)} -Target 'windows' -Mode ${psQuote(selectedInstallMode)}`;
			if (issuedToken.name) command += ` -Name ${psQuote(issuedToken.name)}`;
			return command + '"';
		}
		const quote = (value: string) => `'${value.replace(/'/g, "'\\''")}'`;
		const runner =
			selectedInstallMode === 'system' || selectedInstallMode === 'transient-root' ? 'sudo sh' : 'sh';
		let command = `curl -fsSL ${quote(base)}/api/agent/install.sh | ${runner} -s -- --server ${quote(base)} --token ${quote(issuedToken.token)} --target ${quote(activeInstallTarget.target)} --mode ${selectedInstallMode}`;
		if (issuedToken.name) command += ` --name ${quote(issuedToken.name)}`;
		return command;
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

	onDestroy(() => {
		if (copyTimer) clearTimeout(copyTimer);
	});

	async function createEnrollmentToken(event: SubmitEvent) {
		event.preventDefault();
		if (!projectId) return;
		tokenBusy = true;
		tokenError = '';
		copyStatus = '';
		try {
			const res = await api(`/api/projects/${projectId}/agents/enrollment-tokens`, {
				method: 'POST',
				body: JSON.stringify({
					name: enrollName.trim() || undefined,
					expires_in_minutes: enrollMinutes
				})
			});
			if (!res.ok) {
				tokenError = await responseError(res, 'Request failed');
				return;
			}
			issuedToken = (await res.json()) as IssuedToken;
			const targets = issuedToken.install_commands ?? [];
			selectedInstallTarget = targets[0]?.target ?? '';
			selectedInstallMode = 'system';
			enrollName = '';
		} catch {
			tokenError = 'API unreachable';
		} finally {
			tokenBusy = false;
		}
	}

	async function deleteAgent(agent: Agent) {
		if (!window.confirm(`Remove machine "${agent.name}" from mangez?`)) return;
		deleteError = '';
		try {
			const res = await api(`/api/projects/${projectId}/agents/${agent.id}`, {
				method: 'DELETE'
			});
			if (!res.ok && res.status !== 204) {
				deleteError = await responseError(res, 'Delete failed');
				return;
			}
			await loadAgents(projectId, true);
		} catch {
			deleteError = 'API unreachable';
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
	{#if deleteError}
		<p class="error">{deleteError}</p>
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
		<div class="agents-grid">
			{#each agents as agent (agent.id)}
				<article class={`agent-card ${agent.online ? 'online' : 'offline'}`}>
					<div class="agent-head">
						<div class="agent-ident">
							<Avatar name={agent.name} size={34} />
							<div>
								<h3><a class="agent-link" href={`/projects/${projectId}/machines/${agent.id}`}>{agent.name}</a></h3>
								<p class="muted small">
									{agent.hostname} · {agent.os}/{agent.arch}
									{#if agent.agent_version}· v{agent.agent_version}{/if}
								</p>
							</div>
						</div>
						<span class="badge-line">
							<span class={`badge ${agent.online ? 'badge-online' : 'badge-offline'}`}>
								{agent.online ? 'online' : 'offline'}
							</span>
							{#if agent.transient}
								<span class="badge">transient</span>
							{/if}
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
									{formatBytes(agent.disk_used_bytes)} / {formatBytes(
										agent.disk_total_bytes
									)}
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

					<div class="agent-actions">
						<a class="btn small-btn" href={`/projects/${projectId}/machines/${agent.id}`}>
							Open
						</a>
						{#if canOpenConsole}
							<button
								class="secondary small-btn"
								disabled={!agent.online}
								title={agent.online ? 'Open web terminal' : 'Agent is offline'}
								onclick={() => (terminalAgent = agent)}
							>
								Terminal
							</button>
							<button
								class="secondary small-btn"
								disabled={!agent.online}
								title={agent.online ? 'Open VNC console' : 'Agent is offline'}
								onclick={() => (vncAgent = agent)}
							>
								VNC
							</button>
						{/if}
						{#if canManageAgents}
							<button class="danger small-btn" onclick={() => deleteAgent(agent)}>
								Remove
							</button>
						{/if}
					</div>
				</article>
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
						<span class="muted small">
							Expires {formatRelative(issuedToken.expires_at)}
						</span>
					</div>
					{#if activeInstallTarget && !activeInstallTarget.commands?.system}
						<p class="hint">
							PUBLIC_URL is not configured on the API server, so the command uses the current
							origin and lets the script detect the architecture. Set PUBLIC_URL to your public API
							URL for a ready-to-share command.
						</p>
					{/if}
					{#if installTargets.length > 0}
						<div class="target-picker">
							<span class="target-picker-label">Target machine</span>
							<div class="segmented" role="group" aria-label="Target machine">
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
							</div>
						</div>
						<div class="target-picker">
							<span class="target-picker-label">Run mode</span>
							<div class="segmented" role="group" aria-label="Run mode">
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
							<p class="muted small target-picker-hint">
								{installModes.find((item) => item.value === selectedInstallMode)?.hint}
							</p>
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
							<button type="button" class="secondary small-btn" onclick={() => copyText(uninstallCommand, 'Uninstall command')}>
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

{#if terminalAgent}
	<Terminal
		projectId={projectId}
		agentId={terminalAgent.id}
		agentName={terminalAgent.name}
		onclose={() => (terminalAgent = null)}
	/>
{/if}

{#if vncAgent}
	<Vnc
		projectId={projectId}
		agentId={vncAgent.id}
		agentName={vncAgent.name}
		onclose={() => (vncAgent = null)}
	/>
{/if}
