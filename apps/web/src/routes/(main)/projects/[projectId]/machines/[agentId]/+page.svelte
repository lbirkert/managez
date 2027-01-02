<script lang="ts">
	import { onDestroy } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { Check, Copy, Pencil, Plus, X } from '@lucide/svelte';
	import Avatar from '#lib/Avatar.svelte';
	import MetricChart from '#lib/MetricChart.svelte';
	import Popup from '#lib/Popup.svelte';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import Terminal from '#lib/Terminal.svelte';
	import Vnc from '#lib/Vnc.svelte';
	import {
		agentHasProvider,
		agentProviders,
		api,
		apiBase,
		formatBytes,
		formatDateTime,
		formatDuration,
		formatRelative,
		hasPermission,
		loadAgents,
		machineHref,
		projectState,
		providerLabel,
		resourceProviderKind,
		responseError,
		session,
		setAgentAvatar,
		setResourceAvatar,
		usagePercent,
		type MetricSample
	} from '#lib/state.svelte.js';

	const projectId = $derived(page.params.projectId ?? '');
	const machineId = $derived(page.params.agentId ?? '');
	const project = $derived(
		session.me?.projects.find((item) => item.project_id === projectId) ?? null
	);
	const agents = $derived(
		projectState.loadedProjectId === projectId ? projectState.agents : []
	);
	const hostAgent = $derived(agents.find((item) => item.id === machineId) ?? null);
	const resourceHost = $derived.by(() => {
		for (const item of agents) {
			const found = item.resources?.find((entry) => entry.id === machineId);
			if (found) return { agent: item, resource: found };
		}
		return null;
	});
	const agent = $derived(hostAgent ?? resourceHost?.agent ?? null);
	const resource = $derived(resourceHost?.resource ?? null);
	const isResource = $derived(resource != null);
	const loaded = $derived(projectState.loadedProjectId === projectId);

	const machineName = $derived(resource ? resource.name : agent?.name ?? '');
	const machineAvatar = $derived(resource ? resource.avatar_url : agent?.avatar_url);

	function updateMachineAvatar(url: string) {
		if (resource) setResourceAvatar(resource.id, url);
		else if (agent) setAgentAvatar(agent.id, url);
	}
	const machineOnline = $derived(
		resource ? Boolean(agent?.online) && resource.state === 'running' : Boolean(agent?.online)
	);
	const currentCpu = $derived(resource ? (resource.cpu_percent ?? null) : (agent?.cpu_percent ?? null));
	const currentMemoryUsed = $derived(
		resource ? (resource.memory_used_bytes ?? null) : (agent?.memory_used_bytes ?? null)
	);
	const currentMemoryTotal = $derived(
		resource ? (resource.memory_total_bytes ?? null) : (agent?.memory_total_bytes ?? null)
	);
	const currentDiskUsed = $derived(
		resource ? (resource.disk_used_bytes ?? null) : (agent?.disk_used_bytes ?? null)
	);
	const currentDiskTotal = $derived(
		resource ? (resource.disk_total_bytes ?? null) : (agent?.disk_total_bytes ?? null)
	);
	const currentUptime = $derived(
		resource ? (resource.uptime_seconds ?? null) : (agent?.uptime_seconds ?? null)
	);
	const cpuCores = $derived(agent?.host_info?.cpu_logical_cores ?? null);
	const cpuSummary = $derived.by(() => {
		if (currentCpu == null) return '—';
		if (cpuCores && cpuCores > 0) return `${currentCpu.toFixed(1)}% / ${cpuCores} Cores`;
		return `${currentCpu.toFixed(1)}%`;
	});
	const providers = $derived(agentProviders(agent));
	const hasDockerProvider = $derived(
		agentHasProvider(agent, 'docker') ||
			Boolean(agent?.resources?.some((item) => item.kind === 'container'))
	);
	const hasProxmoxProvider = $derived(agentHasProvider(agent, 'proxmox'));
	const providerSummary = $derived(
		providers.length > 0
			? providers
					.map(
						(provider) =>
							`${providerLabel(provider.provider)}${provider.provider_version ? ` ${provider.provider_version}` : ''}`
					)
					.join(', ')
			: 'None detected'
	);
	const resourceSupportsTerminal = $derived(
		Boolean(
			resource &&
				((resourceProviderKind(resource.kind) === 'docker' && hasDockerProvider && resource.kind === 'container') ||
					(resourceProviderKind(resource.kind) === 'proxmox' && hasProxmoxProvider && resource.kind === 'lxc'))
		)
	);
	const resourceSupportsVnc = $derived(
		Boolean(
			resource &&
				hasProxmoxProvider &&
				(resource.kind === 'vm' || resource.kind === 'lxc')
		)
	);
	const vncAvailable = $derived(!resource || resourceSupportsVnc);
	const terminalAvailable = $derived(!resource || resourceSupportsTerminal);
	const resourceConsoleSupported = $derived(vncAvailable || terminalAvailable);

	type InstallMode = 'system' | 'user' | 'transient' | 'transient-root';
	type InstallTarget = {
		target: string;
		label: string;
		available?: boolean;
		commands?: Partial<Record<InstallMode, string | null>>;
		command?: string | null;
	};
	type MachineInstall = {
		machine_id: string;
		api_key: string | null;
		install_command: string | null;
		install_commands?: InstallTarget[];
	};
	const installModeOptions: { value: InstallMode; label: string; hint: string }[] = [
		{ value: 'system', label: 'System', hint: 'System service (root): systemd/launchd daemon or Windows service.' },
		{ value: 'user', label: 'User', hint: 'User service without root: systemd --user/launchd agent or logon task.' },
		{ value: 'transient', label: 'Transient', hint: 'Test mode: no files or service; removed when stopped.' },
		{ value: 'transient-root', label: 'Transient (root)', hint: 'Test mode as root; enables automatic host setup.' }
	];

	const canReadAgents = $derived(hasPermission(project, 'agents.read'));
	const canReadResources = $derived(hasPermission(project, 'resources.read'));
	const canViewDetails = $derived(hasPermission(project, 'agents.details.read'));
	const canViewMetrics = $derived(hasPermission(project, 'agents.metrics.read'));
	const canViewLogs = $derived(hasPermission(project, 'resources.logs.read'));
	const canReadFiles = $derived(hasPermission(project, 'files.read'));
	const canWriteFiles = $derived(hasPermission(project, 'files.write'));
	const filesEmbedSrc = $derived(
		`/embed/files?${new URLSearchParams({
			projectId,
			agentId: agent?.id ?? '',
			resourceId: resource?.resource_id ?? '',
			canWrite: canWriteFiles ? '1' : '0',
			label: machineName
		}).toString()}`
	);
	const filesAvailable = $derived(
		canReadFiles &&
			(!resource ||
				(resource.kind === 'container' && hasDockerProvider) ||
				(resource.kind === 'lxc' && hasProxmoxProvider))
	);
	const canOpenConsole = $derived(hasPermission(project, 'console.access'));
	const canControl = $derived(hasPermission(project, 'resources.control'));
	const canManageAgents = $derived(hasPermission(project, 'agents.manage'));

	let samples = $state<MetricSample[]>([]);
	let metricsLoading = $state(false);
	let metricsError = $state('');
	let lastMetricsAt = $state('');
	let activeAction = $state<'shutdown' | 'reboot' | null>(null);
	let activeResourceAction = $state<'start' | 'stop' | 'restart' | null>(null);
	let actionMessage = $state('');
	let actionError = $state('');
	let updateBusy = $state(false);
	let removeBusy = $state(false);
	let consoleMode = $state<'vnc' | 'terminal' | 'files' | null>(null);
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
	const detailTabs = [
		{ id: 'info', label: 'Info' },
		{ id: 'network', label: 'Network' },
		{ id: 'storage', label: 'Storage' },
		{ id: 'docker', label: 'Docker' },
		{ id: 'proxmox', label: 'Proxmox' }
	] as const;
	type DetailTab = (typeof detailTabs)[number]['id'];
	let detailTab = $state<DetailTab>('info');
	let installOpen = $state(false);
	let installLoading = $state(false);
	let installError = $state('');
	let installData = $state<MachineInstall | null>(null);
	let selectedInstallTarget = $state('');
	let selectedInstallMode = $state<InstallMode>('system');
	let installCopyStatus = $state('');
	let installCopyTimer: ReturnType<typeof setTimeout> | undefined;
	let keyBusy = $state(false);
	let keyError = $state('');

	type DockerApp = {
		name: string;
		image: string;
		category: string;
		description: string;
	};
	const dockerAppCatalog: DockerApp[] = [
		{ name: 'Nginx', image: 'nginx:latest', category: 'Web', description: 'Web server and reverse proxy' },
		{ name: 'Caddy', image: 'caddy:latest', category: 'Web', description: 'Web server with automatic HTTPS' },
		{ name: 'WordPress', image: 'wordpress:latest', category: 'Web', description: 'Blog and content management' },
		{ name: 'Nextcloud', image: 'nextcloud:latest', category: 'Web', description: 'Self-hosted files and collaboration' },
		{ name: 'Gitea', image: 'gitea/gitea:latest', category: 'Web', description: 'Lightweight Git hosting' },
		{ name: 'PostgreSQL', image: 'postgres:16', category: 'Databases', description: 'Relational database' },
		{ name: 'MySQL', image: 'mysql:8', category: 'Databases', description: 'Relational database' },
		{ name: 'MariaDB', image: 'mariadb:11', category: 'Databases', description: 'MySQL-compatible database' },
		{ name: 'MongoDB', image: 'mongo:7', category: 'Databases', description: 'Document database' },
		{ name: 'Redis', image: 'redis:7', category: 'Databases', description: 'In-memory key-value store' },
		{ name: 'Adminer', image: 'adminer:latest', category: 'Databases', description: 'Database management UI' },
		{ name: 'Grafana', image: 'grafana/grafana:latest', category: 'Monitoring', description: 'Dashboards and observability' },
		{ name: 'Prometheus', image: 'prom/prometheus:latest', category: 'Monitoring', description: 'Metrics collection and alerting' },
		{ name: 'Uptime Kuma', image: 'louislam/uptime-kuma:1', category: 'Monitoring', description: 'Uptime and status monitoring' },
		{ name: 'Jellyfin', image: 'jellyfin/jellyfin:latest', category: 'Media', description: 'Open-source media server' },
		{ name: 'Minecraft Server', image: 'itzg/minecraft-server:latest', category: 'Game servers', description: 'Java Edition game server' },
		{ name: 'Node-RED', image: 'nodered/node-red:latest', category: 'Automation', description: 'Flow-based automation' },
		{ name: 'Home Assistant', image: 'ghcr.io/home-assistant/home-assistant:stable', category: 'Automation', description: 'Smart home automation' },
		{ name: 'code-server', image: 'codercom/code-server:latest', category: 'Development', description: 'VS Code in the browser' },
		{ name: 'Portainer', image: 'portainer/portainer-ce:latest', category: 'Infrastructure', description: 'Docker management UI' },
		{ name: 'Traefik', image: 'traefik:v3', category: 'Infrastructure', description: 'Application proxy and load balancer' }
	];
	let runContainerOpen = $state(false);
	let imageQuery = $state('');
	let selectedAppId = $state('');
	let imageRef = $state('');
	let containerName = $state('');
	let createBinds = $state('');
	let createPorts = $state('');
	let createEnv = $state('');
	let createCommand = $state('');
	let createContainerBusy = $state(false);
	let createContainerError = $state('');
	let removeContainerBusy = $state(false);
	let editContainerOpen = $state(false);
	let editContainerLoading = $state(false);
	let editContainerSaving = $state(false);
	let editContainerError = $state('');
	let editName = $state('');
	let editImage = $state('');
	let editBinds = $state('');
	let editPorts = $state('');
	let editEnv = $state('');
	let editCommand = $state('');
	let containerLogs = $state('');
	let logsLoading = $state(false);
	let logsError = $state('');
	let logsKey = '';

	const filteredDockerApps = $derived.by(() => {
		const query = imageQuery.trim().toLowerCase();
		if (!query) return dockerAppCatalog;
		return dockerAppCatalog.filter((app) =>
			[app.name, app.image, app.category, app.description].some((value) =>
				value.toLowerCase().includes(query)
			)
		);
	});
	const dockerAppGroups = $derived.by(() => {
		const groups: { category: string; apps: DockerApp[] }[] = [];
		for (const app of filteredDockerApps) {
			let group = groups.find((entry) => entry.category === app.category);
			if (!group) {
				group = { category: app.category, apps: [] };
				groups.push(group);
			}
			group.apps.push(app);
		}
		return groups;
	});

	const installTargets = $derived(installData?.install_commands ?? []);
	const activeInstallTarget = $derived(
		installTargets.find((target) => target.target === selectedInstallTarget) ??
			installTargets[0] ??
			null
	);
	const installBase = $derived(
		(apiBase || (typeof window !== 'undefined' ? window.location.origin : '')).replace(/\/$/, '')
	);
	const installCommand = $derived.by(() => {
		if (!installData?.api_key || !activeInstallTarget) return '';
		const fromTarget =
			activeInstallTarget.commands?.[selectedInstallMode] ?? activeInstallTarget.command ?? null;
		if (fromTarget) return fromTarget;
		const base = installBase;
		if (activeInstallTarget.target === 'windows') {
			const quote = (value: string) => `'${value.replace(/'/g, "''")}'`;
			return `powershell -NoProfile -ExecutionPolicy Bypass -Command "& ([scriptblock]::Create((Invoke-RestMethod -UseBasicParsing ${quote(`${base}/api/agent/install.ps1`)}))) -ApiKey ${quote(installData.api_key)} -Mode ${quote(selectedInstallMode)}"`;
		}
		const quote = (value: string) => `'${value.replace(/'/g, "'\\''")}'`;
		const runner =
			selectedInstallMode === 'system' || selectedInstallMode === 'transient-root' ? 'sudo sh' : 'sh';
		return `curl -fsSL ${quote(base)}/api/agent/install.sh | ${runner} -s -- --api-key ${quote(installData.api_key)} --mode ${selectedInstallMode}`;
	});
	const uninstallCommand = $derived.by(() => {
		if (selectedInstallMode === 'transient' || selectedInstallMode === 'transient-root') return '';
		const base = installBase;
		const mode = selectedInstallMode === 'system' ? 'system' : 'user';
		if (activeInstallTarget?.target === 'windows') {
			const quote = (value: string) => `'${value.replace(/'/g, "''")}'`;
			return `powershell -NoProfile -ExecutionPolicy Bypass -Command "& ([scriptblock]::Create((Invoke-RestMethod -UseBasicParsing ${quote(`${base}/api/agent/uninstall.ps1`)}))) -Mode ${quote(mode)}"`;
		}
		const quote = (value: string) => `'${value.replace(/'/g, "'\\''")}'`;
		const runner = mode === 'system' ? 'sudo sh' : 'sh';
		return `curl -fsSL ${quote(base)}/api/agent/uninstall.sh | ${runner} -s -- --mode ${mode}`;
	});

	const cpuSeries = $derived(
		samples.map((sample) => ({
			timestamp: sample.recorded_at,
			value:
				cpuCores && cpuCores > 0 ? sample.cpu_percent / cpuCores : sample.cpu_percent
		}))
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
	const networkDevices = $derived(
		Array.isArray(hostInfo?.network_devices) ? hostInfo.network_devices : []
	);
	const networkServices = $derived.by(() => {
		const hostServices = Array.isArray(hostInfo?.network_services)
			? hostInfo.network_services
			: [];
		const containerServices =
			!isResource && agent
				? (agent.resources ?? [])
						.filter((item) => item.kind === 'container' && item.state === 'running')
						.flatMap((item) =>
							(item.ports ?? []).map((port) => ({
								name: item.name,
								source: 'docker',
								protocol: port.protocol,
								address: port.host_ip || '0.0.0.0',
								port: port.host_port,
								target: `${item.name} → ${port.container_port}/${port.protocol}`
							}))
						)
					: [];
		return [...hostServices, ...containerServices].sort(
			(a, b) =>
				a.port - b.port ||
				a.protocol.localeCompare(b.protocol) ||
				a.address.localeCompare(b.address)
		);
	});
	const resourcePorts = $derived(resource?.ports ?? []);
	const resourceHeading = $derived(
		hasDockerProvider && !hasProxmoxProvider ? 'Containers' : 'Virtual machines & containers'
	);
	const resourceProviderLabel = $derived.by(() => {
		if (!resource) return '';
		const kind = resourceProviderKind(resource.kind);
		if (!kind) return 'Unknown';
		const provider = providers.find((item) => item.provider === kind);
		return `${providerLabel(kind)}${provider?.provider_version ? ` ${provider.provider_version}` : ''}`;
	});
	function providerDetailRows(provider: {
		provider_version?: string | null;
		info?: { label: string; value: string }[];
	}) {
		const rows: { label: string; value: string }[] = [];
		if (provider.provider_version) {
			rows.push({ label: 'Version', value: `v${provider.provider_version}` });
		}
		for (const field of provider.info ?? []) {
			rows.push({ label: field.label, value: field.value });
		}
		return rows;
	}

	const detailLines = $derived.by(() => {
		if (!agent) return [];
		if (resource) {
			const lines: { label: string; value: string }[] = [
				{ label: 'Name', value: resource.name },
				...(resource.reported_name && resource.reported_name !== resource.name
					? [{ label: 'Reported name', value: resource.reported_name }]
					: []),
				{ label: 'Type', value: resource.kind },
				{ label: 'State', value: resource.state },
				...(resource.status ? [{ label: 'Status', value: resource.status }] : []),
				{
					label: 'Virtualization',
					value: resourceProviderLabel
				},
				{ label: 'Host', value: agent.name },
				{ label: 'Host ID', value: agent.id },
				{ label: 'Provider resource ID', value: resource.resource_id },
				{ label: 'Machine ID', value: resource.id },
				...(resource.image ? [{ label: 'Image', value: resource.image }] : []),
				...(resource.node ? [{ label: 'Node', value: resource.node }] : []),
				...(resource.vmid != null ? [{ label: 'VMID', value: String(resource.vmid) }] : []),
				{ label: 'CPU', value: cpuSummary },
				{
					label: 'Memory',
					value:
						currentMemoryUsed != null || currentMemoryTotal != null
							? `${formatBytes(currentMemoryUsed)} / ${formatBytes(currentMemoryTotal)}`
							: '—'
				},
				{
					label: 'Disk',
					value:
						currentDiskUsed != null || currentDiskTotal != null
							? `${formatBytes(currentDiskUsed)} / ${formatBytes(currentDiskTotal)}`
							: '—'
				},
				{ label: 'Uptime', value: formatDuration(currentUptime) },
				{ label: 'Host last seen', value: formatDateTime(agent.last_seen_at) }
			];
			return lines;
		}
		const lines: { label: string; value: string }[] = [
			{ label: 'OS', value: osDisplay },
			...(hostInfo?.kernel_version ? [{ label: 'Kernel', value: hostInfo.kernel_version }] : []),
			...(hostInfo?.machine_model
				? [{ label: 'Machine model', value: hostInfo.machine_model }]
				: []),
			{ label: 'Hostname', value: agent.hostname },
			{ label: 'Platform', value: `${agent.os}/${agent.arch}` },
			{ label: 'Virtualization', value: providerSummary },
			{ label: 'Agent version', value: agent.agent_version ?? 'unknown' },
			{ label: 'Machine ID', value: agent.id },
			{ label: 'Last seen', value: formatDateTime(agent.last_seen_at) },
			{ label: 'Enrolled', value: formatDateTime(agent.created_at) },
			{ label: 'CPU', value: cpuDisplay ?? '—' },
			{ label: 'Memory', value: memoryDisplay ?? '—' },
			{ label: 'RAM type', value: memoryTypeDisplay ?? 'unknown' }
		];
		return lines;
	});
	const storageLines = $derived.by(() => {
		if (isResource) return [];
		return storageDevices.map((device) => {
			const parts: string[] = [];
			if (device.model) parts.push(device.model);
			if (device.kind) parts.push(device.kind);
			if (device.size_bytes != null) parts.push(formatBytes(device.size_bytes));
			if (device.mount_point) parts.push(device.mount_point);
			if (device.file_system) parts.push(device.file_system);
			return { label: device.name, value: parts.join(' · ') || '—' };
		});
	});
	const dockerProvider = $derived(
		providers.find((provider) => provider.provider === 'docker') ?? null
	);
	const proxmoxProvider = $derived(
		providers.find((provider) => provider.provider === 'proxmox') ?? null
	);
	const dockerDetailRows = $derived(dockerProvider ? providerDetailRows(dockerProvider) : []);
	const proxmoxDetailRows = $derived(proxmoxProvider ? providerDetailRows(proxmoxProvider) : []);
	const detailLinesText = $derived.by(() => {
		const lines = [...detailLines, ...storageLines];
		for (const provider of providers) {
			const rows = providerDetailRows(provider);
			if (rows.length === 0) continue;
			lines.push({
				label: providerLabel(provider.provider),
				value: rows
					.map((row) => (row.label === 'Version' ? row.value : `${row.label}: ${row.value}`))
					.join(' · ')
			});
		}
		return lines.map((line) => `${line.label}: ${line.value}`).join('\n');
	});

	$effect(() => {
		const currentName = resource ? resource.name : agent?.name;
		if (!currentName) return;
		if (!renameFocused) {
			if (renameBase !== currentName) {
				renameBase = currentName;
				nameDraft = currentName;
			}
		} else {
			renameBase = currentName;
		}
	});

	$effect(() => {
		const key = `${projectId}/${machineId}`;
		if (!projectId || !machineId || loadedKey === key) return;
		loadedKey = key;
		samples = [];
		metricsError = '';
		actionMessage = '';
		actionError = '';
		renameError = '';
		consoleMode = null;
		detailTab = 'info';
		if (projectState.loadedProjectId !== projectId) {
			void loadAgents(projectId);
		}
		if (metricsTimer) clearInterval(metricsTimer);
		metricsTimer = undefined;
		if (canViewMetrics) {
			void loadMetrics();
			metricsTimer = setInterval(() => {
				if (document.visibilityState === 'visible') void loadMetrics(true);
			}, 10000);
		} else {
			samples = [];
		}
	});

	onDestroy(() => {
		if (metricsTimer) clearInterval(metricsTimer);
		if (renameTimer) clearTimeout(renameTimer);
		if (detailsCopyTimer) clearTimeout(detailsCopyTimer);
		if (installCopyTimer) clearTimeout(installCopyTimer);
	});

	async function openInstall() {
		if (!projectId || !machineId) return;
		installOpen = true;
		installLoading = true;
		installError = '';
		keyError = '';
		installCopyStatus = '';
		try {
			const res = await api(`/api/projects/${projectId}/machines/${machineId}/install`);
			if (!res.ok) {
				installError = await responseError(res, 'Failed to load install instructions');
				return;
			}
			const payload = (await res.json()) as MachineInstall;
			installData = payload;
			selectedInstallTarget = payload.install_commands?.[0]?.target ?? '';
			selectedInstallMode = 'system';
		} catch {
			installError = 'API unreachable';
		} finally {
			installLoading = false;
		}
	}

	async function regenerateMachineKey() {
		if (!projectId || !machineId || keyBusy) return;
		const confirmed = await confirmAction({
			title: 'Regenerate API key',
			message: 'Generate a new API key for this machine? The current API key stops working and the agent must be reinstalled with the new key.',
			confirmLabel: 'Regenerate key',
			danger: true
		});
		if (!confirmed) return;
		keyBusy = true;
		keyError = '';
		try {
			const res = await api(`/api/projects/${projectId}/machines/${machineId}/api-key`, {
				method: 'POST'
			});
			if (!res.ok) {
				keyError = await responseError(res, 'Could not regenerate API key');
				return;
			}
			installData = (await res.json()) as MachineInstall;
			selectedInstallTarget = installData.install_commands?.[0]?.target ?? selectedInstallTarget;
			await loadAgents(projectId, true);
		} catch {
			keyError = 'API unreachable';
		} finally {
			keyBusy = false;
		}
	}

	async function copyInstallText(text: string, label: string) {
		try {
			await navigator.clipboard.writeText(text);
			installCopyStatus = `${label} copied`;
		} catch {
			installCopyStatus = 'Copy failed';
		}
		if (installCopyTimer) clearTimeout(installCopyTimer);
		installCopyTimer = setTimeout(() => (installCopyStatus = ''), 2000);
	}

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
		if (!projectId || !machineId || !canViewMetrics) return;
		if (!silent) metricsLoading = true;
		metricsError = '';
		const requestedKey = `${projectId}/${machineId}`;
		try {
			const res = await api(
				`/api/projects/${projectId}/machines/${machineId}/metrics?minutes=60`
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

	function linesToList(value: string) {
		return value
			.split(/\r?\n/)
			.map((line) => line.trim())
			.filter(Boolean);
	}

	function openRunContainer() {
		if (!agent || !hasDockerProvider) return;
		runContainerOpen = true;
		imageQuery = '';
		selectedAppId = '';
		imageRef = '';
		containerName = '';
		createBinds = '';
		createPorts = '';
		createEnv = '';
		createCommand = '';
		createContainerError = '';
	}

	async function openEditContainer() {
		if (!agent || !resource || !hasDockerProvider || resource.kind !== 'container') return;
		editContainerOpen = true;
		editContainerLoading = true;
		editContainerError = '';
		try {
			const res = await api(
				`/api/projects/${projectId}/agents/${agent.id}/resources/${encodeURIComponent(resource.resource_id)}/config`
			);
			if (!res.ok) {
				editContainerError = await responseError(res, 'Could not load container configuration');
				return;
			}
			const config = (await res.json()) as {
				image?: string;
				name?: string | null;
				binds?: string[];
				ports?: string[];
				env?: string[];
				command?: string[];
			};
			editImage = config.image ?? '';
			editName = config.name ?? '';
			editBinds = (config.binds ?? []).join('\n');
			editPorts = (config.ports ?? []).join('\n');
			editEnv = (config.env ?? []).join('\n');
			editCommand = (config.command ?? []).join(' ');
		} catch {
			editContainerError = 'API unreachable';
		} finally {
			editContainerLoading = false;
		}
	}

	async function saveContainerConfig(event: SubmitEvent) {
		event.preventDefault();
		if (!agent || !resource || editContainerSaving) return;
		const image = editImage.trim();
		if (!image) {
			editContainerError = 'An image is required.';
			return;
		}
		editContainerSaving = true;
		editContainerError = '';
		try {
			const res = await api(
				`/api/projects/${projectId}/agents/${agent.id}/resources/${encodeURIComponent(resource.resource_id)}/config`,
				{
					method: 'PUT',
					body: JSON.stringify({
						image,
						name: editName.trim() || null,
						binds: linesToList(editBinds),
						ports: linesToList(editPorts),
						env: linesToList(editEnv),
						command: editCommand.trim().split(/\s+/).filter(Boolean)
					})
				}
			);
			if (!res.ok) {
				editContainerError = await responseError(res, 'Could not update container');
				return;
			}
			const payload = (await res.json()) as { message?: string; id?: string };
			editContainerOpen = false;
			actionError = '';
			actionMessage = payload.message ?? 'Container updated.';
			await loadAgents(projectId, true);
			if (payload.id && payload.id !== machineId) {
				await goto(machineHref(projectId, payload.id));
			}
		} catch {
			editContainerError = 'API unreachable';
		} finally {
			editContainerSaving = false;
		}
	}

	function selectDockerApp(app: DockerApp) {
		selectedAppId = app.image;
		imageRef = app.image;
	}

	async function loadContainerLogs() {
		if (!canViewLogs) return;
		if (!agent || !resource || !hasDockerProvider || resource.kind !== 'container') return;
		const requestedKey = `${projectId}/${agent.id}/${resource.resource_id}`;
		logsLoading = true;
		logsError = '';
		try {
			const res = await api(
				`/api/projects/${projectId}/agents/${agent.id}/resources/${encodeURIComponent(resource.resource_id)}/logs?tail=200`
			);
			if (requestedKey !== logsKey) return;
			if (!res.ok) {
				logsError = await responseError(res, 'Could not load container logs');
				return;
			}
			const payload = (await res.json()) as { logs?: string };
			if (requestedKey !== logsKey) return;
			containerLogs = payload.logs ?? '';
		} catch {
			if (requestedKey === logsKey) logsError = 'API unreachable';
		} finally {
			if (requestedKey === logsKey) logsLoading = false;
		}
	}

	$effect(() => {
		const key =
			canViewLogs &&
			agent &&
			resource &&
			hasDockerProvider &&
			resource.kind === 'container'
				? `${projectId}/${agent.id}/${resource.resource_id}`
				: '';
		if (!key) {
			logsKey = '';
			containerLogs = '';
			logsError = '';
			return;
		}
		if (logsKey !== key) {
			logsKey = key;
			containerLogs = '';
			logsError = '';
			void loadContainerLogs();
		}
	});

	async function createContainer(event: SubmitEvent) {
		event.preventDefault();
		if (!agent || createContainerBusy) return;
		const image = imageRef.trim();
		if (!image) {
			createContainerError = 'Choose an image or enter an image reference.';
			return;
		}
		createContainerBusy = true;
		createContainerError = '';
		try {
			const res = await api(`/api/projects/${projectId}/agents/${agent.id}/docker/containers`, {
				method: 'POST',
				body: JSON.stringify({
					image,
					name: containerName.trim() || null,
					binds: linesToList(createBinds),
					ports: linesToList(createPorts),
					env: linesToList(createEnv),
					command: createCommand.trim().split(/\s+/).filter(Boolean)
				})
			});
			if (!res.ok) {
				createContainerError = await responseError(res, 'Could not create container');
				return;
			}
			const payload = (await res.json()) as { container_id?: string; message?: string };
			runContainerOpen = false;
			actionError = '';
			actionMessage = payload.message === 'container created' ? 'Container created.' : (payload.message ?? 'Container created.');
			await loadAgents(projectId, true);
			const containerId = payload.container_id;
			if (containerId) {
				const host = projectState.agents.find((item) => item.id === agent.id);
				const created = host?.resources?.find((item) => item.resource_id === containerId);
				if (created) {
					await goto(machineHref(projectId, created.id));
				}
			}
		} catch {
			createContainerError = 'API unreachable';
		} finally {
			createContainerBusy = false;
		}
	}

	async function removeContainer() {
		if (!agent || !resource || !agent.online || removeContainerBusy) return;
		const confirmed = await confirmAction({
			title: 'Remove container',
			message: `Stop and remove container "${resource.name}"? This cannot be undone.`,
			confirmLabel: 'Remove container',
			danger: true
		});
		if (!confirmed) return;
		removeContainerBusy = true;
		actionMessage = '';
		actionError = '';
		try {
			const res = await api(
				`/api/projects/${projectId}/agents/${agent.id}/resources/${encodeURIComponent(resource.resource_id)}`,
				{ method: 'DELETE' }
			);
			if (!res.ok) {
				actionError = await responseError(res, 'Could not remove container');
				return;
			}
			await loadAgents(projectId, true);
			await goto(machineHref(projectId, agent.id));
		} catch {
			actionError = 'API unreachable';
		} finally {
			removeContainerBusy = false;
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
			const res = await api(`/api/projects/${projectId}/agents/${agent.id}/actions`, {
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

	async function runResourceAction(action: 'start' | 'stop' | 'restart') {
		if (!agent || !resource || !agent.online) return;
		activeResourceAction = action;
		actionMessage = '';
		actionError = '';
		try {
			const res = await api(
				`/api/projects/${projectId}/agents/${agent.id}/resources/${encodeURIComponent(resource.resource_id)}/actions`,
				{ method: 'POST', body: JSON.stringify({ action }) }
			);
			if (!res.ok) {
				actionError = await responseError(res, `Could not ${action} machine`);
				return;
			}
			actionMessage = `${action.charAt(0).toUpperCase() + action.slice(1)} requested.`;
			await loadAgents(projectId, true);
		} catch {
			actionError = 'API unreachable';
		} finally {
			activeResourceAction = null;
		}
	}

	async function updateAgent() {
		if (!agent || !agent.online || agent.transient || agent.updating_version) return;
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
			const res = await api(`/api/projects/${projectId}/agents/${agent.id}/update`, {
				method: 'POST'
			});
			if (!res.ok) {
				actionError = await responseError(res, 'Could not update agent');
				return;
			}
			actionMessage =
				'Update started. The machine stays online while the new agent version is prepared.';
			await loadAgents(projectId, true);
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
		if (!agent || !projectId || !machineId || renameBusy || !canManageAgents) return;
		if (renameTimer) {
			clearTimeout(renameTimer);
			renameTimer = undefined;
		}
		const currentName = resource ? resource.name : agent.name;
		const nextName = nameDraft.trim();
		if (nextName === currentName) {
			nameDraft = currentName;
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
			const res = await api(`/api/projects/${projectId}/machines/${machineId}`, {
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
			nameDraft = machineName;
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
			nameDraft = machineName;
			renameError = '';
			if (event.currentTarget instanceof HTMLElement) event.currentTarget.blur();
		}
	}

	async function removeAgent() {
		if (!agent || isResource) return;
		const confirmed = await confirmAction({
			title: 'Remove machine',
			message: `Remove machine "${agent.name}" from managez?`,
			confirmLabel: 'Remove machine',
			danger: true
		});
		if (!confirmed) return;
		removeBusy = true;
		actionError = '';
		try {
			const res = await api(`/api/projects/${projectId}/agents/${agent.id}`, {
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
{:else if !canReadAgents}
	<div class="card empty">
		<h3>Permission required</h3>
		<p class="muted">You need the Read machines permission to view this machine.</p>
		<a class="btn" href="/projects">Back to projects</a>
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
			<Avatar
				name={machineName}
				url={machineAvatar}
				size={26}
				kind={resource ? 'resource' : 'agent'}
				ownerId={resource ? resource.id : agent.id}
				onchange={updateMachineAvatar}
				disabled={!canManageAgents}
			/>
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
						<h2>{machineName}</h2>
					{/if}
				</div>
				{#if renameError}
					<p class="error small">{renameError}</p>
				{/if}
			</div>
			<span class={`badge ${machineOnline ? 'badge-online' : 'badge-offline'}`}>
				{resource ? resource.state : agent.online ? 'online' : 'offline'}
			</span>
			{#if resource}
				<span class="badge">{resource.kind}</span>
			{/if}
			{#if agent.updating_version && !isResource}
				<span class="badge badge-update">updating…</span>
			{:else if agent.update_available && !isResource}
				<span class="badge badge-update">update available</span>
			{/if}
			{#each providers as provider (provider.provider)}
				<span class="badge badge-provider">{providerLabel(provider.provider)}</span>
			{/each}
		</div>
		<div class="machine-header-actions">
			{#if !isResource && canManageAgents}
				<button type="button" class="secondary" onclick={openInstall}>
					Install Agent
				</button>
			{/if}
			<a class="btn secondary small-btn" href={`/projects/${projectId}/machines`}>
				All machines
			</a>
		</div>
	</section>

	{#if actionError}
		<p class="error">{actionError}</p>
	{/if}
	{#if actionMessage}
		<p class="ok">{actionMessage}</p>
	{/if}

	<div class="machine-toolbar">
		{#if isResource && resource}
			{#if canControl}
				<button
					class="secondary"
					disabled={!agent.online || activeResourceAction != null || resource.state === 'running'}
					title={agent.online ? 'Start machine' : 'Host agent is offline'}
					onclick={() => runResourceAction('start')}
				>
					{activeResourceAction === 'start' ? 'Requesting…' : 'Start'}
				</button>
				<button
					class="secondary"
					disabled={!agent.online || activeResourceAction != null || resource.state === 'stopped'}
					title={agent.online ? 'Stop machine' : 'Host agent is offline'}
					onclick={() => runResourceAction('stop')}
				>
					{activeResourceAction === 'stop' ? 'Requesting…' : 'Stop'}
				</button>
				<button
					class="secondary"
					disabled={!agent.online || activeResourceAction != null}
					title={agent.online ? 'Restart machine' : 'Host agent is offline'}
					onclick={() => runResourceAction('restart')}
				>
					{activeResourceAction === 'restart' ? 'Requesting…' : 'Restart'}
				</button>
				{#if hasDockerProvider && resource.kind === 'container'}
					<button
						class="secondary"
						disabled={!agent.online}
						title={agent.online ? 'Edit container configuration' : 'Host agent is offline'}
						onclick={() => void openEditContainer()}
					>
						<Pencil size={13} strokeWidth={2} aria-hidden="true" />
						Edit Container
					</button>
					<button
						class="danger secondary"
						disabled={!agent.online || removeContainerBusy}
						title={agent.online ? 'Stop and remove this container' : 'Host agent is offline'}
						onclick={removeContainer}
					>
						{removeContainerBusy ? 'Removing…' : 'Remove container'}
					</button>
				{/if}
			{/if}
		{:else}
			{#if canControl}
				<button
					type="button"
					class="secondary"
					disabled={!agent.online || !hasDockerProvider}
					title={!agent.online
						? 'Agent is offline'
						: hasDockerProvider
							? 'Create a Docker container'
							: 'Docker is not installed or not detected on this host'}
					onclick={openRunContainer}
				>
					<Plus size={13} strokeWidth={2} aria-hidden="true" />
					Create container
				</button>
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
					disabled={!agent.online ||
						activeAction != null ||
						updateBusy ||
						Boolean(agent.updating_version)}
					title={!agent.online
						? 'Agent is offline'
						: agent.updating_version
							? 'Agent update is already in progress'
							: agent.update_available
								? 'Fetch the server-matching agent version'
								: 'Re-fetch and restart agent'}
					onclick={updateAgent}
				>
					{agent.updating_version
						? 'Updating…'
						: updateBusy
							? 'Requesting…'
							: 'Update agent'}
				</button>
			{/if}
			{#if canManageAgents}
				<button class="danger secondary" disabled={removeBusy} onclick={removeAgent}>
					{removeBusy ? 'Removing…' : 'Remove machine'}
				</button>
			{/if}
		{/if}
	</div>

	{#if canViewMetrics}
		<div class="overview-grid" aria-label="Current machine metrics">
			<div class="stat-card">
				<span class="stat-label">CPU</span>
				<strong>{cpuSummary}</strong>
			</div>
			<div class="stat-card">
				<span class="stat-label">Memory</span>
				<strong>
					{formatBytes(currentMemoryUsed)} / {formatBytes(currentMemoryTotal)}
				</strong>
			</div>
			<div class="stat-card">
				<span class="stat-label">Disk</span>
				<strong>
					{formatBytes(currentDiskUsed)} / {formatBytes(currentDiskTotal)}
				</strong>
			</div>
			<div class="stat-card">
				<span class="stat-label">Uptime</span>
				<strong>{formatDuration(currentUptime)}</strong>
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
				title="Average CPU usage"
				subtitle="Last 60 minutes"
				samples={cpuSeries}
				unit="%"
				max={100}
				tone="cpu"
				detail={cpuCores && cpuCores > 0 ? `${cpuCores} Cores` : ''}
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
	{/if}

	{#if canViewDetails}
		<div class="card machine-info-card">
			<div class="card-head machine-info-head">
				<div class="machine-info-tabs" role="tablist" aria-label="Machine information">
					{#each detailTabs as tab (tab.id)}
						<button
							type="button"
							role="tab"
							id={`machine-info-tab-${tab.id}`}
							aria-selected={detailTab === tab.id}
							aria-controls={`machine-info-panel-${tab.id}`}
							class={`machine-info-tab${detailTab === tab.id ? ' active' : ''}`}
							onclick={() => (detailTab = tab.id)}
						>
							{tab.label}
						</button>
					{/each}
				</div>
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
			<div
				class="machine-info-panel"
				role="tabpanel"
				id={`machine-info-panel-${detailTab}`}
				aria-labelledby={`machine-info-tab-${detailTab}`}
			>
				{#if detailTab === 'info'}
					<dl class="property-list">
						{#each detailLines as line, index (`${line.label}-${index}`)}
							<div class="property-row">
								<dt>{line.label}</dt>
								<dd>{line.value}</dd>
							</div>
						{/each}
					</dl>
				{:else if detailTab === 'network'}
					{#if !isResource}
						<div class="network-section">
							<h4>Devices</h4>
							{#if networkDevices.length > 0}
								<dl class="property-list">
									{#each networkDevices as device (device.name)}
										<div class="property-row">
											<dt>{device.name}</dt>
											<dd>
												{device.addresses.length > 0 ? device.addresses.join(', ') : 'no address'}{#if device.mac_address}
													· {device.mac_address}{/if}{#if device.mtu}
													· MTU {device.mtu}{/if}
											</dd>
										</div>
									{/each}
								</dl>
							{:else}
								<p class="muted small">No network devices.</p>
							{/if}
						</div>
						<div class="network-section">
							<h4>Services</h4>
							{#if networkServices.length > 0}
								<dl class="property-list">
									{#each networkServices as service, index (`${service.name}-${service.protocol}-${service.address}-${service.port}-${index}`)}
										<div class="property-row">
											<dt>
												{service.name}{#if service.source === 'docker'}
													· Docker{/if}
											</dt>
											<dd>
												{service.protocol}://{service.address}:{service.port}{#if service.target}
													→ {service.target}{/if}
											</dd>
										</div>
									{/each}
								</dl>
							{:else}
								<p class="muted small">No listening services.</p>
							{/if}
						</div>
					{:else if resource && resource.kind === 'container'}
						{#if resourcePorts.length > 0}
							<dl class="property-list">
								{#each resourcePorts as port, index (`${port.host_port}-${port.container_port}-${port.protocol}-${index}`)}
									<div class="property-row">
										<dt>{port.host_ip || '0.0.0.0'}:{port.host_port}/{port.protocol}</dt>
										<dd>→ container port {port.container_port}/{port.protocol}</dd>
									</div>
								{/each}
							</dl>
						{:else}
							<p class="muted small">No published ports.</p>
						{/if}
					{:else}
						<p class="muted small">No network information.</p>
					{/if}
				{:else if detailTab === 'storage'}
					{#if storageLines.length > 0}
						<dl class="property-list">
							{#each storageLines as line, index (`${line.label}-${index}`)}
								<div class="property-row">
									<dt>{line.label}</dt>
									<dd>{line.value}</dd>
								</div>
							{/each}
						</dl>
					{:else}
						<p class="muted small">No storage reported.</p>
					{/if}
				{:else if detailTab === 'docker'}
					{#if dockerDetailRows.length > 0}
						<dl class="property-list">
							{#each dockerDetailRows as row, index (`${row.label}-${index}`)}
								<div class="property-row">
									<dt>{row.label}</dt>
									<dd>{row.value}</dd>
								</div>
							{/each}
						</dl>
					{:else}
						<p class="muted small">Docker not detected.</p>
					{/if}
				{:else}
					{#if proxmoxDetailRows.length > 0}
						<dl class="property-list">
							{#each proxmoxDetailRows as row, index (`${row.label}-${index}`)}
								<div class="property-row">
									<dt>{row.label}</dt>
									<dd>{row.value}</dd>
								</div>
							{/each}
						</dl>
					{:else}
						<p class="muted small">Proxmox not detected.</p>
					{/if}
				{/if}
			</div>
		</div>
	{/if}

	{#if canViewLogs && isResource && resource && hasDockerProvider && resource.kind === 'container'}
		<div class="card container-logs-card">
			<div class="card-head">
				<h3>Container logs</h3>
				<button
					type="button"
					class="secondary small-btn"
					disabled={logsLoading}
					onclick={() => loadContainerLogs()}
				>
					{logsLoading ? 'Refreshing…' : 'Refresh'}
				</button>
			</div>
			{#if logsError}
				<p class="error small">{logsError}</p>
			{:else if logsLoading && !containerLogs}
				<p class="muted small">Loading container logs…</p>
			{:else if !containerLogs}
				<p class="muted small">No log output.</p>
			{:else}
				<pre class="container-logs">{containerLogs}</pre>
			{/if}
		</div>
	{/if}

	{#if (canOpenConsole && (!resource || resourceConsoleSupported)) || filesAvailable}
		<section class="console-panel" aria-label="Machine console">
			{#if consoleMode === null}
				<div class="console-idle">
					{#if canOpenConsole && vncAvailable}
						<button
							type="button"
							class="console-launch"
							disabled={!machineOnline}
							title={machineOnline ? 'Open VNC console' : 'Machine is offline'}
							onclick={() => (consoleMode = 'vnc')}
						>
							VNC
						</button>
					{/if}
					{#if canOpenConsole && terminalAvailable}
						<button
							type="button"
							class="console-launch"
							disabled={!machineOnline}
							title={machineOnline
								? resource
									? 'Open container console'
									: 'Open web terminal'
								: resource
									? 'Machine is not running'
									: 'Agent is offline'}
							onclick={() => (consoleMode = 'terminal')}
						>
							Console
						</button>
					{/if}
					{#if filesAvailable}
						<button
							type="button"
							class="console-launch"
							disabled={!machineOnline}
							title={machineOnline ? 'Browse and edit files' : 'Machine is offline'}
							onclick={() => (consoleMode = 'files')}
						>
							Files
						</button>
					{/if}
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
						<Vnc
							projectId={projectId}
							agentId={agent.id}
							agentName={agent.name}
							resourceId={resource?.resource_id ?? ''}
						/>
					{:else if consoleMode === 'terminal'}
						<Terminal
							projectId={projectId}
							agentId={agent.id}
							resourceId={resource?.resource_id ?? ''}
						/>
					{:else}
						<iframe
							class="files-embed-frame"
							src={filesEmbedSrc}
							title={`${machineName} files`}
						></iframe>
					{/if}
				</div>
			{/if}
		</section>
	{/if}

	{#if !isResource && hasDockerProvider && canControl}
		<Popup
			open={runContainerOpen}
			title="Create container"
			size="lg"
			onclose={() => {
				if (!createContainerBusy) runContainerOpen = false;
			}}
		>
			<form id="run-container-form" class="popup-form" onsubmit={createContainer}>
				<label>
					Image
					<input
						type="text"
						required
						maxlength="300"
						placeholder="Choose an application below or enter a custom image"
						bind:value={imageRef}
						oninput={() => (selectedAppId = '')}
					/>
				</label>
				<div class="docker-image-picker">
					<div class="install-head">
						<span class="target-picker-label">Application catalog</span>
						<input
							class="docker-image-search"
							type="search"
							placeholder="Search applications"
							bind:value={imageQuery}
						/>
					</div>
					{#if dockerAppGroups.length === 0}
						<p class="muted small">No applications match this search.</p>
					{:else}
						<div class="docker-image-list">
							{#each dockerAppGroups as group (group.category)}
								<div class="docker-app-category">{group.category}</div>
								{#each group.apps as app (app.image)}
									<button
										type="button"
										aria-pressed={selectedAppId === app.image}
										class={`docker-image-option ${selectedAppId === app.image ? 'active' : ''}`}
										onclick={() => selectDockerApp(app)}
									>
										<span class="docker-image-name">{app.name} · {app.image}</span>
										<span class="muted small">{app.description}</span>
									</button>
								{/each}
							{/each}
						</div>
					{/if}
				</div>
				<label>
					Container name (optional)
					<input
						type="text"
						maxlength="100"
						placeholder="e.g. web"
						bind:value={containerName}
					/>
				</label>
				<label>
					Bind mounts (one per line, e.g. /host/path:/container/path)
					<textarea
						rows="2"
						placeholder="/home/user/data:/data"
						bind:value={createBinds}
					></textarea>
				</label>
				<label>
					Ports (one per line, e.g. 8080:80 or 127.0.0.1:8080:80/tcp)
					<textarea
						rows="2"
						placeholder="8080:80"
						bind:value={createPorts}
					></textarea>
				</label>
				<label>
					Environment variables (one KEY=VALUE per line)
					<textarea
						rows="2"
						placeholder="TZ=Europe/Berlin"
						bind:value={createEnv}
					></textarea>
				</label>
				<label>
					Command override (optional)
					<input
						type="text"
						placeholder="e.g. --auth password"
						bind:value={createCommand}
					/>
				</label>
				{#if createContainerError}
					<p class="error small">{createContainerError}</p>
				{/if}
			</form>
			{#snippet footer()}
				<button
					type="button"
					class="secondary"
					disabled={createContainerBusy}
					onclick={() => (runContainerOpen = false)}
				>
					Cancel
				</button>
				<button type="submit" form="run-container-form" disabled={createContainerBusy}>
					{createContainerBusy ? 'Creating…' : 'Create container'}
				</button>
			{/snippet}
		</Popup>
	{/if}

	{#if isResource && hasDockerProvider && resource && resource.kind === 'container' && canControl}
		<Popup
			open={editContainerOpen}
			title="Edit Container"
			size="lg"
			onclose={() => {
				if (!editContainerSaving) editContainerOpen = false;
			}}
		>
			{#if editContainerLoading}
				<p class="muted">Loading container configuration…</p>
			{:else}
				<form id="edit-container-form" class="popup-form" onsubmit={saveContainerConfig}>
					<label>
						Image
						<input type="text" required maxlength="300" bind:value={editImage} />
					</label>
					<label>
						Container name
						<input type="text" maxlength="100" bind:value={editName} />
					</label>
					<label>
						Bind mounts (one per line)
						<textarea rows="2" bind:value={editBinds}></textarea>
					</label>
					<label>
						Ports (one per line)
						<textarea rows="2" bind:value={editPorts}></textarea>
					</label>
					<label>
						Environment variables (one KEY=VALUE per line)
						<textarea rows="2" bind:value={editEnv}></textarea>
					</label>
					<label>
						Command override (optional)
						<input type="text" bind:value={editCommand} />
					</label>
					<p class="muted small">Saving recreates the container with the updated configuration. A running container is restarted with the new configuration.</p>
					{#if editContainerError}
						<p class="error small">{editContainerError}</p>
					{/if}
				</form>
			{/if}
			{#snippet footer()}
				<button
					type="button"
					class="secondary"
					disabled={editContainerSaving}
					onclick={() => (editContainerOpen = false)}
				>
					Cancel
				</button>
				<button
					type="submit"
					form="edit-container-form"
					disabled={editContainerLoading || editContainerSaving}
				>
					{editContainerSaving ? 'Saving…' : 'Save changes'}
				</button>
			{/snippet}
		</Popup>
	{/if}

	{#if !isResource && canManageAgents}
		<Popup open={installOpen} title="Install Agent" size="lg" onclose={() => (installOpen = false)}>
			{#if installLoading}
				<p class="muted">Loading install instructions…</p>
			{:else if installError}
				<p class="error">{installError}</p>
			{:else if installData}
				<div class="install-popup">
					<div class="install-box">
						<div class="install-head">
							<span class="target-picker-label">Machine API key</span>
							<div class="inline-actions">
								{#if installData.api_key}
									<button
										type="button"
										class="secondary small-btn"
										onclick={() => copyInstallText(installData?.api_key ?? '', 'API key')}
									>
										Copy
									</button>
								{/if}
								<button
									type="button"
									class="secondary small-btn"
									disabled={keyBusy}
									onclick={regenerateMachineKey}
								>
									{keyBusy ? 'Regenerating…' : 'Regenerate API key'}
								</button>
							</div>
						</div>
						{#if installData.api_key}
							<pre class="command install-key">{installData.api_key}</pre>
						{:else}
							<p class="muted small">
								No API key is stored for this machine. Regenerate the key to install the agent.
							</p>
						{/if}
						{#if keyError}
							<p class="error small">{keyError}</p>
						{/if}
					</div>

					<div class="install-box">
						<div class="segmented install-options" role="group" aria-label="Install options">
							{#each installTargets as target (target.target)}
								<button
									type="button"
									class={`segment ${activeInstallTarget?.target === target.target ? 'active' : ''}`}
									title={target.label}
									onclick={() => (selectedInstallTarget = target.target)}
								>
									{target.label}
								</button>
							{/each}
							<span class="segment-divider" aria-hidden="true"></span>
							{#each installModeOptions as option (option.value)}
								<button
									type="button"
									class={`segment ${selectedInstallMode === option.value ? 'active' : ''}`}
									title={option.hint}
									onclick={() => (selectedInstallMode = option.value)}
								>
									{option.label}
								</button>
							{/each}
						</div>

						{#if installCommand}
							<div class="install-head">
								<span class="target-picker-label">Install</span>
								<button
									type="button"
									class="secondary small-btn"
									onclick={() => copyInstallText(installCommand, 'Install command')}
								>
									Copy
								</button>
							</div>
							<pre class="command">{installCommand}</pre>
						{:else}
							<p class="muted small">
								Could not build an install command. Configure PUBLIC_URL on the server.
							</p>
						{/if}

						{#if selectedInstallMode === 'transient' || selectedInstallMode === 'transient-root'}
							<p class="muted small">
								Transient agents install no files or service. Stopping the agent removes the
								machine from the dashboard.
							</p>
						{:else}
							<div class="install-head install-uninstall-head">
								<span class="target-picker-label">Uninstall</span>
								<button
									type="button"
									class="secondary small-btn"
									onclick={() => copyInstallText(uninstallCommand, 'Uninstall command')}
								>
									Copy
								</button>
							</div>
							<pre class="command">{uninstallCommand}</pre>
						{/if}

						{#if installCopyStatus}
							<p class="ok small">{installCopyStatus}</p>
						{/if}
					</div>
				</div>
			{/if}
		</Popup>
	{/if}
{/if}
