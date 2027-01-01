import { PUBLIC_API_URL } from '$app/env/public';

export const apiBase = (PUBLIC_API_URL ?? '').replace(/\/$/, '');

export function resolveAssetUrl(url: string | null | undefined) {
	if (!url) return '';
	if (url.startsWith('/api/')) return `${apiBase}${url}`;
	return url;
}

export type ProjectMembership = {
	project_id: string;
	project_name: string;
	project_slug: string;
	icon_url?: string;
	role: string;
	permissions?: string[];
	shared?: boolean;
};

export type ProjectSummary = ProjectMembership & {
	dismissed?: 'once' | 'always' | null;
};

export type PermissionRule = {
	permission: string;
	effect: 'allow' | 'deny';
};

export type PermissionOption = {
	value: string;
	permission: string;
	label: string;
	description: string;
};

export const PERMISSION_OPTIONS: PermissionOption[] = [
	{
		value: 'project_manage',
		permission: 'project.manage',
		label: 'Manage project',
		description: 'Rename, configure and delete the project'
	},
	{
		value: 'members_read',
		permission: 'members.read',
		label: 'Read permissions',
		description: 'View members, invitations and permission rules'
	},
	{
		value: 'members_manage',
		permission: 'members.manage',
		label: 'Manage permissions',
		description: 'Invite, remove and change members and rules'
	},
	{
		value: 'providers_read',
		permission: 'providers.read',
		label: 'Read providers',
		description: 'View provider connections'
	},
	{
		value: 'providers_write',
		permission: 'providers.write',
		label: 'Manage providers',
		description: 'Create, edit and remove provider connections'
	},
	{
		value: 'agents_read',
		permission: 'agents.read',
		label: 'Read machines',
		description: 'View machines and their details'
	},
	{
		value: 'agents_manage',
		permission: 'agents.manage',
		label: 'Manage machines',
		description: 'Install, update, rename and remove machines'
	},
	{
		value: 'agents_details_read',
		permission: 'agents.details.read',
		label: 'View machine details',
		description: 'View host hardware, OS, agent version and provider details'
	},
	{
		value: 'agents_metrics_read',
		permission: 'agents.metrics.read',
		label: 'View machine metrics',
		description: 'View CPU, memory, disk, uptime and metric history'
	},
	{
		value: 'resources_read',
		permission: 'resources.read',
		label: 'Read workloads',
		description: 'View containers, VMs and workload details'
	},
	{
		value: 'resources_logs_read',
		permission: 'resources.logs.read',
		label: 'View container logs',
		description: 'View Docker container log output'
	},
	{
		value: 'resources_control',
		permission: 'resources.control',
		label: 'Control workloads',
		description: 'Start, stop and restart workloads'
	},
	{
		value: 'console_access',
		permission: 'console.access',
		label: 'Console access',
		description: 'Open terminal and VNC consoles'
	},
	{
		value: 'files_read',
		permission: 'files.read',
		label: 'Read files',
		description: 'Browse and view files on hosts and containers'
	},
	{
		value: 'files_write',
		permission: 'files.write',
		label: 'Write files',
		description: 'Create, edit, copy, move and delete files on hosts and containers'
	},
	{
		value: 'audit_read',
		permission: 'audit.read',
		label: 'Read audit log',
		description: 'View project audit events'
	}
];

export function permissionRuleValue(permission: string) {
	return permission.replaceAll('.', '_');
}

export function permissionLabel(permission: string) {
	const value = permissionRuleValue(permission);
	return PERMISSION_OPTIONS.find((item) => item.value === value)?.label ?? permission;
}

export function hasPermission(
	project: Pick<ProjectMembership, 'role' | 'permissions'> | null | undefined,
	permission: string
) {
	if (!project) return false;
	if (project.permissions) return project.permissions.includes(permission);
	if (project.role === 'owner') return true;
	if (project.role === 'admin') return !['project.manage'].includes(permission);
	if (project.role === 'operator') {
		return [
			'members.read',
			'providers.read',
			'agents.read',
			'agents.details.read',
			'agents.metrics.read',
			'resources.read',
			'resources.logs.read',
			'resources.control',
			'console.access',
			'files.read',
			'files.write'
		].includes(permission);
	}
	return [
		'providers.read',
		'agents.read',
		'agents.details.read',
		'agents.metrics.read',
		'resources.read',
		'resources.logs.read',
		'files.read'
	].includes(permission);
}

export type User = {
	id: string;
	email: string;
	display_name: string;
	avatar_url?: string;
	two_factor_enabled?: boolean;
	email_verified?: boolean;
	is_guest?: boolean;
	created_at: string;
};

export type Me = {
	user: User;
	projects: ProjectMembership[];
};

export function machineHref(projectId: string, machineId: string) {
	return `/projects/${projectId}/machines/${encodeURIComponent(machineId)}`;
}

