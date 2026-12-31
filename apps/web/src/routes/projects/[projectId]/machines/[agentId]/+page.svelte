<script lang="ts">
	import { onDestroy } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { Check, Copy, Plus, X } from '@lucide/svelte';
	import Avatar from '#lib/Avatar.svelte';
	import AvatarControls from '#lib/AvatarControls.svelte';
	import MetricChart from '#lib/MetricChart.svelte';
	import Popup from '#lib/Popup.svelte';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import Terminal from '#lib/Terminal.svelte';
	import Vnc from '#lib/Vnc.svelte';
	import {
		api,
		apiBase,
		formatBytes,
		formatDateTime,
		formatDuration,
		formatRelative,
		loadAgents,
		machineHref,
		projectState,
		providerLabel,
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
	const resourceSupportsTerminal = $derived(
		Boolean(
			resource &&
				agent &&
				((agent.provider_kind === 'docker' && resource.kind === 'container') ||
					(agent.provider_kind === 'proxmox' && resource.kind === 'lxc'))
		)
	);
	const resourceSupportsVnc = $derived(
		Boolean(resource && agent && agent.provider_kind === 'proxmox' && resource.kind === 'vm')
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
	let activeResourceAction = $state<'start' | 'stop' | 'restart' | null>(null);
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

	type DockerImage = { id: string; tags: string[]; size_bytes: number };
	let runContainerOpen = $state(false);
	let dockerImages = $state<DockerImage[]>([]);
	let dockerImagesLoading = $state(false);
	let dockerImagesError = $state('');
	let imageQuery = $state('');
	let selectedImageId = $state('');
	let imageRef = $state('');
	let containerName = $state('');
	let createContainerBusy = $state(false);
	let createContainerError = $state('');
	let removeContainerBusy = $state(false);

	const filteredDockerImages = $derived.by(() => {
		const query = imageQuery.trim().toLowerCase();
		if (!query) return dockerImages;
		return dockerImages.filter((image) =>
			[image.id, ...image.tags].some((value) => value.toLowerCase().includes(query))
		);
	});

	function imagePrimaryName(image: DockerImage) {
		return image.tags[0] ?? image.id.slice(0, 19);
	}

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
					value: agent.provider_kind
						? `${providerLabel(agent.provider_kind)}${agent.provider_version ? ` ${agent.provider_version}` : ''}`
						: 'None detected'
				},
				{ label: 'Host', value: agent.name },
				{ label: 'Host ID', value: agent.id },
				{ label: 'Provider resource ID', value: resource.resource_id },
				{ label: 'Machine ID', value: resource.id },
				...(resource.image ? [{ label: 'Image', value: resource.image }] : []),
				...(resource.node ? [{ label: 'Node', value: resource.node }] : []),
				...(resource.vmid != null ? [{ label: 'VMID', value: String(resource.vmid) }] : []),
				{ label: 'CPU', value: currentCpu != null ? `${currentCpu.toFixed(1)}%` : '—' },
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
		if (!projectId || !machineId) return;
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

	async function openRunContainer() {
		if (!agent || agent.provider_kind !== 'docker') return;
		runContainerOpen = true;
		dockerImagesLoading = true;
		dockerImagesError = '';
		dockerImages = [];
		imageQuery = '';
		selectedImageId = '';
		imageRef = '';
		containerName = '';
		createContainerError = '';
		try {
			const res = await api(
				`/api/projects/${projectId}/agents/${agent.id}/docker/images`
			);
			if (!res.ok) {
				dockerImagesError = await responseError(res, 'Could not list Docker images');
				return;
			}
			const payload = (await res.json()) as { images: DockerImage[] };
			dockerImages = payload.images;
		} catch {
			dockerImagesError = 'API unreachable';
		} finally {
			dockerImagesLoading = false;
		}
	}

	function selectDockerImage(image: DockerImage) {
		selectedImageId = image.id;
		imageRef = imagePrimaryName(image);
	}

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
					name: containerName.trim() || null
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
		const childCount = agent.resources?.length ?? 0;
		const childNotice =
			childCount > 0
				? ` Its ${childCount} child machine${childCount === 1 ? '' : 's'} will be stopped first.`
				: '';
		const confirmed = await confirmAction({
			title: action === 'shutdown' ? 'Shutdown machine' : 'Reboot machine',
			message: `Are you sure you want to ${label} "${agent.name}"?${childNotice}`,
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
			const res = await api(`/api/projects/${projectId}/agents/${agent.id}/update`, {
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
			message: `Remove machine "${agent.name}" from mangez?`,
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
			<Avatar name={machineName} url={machineAvatar} size={38} />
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
			{#if agent.update_available && !isResource}
				<span class="badge badge-update">update available</span>
			{/if}
			{#if agent.provider_kind}
				<span class="badge badge-provider">{providerLabel(agent.provider_kind)}</span>
			{/if}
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
				{#if agent.provider_kind === 'docker' && resource.kind === 'container'}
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
		{/if}
	</div>

	<div class="overview-grid" aria-label="Current machine metrics">
		<div class="stat-card">
			<span class="stat-label">CPU</span>
			<strong>{currentCpu != null ? `${currentCpu.toFixed(1)}%` : '—'}</strong>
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
			{#if resource}
				<AvatarControls
					kind="resource"
					ownerId={resource.id}
					name={machineName}
					url={resource.avatar_url}
					onchange={(url) => setResourceAvatar(resource.id, url)}
				/>
			{:else}
				<AvatarControls
					kind="agent"
					ownerId={agent.id}
					name={agent.name}
					url={agent.avatar_url}
					onchange={(url) => setAgentAvatar(agent.id, url)}
				/>
			{/if}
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

	{#if !isResource && agent.provider_kind}
		<div class="card virtualization-card">
			<div class="card-head">
				<div>
					<h3>{providerLabel(agent.provider_kind)}</h3>
					<p class="muted small">Virtualization host detected by the agent</p>
				</div>
				<div class="inline-actions">
					<span class="muted small">
						{#if agent.provider_version}v{agent.provider_version}{/if}
					</span>
					{#if agent.provider_kind === 'docker' && canControl}
						<button
							type="button"
							class="secondary small-btn"
							disabled={!agent.online}
							title={agent.online ? 'Create and start a Docker container' : 'Agent is offline'}
							onclick={openRunContainer}
						>
							<Plus size={13} strokeWidth={2} aria-hidden="true" />
							Run container
						</button>
					{/if}
				</div>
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
			{#if !agent.resources || agent.resources.length === 0}
				<p class="muted small">
					No {resourceHeading.toLowerCase()} reported by the {providerLabel(agent.provider_kind)} host yet.
				</p>
			{/if}
		</div>
	{/if}

	{#if canOpenConsole && (!resource || resourceConsoleSupported)}
		<section class="console-panel" aria-label="Machine console">
			{#if consoleMode === null}
				<div class="console-idle">
					{#if vncAvailable}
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
					{#if terminalAvailable}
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
					{:else}
						<Terminal
							projectId={projectId}
							agentId={agent.id}
							resourceId={resource?.resource_id ?? ''}
						/>
					{/if}
				</div>
			{/if}
		</section>
	{/if}

	{#if !isResource && agent.provider_kind === 'docker' && canControl}
		<Popup
			open={runContainerOpen}
			title="Run container"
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
						placeholder="e.g. nginx:latest"
						bind:value={imageRef}
						oninput={() => (selectedImageId = '')}
					/>
				</label>
				<label>
					Container name (optional)
					<input
						type="text"
						maxlength="100"
						placeholder="e.g. web"
						bind:value={containerName}
					/>
				</label>
				<div class="docker-image-picker">
					<div class="install-head">
						<span class="target-picker-label">Local images</span>
						<input
							class="docker-image-search"
							type="search"
							placeholder="Filter images"
							bind:value={imageQuery}
						/>
					</div>
					{#if dockerImagesLoading}
						<p class="muted small">Loading Docker images…</p>
					{:else if dockerImagesError}
						<p class="error small">{dockerImagesError}</p>
					{:else if filteredDockerImages.length === 0}
						<p class="muted small">
							{dockerImages.length === 0
								? 'No local images. Enter an image reference above and it will be pulled automatically.'
								: 'No images match this filter.'}
						</p>
					{:else}
						<div class="docker-image-list" role="listbox" aria-label="Docker images">
							{#each filteredDockerImages as image (image.id)}
								<button
									type="button"
									role="option"
									aria-selected={selectedImageId === image.id}
									class={`docker-image-option ${selectedImageId === image.id ? 'active' : ''}`}
									onclick={() => selectDockerImage(image)}
								>
									<span class="docker-image-name">
										{image.tags.length > 0 ? image.tags.join(', ') : image.id.slice(0, 19)}
									</span>
									<span class="muted small">
										{formatBytes(image.size_bytes)} · {image.id.slice(0, 19)}
									</span>
								</button>
							{/each}
						</div>
					{/if}
				</div>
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
					{createContainerBusy ? 'Starting…' : 'Run container'}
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