export type VirtualResource = {
	id: string;
	agent_id: string;
	resource_id: string;
	name: string;
	reported_name?: string;
	avatar_url?: string;
	kind: string;
	state: string;
	status?: string | null;
	cpu_percent?: number | null;
	memory_used_bytes?: number | null;
	memory_total_bytes?: number | null;
	disk_used_bytes?: number | null;
	disk_total_bytes?: number | null;
	uptime_seconds?: number | null;
	node?: string | null;
	image?: string | null;
	vmid?: number | null;
	ports?: ResourcePort[] | null;
};

export type ResourcePort = {
	host_ip?: string | null;
	host_port: number;
	container_port: number;
	protocol: string;
};

export type VirtualizationInfoField = {
	label: string;
	value: string;
};

export type VirtualizationProvider = {
	provider: string;
	provider_version?: string | null;
	info?: VirtualizationInfoField[];
};

export type StorageDevice = {
	name: string;
	model?: string | null;
	kind?: string | null;
	size_bytes?: number | null;
	mount_point?: string | null;
	file_system?: string | null;
};

export type NetworkDevice = {
	name: string;
	mac_address?: string | null;
	addresses: string[];
	mtu?: number | null;
};

export type NetworkService = {
	name: string;
	source: string;
	protocol: string;
	address: string;
	port: number;
	target?: string | null;
};

export type HostInfo = {
	os_name?: string | null;
	os_version?: string | null;
	kernel_version?: string | null;
	machine_model?: string | null;
	cpu_model?: string | null;
	cpu_physical_cores?: number | null;
	cpu_logical_cores?: number | null;
	memory_type?: string | null;
	memory_speed_mhz?: number | null;
	memory_total_bytes?: number | null;
	storage_devices?: StorageDevice[];
	network_devices?: NetworkDevice[];
	network_services?: NetworkService[];
};

export type Agent = {
	id: string;
	project_id: string;
	name: string;
	hostname: string;
	os: string;
	arch: string;
	agent_version: string | null;
	updating_version?: string | null;
	status: string;
	online: boolean;
	transient: boolean;
	update_available: boolean;
	avatar_url?: string;
	provider_kind?: string | null;
	provider_version?: string | null;
	provider_info?: VirtualizationInfoField[];
	providers?: VirtualizationProvider[] | null;
	host_info?: HostInfo | null;
	resources?: VirtualResource[];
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

export type MetricSample = {
	recorded_at: string;
	cpu_percent: number;
	memory_used_bytes: number;
	memory_total_bytes: number;
	disk_used_bytes: number;
	disk_total_bytes: number;
};

export const session = $state<{
	me: Me | null;
	loading: boolean;
	error: string;
}>({
	me: null,
	loading: true,
	error: ''
});

export const projectState = $state<{
	agents: Agent[];
	loading: boolean;
	error: string;
	loadedProjectId: string;
}>({
	agents: [],
	loading: false,
	error: '',
	loadedProjectId: ''
});

export async function api(path: string, init: RequestInit = {}) {
	return fetch(`${apiBase}${path}`, {
		credentials: 'include',
		headers: { 'content-type': 'application/json', ...(init.headers ?? {}) },
		...init
	});
}

export async function responseError(res: Response, fallback: string) {
	const payload = await res.json().catch(() => null);
	return payload?.error?.message ?? `${fallback} (${res.status})`;
}

export async function loadMe(silent = false) {
	if (!silent) session.loading = true;
	session.error = '';
	try {
		const res = await fetch(`${apiBase}/api/auth/me`, { credentials: 'include' });
		if (res.ok) {
			session.me = (await res.json()) as Me;
		} else if (res.status === 401) {
			session.me = null;
		} else if (!silent) {
			session.error = `Failed to load session (${res.status})`;
		}
	} catch {
		if (!silent) session.error = 'API unreachable';
	} finally {
		if (!silent) session.loading = false;
	}
}

export function setUserAvatar(avatarUrl: string) {
	if (session.me) session.me.user.avatar_url = avatarUrl;
}

export function setProjectIcon(projectId: string, iconUrl: string) {
	const project = session.me?.projects.find((item) => item.project_id === projectId);
	if (project) project.icon_url = iconUrl;
}

export function setAgentAvatar(agentId: string, avatarUrl: string) {
	const agent = projectState.agents.find((item) => item.id === agentId);
	if (agent) agent.avatar_url = avatarUrl;
}

export function setResourceAvatar(resourceId: string, avatarUrl: string) {
	for (const agent of projectState.agents) {
		const resource = agent.resources?.find((item) => item.id === resourceId);
		if (resource) resource.avatar_url = avatarUrl;
	}
}

export async function logout() {
	try {
		await api('/api/auth/logout', { method: 'POST' });
	} catch {
		// still clear local state
	}
	session.me = null;
	projectState.agents = [];
	projectState.loadedProjectId = '';
	projectState.error = '';
}

let latestAgentsRequest = 0;

export async function loadAgents(projectId: string, silent = false) {
	if (!projectId) return;
	const requestId = ++latestAgentsRequest;
	const project = session.me?.projects.find((item) => item.project_id === projectId);
	if (project && !hasPermission(project, 'agents.read')) {
		projectState.agents = [];
		projectState.loadedProjectId = projectId;
		projectState.loading = false;
		projectState.error = '';
		return;
	}
	if (!silent) {
		projectState.loading = true;
		projectState.error = '';
	}
	try {
		const res = await api(`/api/projects/${projectId}/agents`);
		if (requestId !== latestAgentsRequest) return;
		if (!res.ok) {
			if (!silent) projectState.error = await responseError(res, 'Failed to load machines');
			return;
		}
		const payload = (await res.json()) as { agents: Agent[] };
		if (requestId !== latestAgentsRequest) return;
		projectState.agents = payload.agents;
		projectState.loadedProjectId = projectId;
	} catch {
		if (!silent && requestId === latestAgentsRequest) projectState.error = 'API unreachable';
	} finally {
		if (!silent && requestId === latestAgentsRequest) projectState.loading = false;
	}
}

export async function createProject(name: string): Promise<{ project: { id: string } } | { error: string }> {
	try {
		const res = await api('/api/projects', {
			method: 'POST',
			body: JSON.stringify({ name })
		});
		if (!res.ok) return { error: await responseError(res, 'Could not create project') };
		const payload = (await res.json()) as { project: { id: string } };
		await loadMe(true);
		return payload;
	} catch {
		return { error: 'API unreachable' };
	}
}

export function defaultProjectHref(_me: Me | null) {
	return '/projects';
}

export function projectHref(me: Me | null, projectId: string) {
	const project = me?.projects.find((item) => item.project_id === projectId);
	return project ? `/projects/${project.project_id}/machines` : '/projects';
}

export function roleLabel(role: string) {
	return role.charAt(0).toUpperCase() + role.slice(1);
}

export function providerLabel(kind: string | null | undefined) {
	if (!kind) return '';
	if (kind === 'proxmox' || kind === 'pve') return 'Proxmox VE';
	if (kind === 'docker') return 'Docker';
	return kind.charAt(0).toUpperCase() + kind.slice(1);
}

export function agentProviders(
	agent: Pick<
		Agent,
		'provider_kind' | 'provider_version' | 'provider_info' | 'providers'
	> | null | undefined
): VirtualizationProvider[] {
	if (!agent) return [];
	if (Array.isArray(agent.providers) && agent.providers.length > 0) {
		return agent.providers;
	}
	if (!agent.provider_kind) return [];
	return [
		{
			provider: agent.provider_kind,
			provider_version: agent.provider_version,
			info: Array.isArray(agent.provider_info) ? agent.provider_info : []
		}
	];
}

export function agentHasProvider(
	agent: Pick<
		Agent,
		'provider_kind' | 'provider_version' | 'provider_info' | 'providers'
	> | null | undefined,
	kind: string
) {
	return agentProviders(agent).some((provider) => provider.provider === kind);
}

export function resourceProviderKind(kind: string | null | undefined) {
	if (kind === 'container') return 'docker';
	if (kind === 'lxc' || kind === 'vm') return 'proxmox';
	return null;
}

export function roleAtLeast(role: string | null | undefined, allowed: string[]) {
	return role != null && allowed.includes(role);
}

export function formatBytes(value: number | null | undefined) {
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

export function usagePercent(used: number | null | undefined, total: number | null | undefined) {
	if (used == null || !total) return 0;
	return Math.min(100, Math.max(0, (used / total) * 100));
}

export function formatDuration(seconds: number | null | undefined) {
	if (seconds == null) return '—';
	const days = Math.floor(seconds / 86400);
	const hours = Math.floor((seconds % 86400) / 3600);
	const minutes = Math.floor((seconds % 3600) / 60);
	if (days > 0) return `${days}d ${hours}h`;
	if (hours > 0) return `${hours}h ${minutes}m`;
	return `${minutes}m`;
}

export function formatRelative(iso: string | null | undefined) {
	if (!iso) return 'never';
	const timestamp = new Date(iso).getTime();
	if (Number.isNaN(timestamp)) return 'unknown';
	const seconds = Math.max(0, Math.floor((Date.now() - timestamp) / 1000));
	if (seconds < 60) return `${seconds}s ago`;
	if (seconds < 3600) return `${Math.floor(seconds / 60)}m ago`;
	if (seconds < 86400) return `${Math.floor(seconds / 3600)}h ago`;
	return `${Math.floor(seconds / 86400)}d ago`;
}

export function formatDateTime(iso: string | null | undefined) {
	if (!iso) return '—';
	const date = new Date(iso);
	if (Number.isNaN(date.getTime())) return 'unknown';
	return date.toLocaleString();
}
