<script lang="ts">
	import { onDestroy, onMount, tick } from 'svelte';
	import { PUBLIC_API_URL } from '$app/env/public';
	import Logo from '#lib/Logo.svelte';
	import Terminal from '#lib/Terminal.svelte';
	import Vnc from '#lib/Vnc.svelte';

	type ProjectMembership = {
		project_id: string;
		project_name: string;
		project_slug: string;
		role: string;
	};

	type User = {
		id: string;
		email: string;
		display_name: string;
		avatar_url?: string;
		created_at: string;
	};

	type Me = {
		user: User;
		projects: ProjectMembership[];
	};

	type Agent = {
		id: string;
		project_id: string;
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

	type InstallMode = 'system' | 'user' | 'foreground';

	type InstallTarget = {
		target: string;
		label: string;
		available: boolean;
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

	type Member = {
		user_id: string;
		email: string;
		display_name: string;
		role: string;
		created_at: string;
	};

	type Invitation = {
		id: string;
		email: string;
		role: string;
		expires_at: string;
		created_at: string;
		expired: boolean;
	};

	type IssuedInvite = Invitation & {
		token: string;
		url: string;
	};

	type InvitationPreview = {
		project_id: string;
		project_name: string;
		project_slug: string;
		email: string;
		role: string;
		expires_at: string;
	};

	type SessionInfo = {
		id: string;
		created_at: string;
		last_used_at: string | null;
		expires_at: string;
		ip_address: string | null;
		user_agent: string | null;
		current: boolean;
		expired: boolean;
	};

	type Tab = 'project' | 'machines' | 'members' | 'settings';

	const apiBase = (PUBLIC_API_URL ?? '').replace(/\/$/, '');

	let me = $state<Me | null>(null);
	let loading = $state(true);
	let mode = $state<'login' | 'register'>('login');
	let error = $state('');
	let busy = $state(false);

	let email = $state('');
	let password = $state('');
	let displayName = $state('');
	let projectName = $state('');

	let activeTab = $state<Tab>('machines');
	let selectedProjectId = $state('');
	const selectedProject = $derived(
		me?.projects.find((project) => project.project_id === selectedProjectId) ?? null
	);
	const activeTabLabel = $derived(
		activeTab === 'project'
			? 'Project settings'
			: activeTab === 'machines'
				? 'Machines'
				: activeTab === 'members'
					? 'Members'
					: 'User settings'
	);
	const canManageAgents = $derived(
		selectedProject ? ['owner', 'admin'].includes(selectedProject.role) : false
	);
	const canOpenConsole = $derived(
		selectedProject ? ['owner', 'admin', 'operator'].includes(selectedProject.role) : false
	);
	const canManageMembers = $derived(
		selectedProject ? ['owner', 'admin'].includes(selectedProject.role) : false
	);
	const canManageProject = $derived(selectedProject?.role === 'owner');
	const roleOptions = $derived(
		['owner', 'admin', 'operator', 'viewer'].filter(
			(role) => role !== 'owner' || canManageProject
		)
	);

	// Project switching / creation
	let newProjectOpen = $state(false);
	let newProjectName = $state('');
	let newProjectBusy = $state(false);
	let newProjectError = $state('');
	let projectRename = $state('');
	let projectRenameBusy = $state(false);
	let projectRenameError = $state('');
	let projectRenameSaved = $state('');
	let projectDeleteBusy = $state(false);
	let projectDeleteError = $state('');

	// Invite landing flow (?invite=token)
	let inviteToken = $state<string | null>(null);
	let invitePreview = $state<InvitationPreview | null>(null);
	let inviteLoading = $state(false);
	let landingError = $state('');
	let inviteBusy = $state(false);
	let inviteRegisterName = $state('');
	let inviteRegisterPassword = $state('');

	// Machines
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
	let selectedInstallTarget = $state('');
	let selectedInstallMode = $state<InstallMode>('system');
	let selectedAgentId = $state('');
	let tokenError = $state('');
	let copyStatus = $state('');
	let terminalAgent = $state<Agent | null>(null);
	let vncAgent = $state<Agent | null>(null);
	let avatarFailed = $state(false);

	// Members & invitations
	let members = $state<Member[]>([]);
	let membersLoading = $state(false);
	let membersError = $state('');
	const ownerCount = $derived(members.filter((member) => member.role === 'owner').length);

	let invitations = $state<Invitation[]>([]);
	let invitationsLoading = $state(false);
	let invitationsError = $state('');
	let memberInviteEmail = $state('');
	let memberInviteRole = $state('viewer');
	let memberInviteHours = $state(168);
	let memberInviteBusy = $state(false);
	let memberInviteError = $state('');
	let issuedInvite = $state<IssuedInvite | null>(null);
	let inviteCopyStatus = $state('');

	// Account
	let profileDisplayName = $state('');
	let profileBusy = $state(false);
	let profileError = $state('');
	let profileSaved = $state('');
	let currentPassword = $state('');
	let newPassword = $state('');
	let confirmNewPassword = $state('');
	let passwordBusy = $state(false);
	let passwordError = $state('');
	let passwordSaved = $state('');
	let sessions = $state<SessionInfo[]>([]);
	let sessionsLoading = $state(false);
	let sessionsError = $state('');
	let sessionsMessage = $state('');
	let sessionsBusy = $state(false);

	const installTargets = $derived(issuedToken?.install_commands ?? []);
	const activeInstallTarget = $derived(
		installTargets.find((target) => target.target === selectedInstallTarget) ??
			installTargets.find((target) => target.available) ??
			installTargets[0] ??
			null
	);
	const installCommand = $derived.by(() => {
		if (!issuedToken || !activeInstallTarget) return '';
		const fromTarget =
			activeInstallTarget.commands?.[selectedInstallMode] ?? activeInstallTarget.command ?? null;
		if (fromTarget) return fromTarget;
		const base = (
			apiBase || (typeof window !== 'undefined' ? window.location.origin : '')
		).replace(/\/$/, '');
		const quote = (value: string) => `'${value.replace(/'/g, "'\\''")}'`;
		const runner = selectedInstallMode === 'system' ? 'sudo sh' : 'sh';
		let command = `curl -fsSL ${quote(base)}/api/agent/install.sh | ${runner} -s -- --server ${quote(base)} --token ${quote(issuedToken.token)} --target ${quote(activeInstallTarget.target)} --mode ${selectedInstallMode}`;
		if (issuedToken.name) command += ` --name ${quote(issuedToken.name)}`;
		return command;
	});
	const installModes: { value: InstallMode; label: string; hint: string }[] = [
		{ value: 'system', label: 'System service', hint: 'Requires sudo; installs a systemd/launchd service.' },
		{ value: 'user', label: 'User service', hint: 'No root; installs a user systemd/launchd service.' },
		{ value: 'foreground', label: 'Foreground', hint: 'No root or service; prints the command to run it.' }
	];
	const userInitials = $derived(
		(me?.user.display_name ?? me?.user.email ?? '')
			.split(/\s+/)
			.filter(Boolean)
			.slice(0, 2)
			.map((part) => part[0]?.toUpperCase() ?? '')
			.join('') || '?'
	);

	let refreshTimer: ReturnType<typeof setInterval> | undefined;
	let copyTimer: ReturnType<typeof setTimeout> | undefined;
	let inviteCopyTimer: ReturnType<typeof setTimeout> | undefined;

	async function api(path: string, init: RequestInit = {}) {
		return fetch(`${apiBase}${path}`, {
			credentials: 'include',
			headers: { 'content-type': 'application/json', ...(init.headers ?? {}) },
			...init
		});
	}

	async function responseError(res: Response, fallback: string) {
		const payload = await res.json().catch(() => null);
		return payload?.error?.message ?? `${fallback} (${res.status})`;
	}

	async function loadMe(silent = false) {
		if (!silent) loading = true;
		error = '';
		try {
			const res = await fetch(`${apiBase}/api/auth/me`, { credentials: 'include' });
			if (res.ok) {
				const payload = (await res.json()) as Me;
				me = payload;
				if (!payload.projects.some((project) => project.project_id === selectedProjectId)) {
					selectedProjectId = payload.projects[0]?.project_id ?? '';
				}
			} else if (res.status === 401) {
				me = null;
				selectedProjectId = '';
			} else if (!silent) {
				error = `Failed to load session (${res.status})`;
			}
		} catch {
			if (!silent) error = 'API unreachable';
		} finally {
			if (!silent) loading = false;
		}
	}

	// ---------- Invitation landing ----------

	async function loadInvitation(token: string) {
		inviteLoading = true;
		landingError = '';
		invitePreview = null;
		try {
			const res = await api(`/api/invitations/${encodeURIComponent(token)}`);
			if (!res.ok) {
				landingError = await responseError(res, 'Invitation is invalid or has expired');
				return;
			}
			const payload = (await res.json()) as { invitation: InvitationPreview };
			invitePreview = payload.invitation;
		} catch {
			landingError = 'API unreachable';
		} finally {
			inviteLoading = false;
		}
	}

	function clearInvitation() {
		inviteToken = null;
		invitePreview = null;
		landingError = '';
		inviteRegisterName = '';
		inviteRegisterPassword = '';
		if (typeof window !== 'undefined') {
			const url = new URL(window.location.href);
			url.searchParams.delete('invite');
			window.history.replaceState({}, '', `${url.pathname}${url.search}`);
		}
	}

	async function acceptInvitation() {
		if (!inviteToken) return;
		inviteBusy = true;
		landingError = '';
		try {
			const res = await api(`/api/invitations/${encodeURIComponent(inviteToken)}/accept`, {
				method: 'POST'
			});
			if (!res.ok) {
				landingError = await responseError(res, 'Could not accept invitation');
				return;
			}
			const payload = (await res.json()) as { project: { id: string } };
			selectedProjectId = payload.project.id;
			await loadMe(true);
			activeTab = 'machines';
			clearInvitation();
		} catch {
			landingError = 'API unreachable';
		} finally {
			inviteBusy = false;
		}
	}

	async function registerWithInvitation(event: SubmitEvent) {
		event.preventDefault();
		if (!inviteToken) return;
		landingError = '';
		if (inviteRegisterPassword.length < 12) {
			landingError = 'Password must be at least 12 characters';
			return;
		}
		inviteBusy = true;
		try {
			const res = await api(`/api/invitations/${encodeURIComponent(inviteToken)}/register`, {
				method: 'POST',
				body: JSON.stringify({
					display_name: inviteRegisterName,
					password: inviteRegisterPassword
				})
			});
			if (!res.ok) {
				landingError = await responseError(res, 'Could not create account');
				return;
			}
			const payload = (await res.json()) as { project: { id: string } };
			selectedProjectId = payload.project.id;
			await loadMe(true);
			activeTab = 'machines';
			clearInvitation();
		} catch {
			landingError = 'API unreachable';
		} finally {
			inviteBusy = false;
		}
	}

	// ---------- Auth ----------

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
							project_name: projectName
						};
			const res = await api(path, { method: 'POST', body: JSON.stringify(body) });
			if (!res.ok) {
				error = await responseError(res, 'Request failed');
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
		try {
			await api('/api/auth/logout', { method: 'POST' });
		} catch {
			// still clear local state
		}
		me = null;
		selectedProjectId = '';
		selectedAgentId = '';
		agents = [];
		members = [];
		invitations = [];
		issuedToken = null;
		issuedInvite = null;
		terminalAgent = null;
		vncAgent = null;
		avatarFailed = false;
		activeTab = 'machines';
	}

	// ---------- Projects ----------

	function selectProject(event: Event) {
		selectedProjectId = (event.currentTarget as HTMLSelectElement).value;
		selectedAgentId = '';
		issuedToken = null;
		tokenError = '';
		copyStatus = '';
		issuedInvite = null;
		memberInviteError = '';
		projectRenameError = '';
		projectRenameSaved = '';
		projectDeleteError = '';
	}

	async function createProject(event: SubmitEvent) {
		event.preventDefault();
		newProjectBusy = true;
		newProjectError = '';
		try {
			const res = await api('/api/projects', {
				method: 'POST',
				body: JSON.stringify({ name: newProjectName })
			});
			if (!res.ok) {
				newProjectError = await responseError(res, 'Could not create project');
				return;
			}
			const payload = (await res.json()) as { project: { id: string } };
			newProjectName = '';
			newProjectOpen = false;
			selectedProjectId = payload.project.id;
			await loadMe(true);
		} catch {
			newProjectError = 'API unreachable';
		} finally {
			newProjectBusy = false;
		}
	}

	async function saveProjectName(event: SubmitEvent) {
		event.preventDefault();
		if (!selectedProjectId) return;
		projectRenameBusy = true;
		projectRenameError = '';
		projectRenameSaved = '';
		try {
			const res = await api(`/api/projects/${selectedProjectId}`, {
				method: 'PATCH',
				body: JSON.stringify({ name: projectRename })
			});
			if (!res.ok) {
				projectRenameError = await responseError(res, 'Could not rename project');
				return;
			}
			await loadMe(true);
			projectRenameSaved = 'Project name saved.';
		} catch {
			projectRenameError = 'API unreachable';
		} finally {
			projectRenameBusy = false;
		}
	}

	async function deleteProject() {
		if (!selectedProjectId || !selectedProject) return;
		if (
			!window.confirm(
				`Delete project "${selectedProject.project_name}" and all of its machines and invitations?`
			)
		) {
			return;
		}
		projectDeleteBusy = true;
		projectDeleteError = '';
		try {
			const res = await api(`/api/projects/${selectedProjectId}`, { method: 'DELETE' });
			if (!res.ok && res.status !== 204) {
				projectDeleteError = await responseError(res, 'Could not delete project');
				return;
			}
			selectedProjectId = '';
			await loadMe(true);
			activeTab = 'machines';
		} catch {
			projectDeleteError = 'API unreachable';
		} finally {
			projectDeleteBusy = false;
		}
	}

	// ---------- Machines ----------

	async function loadAgents(projectId = selectedProjectId, silent = false) {
		if (!projectId) return;
		if (!silent) agentsLoading = true;
		agentsError = '';
		try {
			const res = await api(`/api/projects/${projectId}/agents`);
			if (!res.ok) {
				agentsError = await responseError(res, 'Failed to load machines');
				return;
			}
			const payload = (await res.json()) as { agents: Agent[] };
			if (projectId === selectedProjectId) agents = payload.agents;
		} catch {
			agentsError = 'API unreachable';
		} finally {
			if (!silent) agentsLoading = false;
		}
	}

	async function createEnrollmentToken(event: SubmitEvent) {
		event.preventDefault();
		if (!selectedProjectId) return;
		tokenBusy = true;
		tokenError = '';
		copyStatus = '';
		try {
			const res = await api(`/api/projects/${selectedProjectId}/agents/enrollment-tokens`, {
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
			selectedInstallTarget =
				(targets.find((target) => target.available) ?? targets[0])?.target ?? '';
			selectedInstallMode = 'system';
			enrollName = '';
		} catch {
			tokenError = 'API unreachable';
		} finally {
			tokenBusy = false;
		}
	}

	async function focusAgent(agent: Agent) {
		activeTab = 'machines';
		selectedAgentId = agent.id;
		await tick();
		document
			.getElementById(`agent-${agent.id}`)
			?.scrollIntoView({ behavior: 'smooth', block: 'center' });
	}

	async function deleteAgent(agent: Agent) {
		if (!window.confirm(`Remove machine "${agent.name}" from mangez?`)) return;
		agentsError = '';
		try {
			const res = await api(`/api/projects/${selectedProjectId}/agents/${agent.id}`, {
				method: 'DELETE'
			});
			if (!res.ok && res.status !== 204) {
				agentsError = await responseError(res, 'Delete failed');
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

	// ---------- Members & invitations ----------

	async function loadMembers(projectId = selectedProjectId, silent = false) {
		if (!projectId) return;
		if (!silent) membersLoading = true;
		membersError = '';
		try {
			const res = await api(`/api/projects/${projectId}/members`);
			if (!res.ok) {
				membersError = await responseError(res, 'Failed to load members');
				return;
			}
			const payload = (await res.json()) as { members: Member[] };
			if (projectId === selectedProjectId) members = payload.members;
		} catch {
			membersError = 'API unreachable';
		} finally {
			if (!silent) membersLoading = false;
		}
	}

	function canManageRow(member: Member) {
		if (!canManageMembers) return false;
		if (member.role === 'owner' && !canManageProject) return false;
		if (member.role === 'owner' && ownerCount <= 1) return false;
		return true;
	}

	function handleMemberRoleChange(member: Member, event: Event) {
		void updateMemberRole(member, (event.currentTarget as HTMLSelectElement).value);
	}

	async function updateMemberRole(member: Member, role: string) {
		if (!selectedProjectId || role === member.role) return;
		membersError = '';
		try {
			const res = await api(
				`/api/projects/${selectedProjectId}/members/${member.user_id}`,
				{
					method: 'PATCH',
					body: JSON.stringify({ role })
				}
			);
			if (!res.ok) {
				membersError = await responseError(res, 'Could not update member');
				await loadMembers(selectedProjectId, true);
				await loadMe(true);
				return;
			}
			await Promise.all([loadMembers(selectedProjectId, true), loadMe(true)]);
		} catch {
			membersError = 'API unreachable';
		}
	}

	async function removeMember(member: Member) {
		if (!selectedProjectId) return;
		if (!window.confirm(`Remove ${member.display_name} (${member.email}) from this project?`)) {
			return;
		}
		membersError = '';
		try {
			const res = await api(
				`/api/projects/${selectedProjectId}/members/${member.user_id}`,
				{ method: 'DELETE' }
			);
			if (!res.ok && res.status !== 204) {
				membersError = await responseError(res, 'Could not remove member');
				return;
			}
			await Promise.all([loadMembers(selectedProjectId, true), loadMe(true)]);
		} catch {
			membersError = 'API unreachable';
		}
	}

	async function loadInvitations(projectId = selectedProjectId, silent = false) {
		if (!projectId) return;
		if (!silent) invitationsLoading = true;
		invitationsError = '';
		try {
			const res = await api(`/api/projects/${projectId}/invitations`);
			if (!res.ok) {
				invitationsError = await responseError(res, 'Failed to load invitations');
				return;
			}
			const payload = (await res.json()) as { invitations: Invitation[] };
			if (projectId === selectedProjectId) invitations = payload.invitations;
		} catch {
			invitationsError = 'API unreachable';
		} finally {
			if (!silent) invitationsLoading = false;
		}
	}

	async function createInvitation(event: SubmitEvent) {
		event.preventDefault();
		if (!selectedProjectId) return;
		memberInviteBusy = true;
		memberInviteError = '';
		inviteCopyStatus = '';
		try {
			const res = await api(`/api/projects/${selectedProjectId}/invitations`, {
				method: 'POST',
				body: JSON.stringify({
					email: memberInviteEmail.trim(),
					role: memberInviteRole,
					expires_in_hours: memberInviteHours
				})
			});
			if (!res.ok) {
				memberInviteError = await responseError(res, 'Could not create invitation');
				return;
			}
			const payload = (await res.json()) as { invitation: Invitation; token: string };
			const url = `${window.location.origin}/?invite=${encodeURIComponent(payload.token)}`;
			issuedInvite = { ...payload.invitation, token: payload.token, url };
			memberInviteEmail = '';
			await loadInvitations(selectedProjectId, true);
		} catch {
			memberInviteError = 'API unreachable';
		} finally {
			memberInviteBusy = false;
		}
	}

	async function revokeInvitation(invitation: Invitation) {
		if (!selectedProjectId) return;
		if (!window.confirm(`Revoke invitation for ${invitation.email}?`)) return;
		invitationsError = '';
		try {
			const res = await api(
				`/api/projects/${selectedProjectId}/invitations/${invitation.id}`,
				{ method: 'DELETE' }
			);
			if (!res.ok && res.status !== 204) {
				invitationsError = await responseError(res, 'Could not revoke invitation');
				return;
			}
			if (issuedInvite?.id === invitation.id) issuedInvite = null;
			await loadInvitations(selectedProjectId, true);
		} catch {
			invitationsError = 'API unreachable';
		}
	}

	async function copyInviteLink() {
		if (!issuedInvite) return;
		try {
			await navigator.clipboard.writeText(issuedInvite.url);
			inviteCopyStatus = 'Copied';
		} catch {
			inviteCopyStatus = 'Copy failed';
		}
		if (inviteCopyTimer) clearTimeout(inviteCopyTimer);
		inviteCopyTimer = setTimeout(() => (inviteCopyStatus = ''), 2000);
	}

	// ---------- Account ----------

	async function saveProfile(event: SubmitEvent) {
		event.preventDefault();
		profileBusy = true;
		profileError = '';
		profileSaved = '';
		try {
			const res = await api('/api/auth/me', {
				method: 'PATCH',
				body: JSON.stringify({ display_name: profileDisplayName })
			});
			if (!res.ok) {
				profileError = await responseError(res, 'Could not save profile');
				return;
			}
			await loadMe(true);
			profileSaved = 'Profile saved.';
		} catch {
			profileError = 'API unreachable';
		} finally {
			profileBusy = false;
		}
	}

	async function changePassword(event: SubmitEvent) {
		event.preventDefault();
		passwordError = '';
		passwordSaved = '';
		if (newPassword.length < 12) {
			passwordError = 'New password must be at least 12 characters';
			return;
		}
		if (newPassword !== confirmNewPassword) {
			passwordError = 'New password and confirmation do not match';
			return;
		}
		passwordBusy = true;
		try {
			const res = await api('/api/auth/password', {
				method: 'POST',
				body: JSON.stringify({
					current_password: currentPassword || null,
					new_password: newPassword
				})
			});
			if (!res.ok) {
				passwordError = await responseError(res, 'Could not change password');
				return;
			}
			currentPassword = '';
			newPassword = '';
			confirmNewPassword = '';
			passwordSaved = 'Password updated. Your other sessions were signed out.';
			await loadSessions();
		} catch {
			passwordError = 'API unreachable';
		} finally {
			passwordBusy = false;
		}
	}

	async function loadSessions(silent = false) {
		if (!silent) sessionsLoading = true;
		sessionsError = '';
		try {
			const res = await api('/api/auth/sessions');
			if (!res.ok) {
				sessionsError = await responseError(res, 'Failed to load sessions');
				return;
			}
			const payload = (await res.json()) as { sessions: SessionInfo[] };
			sessions = payload.sessions;
		} catch {
			sessionsError = 'API unreachable';
		} finally {
			if (!silent) sessionsLoading = false;
		}
	}

	async function revokeSession(session: SessionInfo) {
		sessionsError = '';
		sessionsMessage = '';
		try {
			const res = await api(`/api/auth/sessions/${session.id}`, { method: 'DELETE' });
			if (!res.ok) {
				sessionsError = await responseError(res, 'Could not revoke session');
				return;
			}
			if (session.current) {
				await loadMe(true);
			} else {
				await loadSessions(true);
			}
		} catch {
			sessionsError = 'API unreachable';
		}
	}

	async function revokeOtherSessions() {
		sessionsBusy = true;
		sessionsError = '';
		sessionsMessage = '';
		try {
			const res = await api('/api/auth/sessions/revoke-others', { method: 'POST' });
			if (!res.ok) {
				sessionsError = await responseError(res, 'Could not revoke sessions');
				return;
			}
			const payload = (await res.json()) as { revoked: number };
			sessionsMessage = `Signed out ${payload.revoked} other session${payload.revoked === 1 ? '' : 's'}.`;
			await loadSessions(true);
		} catch {
			sessionsError = 'API unreachable';
		} finally {
			sessionsBusy = false;
		}
	}

	// ---------- Formatting ----------

	function roleLabel(role: string) {
		return role.charAt(0).toUpperCase() + role.slice(1);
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

	function formatDateTime(iso: string | null | undefined) {
		if (!iso) return '—';
		const date = new Date(iso);
		if (Number.isNaN(date.getTime())) return 'unknown';
		return date.toLocaleString();
	}

	$effect(() => {
		const projectId = selectedProjectId;
		if (!me || !projectId) {
			agents = [];
			return;
		}
		void loadAgents(projectId);
	});

	$effect(() => {
		const projectId = selectedProjectId;
		if (!me || !projectId) {
			members = [];
			invitations = [];
			return;
		}
		if (activeTab !== 'members') return;
		void loadMembers(projectId);
		void loadInvitations(projectId);
	});

	$effect(() => {
		if (me && activeTab === 'settings') {
			void loadSessions();
		}
	});

	$effect(() => {
		projectRename = selectedProject?.project_name ?? '';
	});

	$effect(() => {
		profileDisplayName = me?.user.display_name ?? '';
	});

	onMount(() => {
		if (typeof window !== 'undefined') {
			const token = new URLSearchParams(window.location.search).get('invite');
			if (token) {
				inviteToken = token;
				void loadInvitation(token);
			}
		}
		void loadMe();
		refreshTimer = setInterval(() => {
			if (
				me &&
				selectedProjectId &&
				activeTab === 'machines' &&
				document.visibilityState === 'visible'
			) {
				void loadAgents(selectedProjectId, true);
			}
		}, 5000);
	});

	onDestroy(() => {
		if (refreshTimer) clearInterval(refreshTimer);
		if (copyTimer) clearTimeout(copyTimer);
		if (inviteCopyTimer) clearTimeout(inviteCopyTimer);
	});
</script>

<div class="app-shell">

	{#if inviteToken}
		<div class="card invite-card">
			{#if inviteLoading}
				<p class="muted">Loading invitation…</p>
			{:else if !invitePreview}
				<h2>Invitation unavailable</h2>
				<p class="error">{landingError || 'Invitation is invalid or has expired.'}</p>
				<button class="secondary" onclick={clearInvitation}>Dismiss</button>
			{:else}
				<h2>You're invited to {invitePreview.project_name}</h2>
				<p class="muted">
					Join as <strong>{roleLabel(invitePreview.role)}</strong>. This invitation was sent to
					<strong>{invitePreview.email}</strong> and expires {formatDateTime(invitePreview.expires_at)}.
				</p>

				{#if me}
					{#if me.user.email.toLowerCase() === invitePreview.email.toLowerCase()}
						<p class="small">Signed in as {me.user.email}.</p>
						{#if landingError}
							<p class="error">{landingError}</p>
						{/if}
						<div class="inline-actions">
							<button onclick={acceptInvitation} disabled={inviteBusy}>
								{inviteBusy ? 'Joining…' : 'Accept invitation'}
							</button>
							<button class="secondary" onclick={clearInvitation}>Not now</button>
						</div>
					{:else}
						<p class="hint">
							This invitation is for {invitePreview.email}, but you are signed in as {me.user.email}.
						</p>
						<div class="inline-actions">
							<button class="secondary" onclick={logout}>Sign out to accept</button>
							<button class="secondary" onclick={clearInvitation}>Dismiss</button>
						</div>
					{/if}
				{:else}
					<form class="invite-register-form" onsubmit={registerWithInvitation}>
						<label>
							Display name
							<input type="text" required bind:value={inviteRegisterName} autocomplete="name" />
						</label>
						<label>
							Password
							<input
								type="password"
								required
								minlength="12"
								bind:value={inviteRegisterPassword}
								autocomplete="new-password"
							/>
						</label>
						{#if landingError}
							<p class="error">{landingError}</p>
						{/if}
						<div>
							<button type="submit" disabled={inviteBusy}>
								{inviteBusy ? 'Joining…' : 'Create account & join'}
							</button>
						</div>
					</form>
					<p class="muted small">
						Already have an account? Sign in below, then accept the invitation.
					</p>
				{/if}
			{/if}
		</div>
	{/if}

	{#if loading}
		<div class="loading-state"><p class="muted">Loading…</p></div>
	{:else if me}
		<div class="app-body">
			<aside class="sidebar" aria-label="Project navigation">
				<div class="sidebar-brand">
					<Logo size={28} />
					<h1>mangez</h1>
				</div>
				<div class="sidebar-panel">
					<span class="sidebar-heading">Project</span>
					{#if me.projects.length > 0}
						<select value={selectedProjectId} onchange={selectProject} aria-label="Select project">
							{#each me.projects as project (project.project_id)}
								<option value={project.project_id}>
									{project.project_name} ({project.role})
								</option>
							{/each}
						</select>
						<div class="sidebar-project-meta">
							{#if selectedProject}
								<span class="badge">{roleLabel(selectedProject.role)}</span>
							{/if}
							<button
								class="secondary small-btn"
								onclick={() => {
									newProjectOpen = !newProjectOpen;
									newProjectError = '';
								}}
							>
								{newProjectOpen ? 'Cancel' : 'New project'}
							</button>
						</div>
					{:else}
						<p class="muted small">No projects yet.</p>
						<button
							class="small-btn"
							onclick={() => {
								newProjectOpen = true;
								newProjectError = '';
							}}
						>
							Create project
						</button>
					{/if}

					{#if newProjectOpen}
						<form class="sidebar-project-form" onsubmit={createProject}>
							<label>
								Project name
								<input
									type="text"
									required
									maxlength="100"
									placeholder="e.g. Production"
									bind:value={newProjectName}
								/>
							</label>
							{#if newProjectError}
								<p class="error">{newProjectError}</p>
							{/if}
							<div class="inline-actions">
								<button type="submit" disabled={newProjectBusy}>
									{newProjectBusy ? 'Creating…' : 'Create'}
								</button>
								<button
									type="button"
									class="secondary"
									onclick={() => {
										newProjectOpen = false;
										newProjectError = '';
									}}
								>
									Cancel
								</button>
							</div>
						</form>
					{/if}
				</div>

				<nav class="sidebar-nav" aria-label="Sections">
					<span class="sidebar-heading">Workspace</span>
					<button
						class={activeTab === 'project' ? 'sidebar-item active' : 'sidebar-item'}
						onclick={() => (activeTab = 'project')}
					>
						<svg class="nav-icon" viewBox="0 0 16 16" fill="none" aria-hidden="true">
							<circle cx="8" cy="8" r="2.25" stroke="currentColor" stroke-width="1.2" />
							<path d="M8 1.75v2M8 12.25v2M1.75 8h2M12.25 8h2M3.6 3.6l1.4 1.4M11 11l1.4 1.4M12.4 3.6 11 5M5 11l-1.4 1.4" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" />
						</svg>
						<span>Project settings</span>
					</button>
					<button
						class={activeTab === 'machines' ? 'sidebar-item active' : 'sidebar-item'}
						onclick={() => (activeTab = 'machines')}
					>
						<svg class="nav-icon" viewBox="0 0 16 16" fill="none" aria-hidden="true">
							<rect x="2" y="2.5" width="12" height="4.5" rx="1" stroke="currentColor" stroke-width="1.2" />
							<rect x="2" y="9" width="12" height="4.5" rx="1" stroke="currentColor" stroke-width="1.2" />
							<circle cx="4.5" cy="4.75" r="0.8" fill="currentColor" />
							<circle cx="4.5" cy="11.25" r="0.8" fill="currentColor" />
						</svg>
						<span>Machines</span>
						<span class="nav-count">{agents.length}</span>
					</button>
					<button
						class={activeTab === 'members' ? 'sidebar-item active' : 'sidebar-item'}
						onclick={() => (activeTab = 'members')}
					>
						<svg class="nav-icon" viewBox="0 0 16 16" fill="none" aria-hidden="true">
							<circle cx="6" cy="5" r="2.25" stroke="currentColor" stroke-width="1.2" />
							<path d="M2 13c0-2 1.8-3.5 4-3.5s4 1.5 4 3.5" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" />
							<path d="M11 3.4a2.1 2.1 0 0 1 0 4.1M11.5 9.8c1.5.2 2.5 1.4 2.5 3.2" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" />
						</svg>
						<span>Members</span>
					</button>
				</nav>

				<div class="sidebar-machines" aria-label="Project machines">
					<span class="sidebar-heading">Project machines</span>
					{#if agents.length === 0}
						<p class="sidebar-empty muted small">
							{agentsLoading ? 'Loading…' : 'No machines yet.'}
						</p>
					{:else}
						<div class="sidebar-machine-list">
							{#each agents as agent (agent.id)}
								<button
									type="button"
									class={`sidebar-machine${selectedAgentId === agent.id && activeTab === 'machines' ? ' active' : ''}`}
									title={`${agent.name} · ${agent.online ? 'online' : 'offline'}`}
									onclick={() => focusAgent(agent)}
								>
									<span class={agent.online ? 'status-dot active' : 'status-dot'}></span>
									<span class="sidebar-machine-name">{agent.name}</span>
									{#if agent.online && agent.cpu_percent != null}
										<span class="sidebar-machine-meta">
											{Math.round(agent.cpu_percent)}%
										</span>
									{/if}
								</button>
							{/each}
						</div>
					{/if}
				</div>

				<div class="sidebar-footer">
					<div class="sidebar-status">
						<span class={onlineAgents.length > 0 ? 'status-dot active' : 'status-dot'}></span>
						<span>{onlineAgents.length} of {agents.length} machines online</span>
					</div>
					<div class="sidebar-account-row">
						<button
							type="button"
							class={`sidebar-account${activeTab === 'settings' ? ' active' : ''}`}
							onclick={() => (activeTab = 'settings')}
							title="Open user settings"
						>
							<span class="avatar-frame">
								{#if me.user.avatar_url && !avatarFailed}
									<img
										src={me.user.avatar_url}
										alt=""
										loading="lazy"
										referrerpolicy="no-referrer"
										onerror={() => (avatarFailed = true)}
									/>
								{:else}
									<span>{userInitials}</span>
								{/if}
							</span>
							<span class="sidebar-account-text">
								<span class="sidebar-user">{me.user.display_name}</span>
								<span class="sidebar-email">{me.user.email}</span>
							</span>
						</button>
						<button
							type="button"
							class="secondary small-btn sidebar-signout"
							onclick={logout}
						>
							Sign out
						</button>
					</div>
				</div>
			</aside>

			<main class="content">
				<div class="content-breadcrumb">
					<span>Projects</span>
					<span aria-hidden="true">/</span>
					<span>{selectedProject?.project_name ?? 'No project'}</span>
					<span aria-hidden="true">/</span>
					<span class="current">{activeTabLabel}</span>
				</div>

		{#if activeTab === 'project'}
			{#if !selectedProject}
				<div class="card empty">
					<h3>Create a project first</h3>
					<p class="muted">Projects group machines and team members.</p>
					<button onclick={() => (newProjectOpen = true)}>Create project</button>
				</div>
			{:else}
				<section class="section-head">
					<div>
						<h2>Project settings</h2>
						<p class="muted">Manage {selectedProject.project_name} and its access.</p>
					</div>
				</section>

				<div class="card">
					<h3>Details</h3>
					<div class="meta-grid">
						<div>
							<span class="meta-label">Project ID</span>
							<code>{selectedProject.project_id}</code>
						</div>
						<div>
							<span class="meta-label">Slug</span>
							<code>{selectedProject.project_slug}</code>
						</div>
						<div>
							<span class="meta-label">Your role</span>
							<span class="badge">{roleLabel(selectedProject.role)}</span>
						</div>
					</div>
				</div>

				{#if canManageProject}
					<div class="card">
						<h3>General</h3>
						<form class="project-settings-form" onsubmit={saveProjectName}>
							<label>
								Project name
								<input type="text" required maxlength="100" bind:value={projectRename} />
							</label>
							{#if projectRenameError}
								<p class="error">{projectRenameError}</p>
							{/if}
							{#if projectRenameSaved}
								<p class="ok">{projectRenameSaved}</p>
							{/if}
							<div class="inline-actions">
								<button type="submit" disabled={projectRenameBusy}>
									{projectRenameBusy ? 'Saving…' : 'Save name'}
								</button>
							</div>
						</form>
						<div class="danger-zone">
							<p class="muted small">
								Deleting the project also removes its machines, invitations, and audit history.
							</p>
							{#if projectDeleteError}
								<p class="error">{projectDeleteError}</p>
							{/if}
							<button class="danger" onclick={deleteProject} disabled={projectDeleteBusy}>
								{projectDeleteBusy ? 'Deleting…' : 'Delete project'}
							</button>
						</div>
					</div>
				{:else}
					<p class="hint">Only project owners can rename or delete this project.</p>
				{/if}
			{/if}
		{:else if activeTab === 'machines'}
			{#if !selectedProject}
				<div class="card empty">
					<h3>Create a project first</h3>
					<p class="muted">Projects group machines and team members.</p>
					<button onclick={() => (newProjectOpen = true)}>Create project</button>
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
						onclick={() => loadAgents(selectedProjectId)}
						disabled={agentsLoading}
					>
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
							<article
								id={`agent-${agent.id}`}
								class={`agent-card${agent.online ? '' : ' offline'}${selectedAgentId === agent.id ? ' selected' : ''}`}
							>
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
												{agent.cpu_percent != null
													? `${agent.cpu_percent.toFixed(1)}%`
													: '—'}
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
									<span class="muted small">
										Expires {formatRelative(issuedToken.expires_at)}
									</span>
								</div>
								{#if installTargets.length > 0 && installTargets.every((target) => !target.commands && !target.command)}
									<p class="hint">
										PUBLIC_URL is not configured on the API server, so the command is using the
										current origin. Set PUBLIC_URL to your public API URL for a ready-to-share
										command.
									</p>
								{/if}
								{#if installTargets.length > 0}
									<div class="target-picker">
										<span class="target-picker-label">Target machine</span>
										<div class="segmented" role="group" aria-label="Target machine">
											{#each installTargets as target (target.target)}
												<button
													type="button"
													class={`segment${selectedInstallTarget === target.target ? ' active' : ''}${target.available ? '' : ' unavailable'}`}
													aria-pressed={selectedInstallTarget === target.target}
													title={target.available
														? `Install on ${target.label}`
														: `No ${target.target} agent binary is staged on the server yet`}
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
									{#if activeInstallTarget && !activeInstallTarget.available}
										<p class="hint">
											No <code>{activeInstallTarget.target}</code> agent binary is staged on the server
											yet. Build or copy it to
											<code>agent-bin/mangez-agent-{activeInstallTarget.target}</code>.
										</p>
									{/if}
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
		{:else if activeTab === 'members'}
			{#if !selectedProject}
				<div class="card empty">
					<h3>Create a project first</h3>
					<p class="muted">Projects group machines and team members.</p>
					<button onclick={() => (newProjectOpen = true)}>Create project</button>
				</div>
			{:else}
				<section class="section-head">
					<div>
						<h2>Members</h2>
						<p class="muted">
							People with access to {selectedProject.project_name}.
						</p>
					</div>
				</section>

				{#if membersError}
					<p class="error">{membersError}</p>
				{/if}

				<div class="card">
					<h3>Team</h3>
					{#if membersLoading && members.length === 0}
						<p class="muted">Loading…</p>
					{:else if members.length === 0}
						<p class="muted small">No members found.</p>
					{:else}
						<div class="list">
							{#each members as member (member.user_id)}
								<div class="list-row">
									<div class="member-main">
										<strong>{member.display_name}</strong>
										<span class="muted small">{member.email}</span>
									</div>
									<div class="member-actions">
										{#if canManageRow(member)}
											<select
												value={member.role}
												aria-label={`Role for ${member.email}`}
												onchange={(event) => handleMemberRoleChange(member, event)}
											>
												{#each roleOptions as role}
													<option value={role}>{roleLabel(role)}</option>
												{/each}
											</select>
											<button class="danger small-btn" onclick={() => removeMember(member)}>
												Remove
											</button>
										{:else}
											<span class="badge">{roleLabel(member.role)}</span>
										{/if}
									</div>
								</div>
							{/each}
						</div>
					{/if}
				</div>

				{#if canManageMembers}
					<div class="card">
						<h3>Invite someone</h3>
						<form class="invite-form" onsubmit={createInvitation}>
							<label>
								Email
								<input
									type="email"
									required
									placeholder="teammate@example.com"
									bind:value={memberInviteEmail}
								/>
							</label>
							<div class="form-row">
								<label>
									Role
									<select bind:value={memberInviteRole}>
										{#each roleOptions as role}
											<option value={role}>{roleLabel(role)}</option>
										{/each}
									</select>
								</label>
								<label>
									Invitation expires in
									<select bind:value={memberInviteHours}>
										<option value={24}>24 hours</option>
										<option value={168}>7 days</option>
										<option value={720}>30 days</option>
									</select>
								</label>
							</div>
							{#if memberInviteError}
								<p class="error">{memberInviteError}</p>
							{/if}
							<div>
								<button type="submit" disabled={memberInviteBusy}>
									{memberInviteBusy ? 'Creating…' : 'Create invitation'}
								</button>
							</div>
						</form>

						{#if issuedInvite}
							<div class="install-box">
								<div class="install-head">
									<strong>Invitation link</strong>
									<span class="muted small">For {issuedInvite.email}</span>
								</div>
								<pre class="command">{issuedInvite.url}</pre>
								<div class="install-actions">
									<button type="button" onclick={copyInviteLink}>
										{inviteCopyStatus || 'Copy link'}
									</button>
									<button
										type="button"
										class="secondary"
										onclick={() => (issuedInvite = null)}
									>
										Dismiss
									</button>
									<span class="muted small">
										Role: {roleLabel(issuedInvite.role)} · Expires {formatDateTime(
											issuedInvite.expires_at
										)}
									</span>
								</div>
							</div>
						{/if}
					</div>
				{/if}

				<div class="card">
					<h3>Pending invitations</h3>
					{#if invitationsError}
						<p class="error">{invitationsError}</p>
					{/if}
					{#if invitationsLoading && invitations.length === 0}
						<p class="muted">Loading…</p>
					{:else if invitations.length === 0}
						<p class="muted small">No pending invitations.</p>
					{:else}
						<div class="list">
							{#each invitations as invitation (invitation.id)}
								<div class="list-row">
									<div>
										<strong>{invitation.email}</strong>
										<p class="muted small">
											{roleLabel(invitation.role)} · Expires {formatDateTime(
												invitation.expires_at
											)}{#if invitation.expired} · expired{/if}
										</p>
									</div>
									{#if canManageMembers}
										<button
											class="danger small-btn"
											onclick={() => revokeInvitation(invitation)}
										>
											Revoke
										</button>
									{/if}
								</div>
							{/each}
						</div>
					{/if}
				</div>
			{/if}
		{:else if activeTab === 'settings'}
			<section class="section-head">
				<div>
					<h2>User settings</h2>
					<p class="muted">Manage your profile, password, and active sessions.</p>
				</div>
			</section>

			<div class="account-grid">
				<div class="card">
					<h3>Profile</h3>
					<form onsubmit={saveProfile}>
						<label>
							Email
							<input type="email" value={me.user.email} disabled />
						</label>
						<label>
							Display name
							<input type="text" required bind:value={profileDisplayName} autocomplete="name" />
						</label>
						{#if profileError}
							<p class="error">{profileError}</p>
						{/if}
						{#if profileSaved}
							<p class="ok">{profileSaved}</p>
						{/if}
						<div>
							<button type="submit" disabled={profileBusy}>
								{profileBusy ? 'Saving…' : 'Save profile'}
							</button>
						</div>
					</form>
				</div>

				<div class="card">
					<h3>Password</h3>
					<form onsubmit={changePassword}>
						<label>
							Current password
							<input
								type="password"
								bind:value={currentPassword}
								autocomplete="current-password"
								placeholder="Leave blank if you have no password yet"
							/>
						</label>
						<label>
							New password
							<input
								type="password"
								required
								minlength="12"
								bind:value={newPassword}
								autocomplete="new-password"
							/>
						</label>
						<label>
							Confirm new password
							<input
								type="password"
								required
								minlength="12"
								bind:value={confirmNewPassword}
								autocomplete="new-password"
							/>
						</label>
						{#if passwordError}
							<p class="error">{passwordError}</p>
						{/if}
						{#if passwordSaved}
							<p class="ok">{passwordSaved}</p>
						{/if}
						<div>
							<button type="submit" disabled={passwordBusy}>
								{passwordBusy ? 'Updating…' : 'Change password'}
							</button>
						</div>
					</form>
				</div>
			</div>

			<div class="card">
				<div class="card-head">
					<div>
						<h3>Active sessions</h3>
						<p class="muted small">Devices signed in to your account.</p>
					</div>
					<button
						class="secondary small-btn"
						onclick={revokeOtherSessions}
						disabled={sessionsBusy || !sessions.some((session) => !session.current)}
					>
						{sessionsBusy ? 'Working…' : 'Sign out other sessions'}
					</button>
				</div>
				{#if sessionsError}
					<p class="error">{sessionsError}</p>
				{/if}
				{#if sessionsMessage}
					<p class="ok">{sessionsMessage}</p>
				{/if}
				{#if sessionsLoading && sessions.length === 0}
					<p class="muted">Loading…</p>
				{:else if sessions.length === 0}
					<p class="muted small">No active sessions.</p>
				{:else}
					<div class="list">
						{#each sessions as session (session.id)}
							<div class="list-row">
								<div class="session-info">
									<strong>{session.current ? 'This device' : session.user_agent || 'Unknown device'}</strong>
									<p class="muted small">
										{session.ip_address || 'unknown IP'} · Created {formatDateTime(
											session.created_at
										)} · Last used {formatRelative(session.last_used_at)} · Expires {formatDateTime(
											session.expires_at
										)}{#if session.expired} · expired{/if}
									</p>
									{#if session.current && session.user_agent}
										<p class="muted small">{session.user_agent}</p>
									{/if}
								</div>
								<button class="secondary small-btn" onclick={() => revokeSession(session)}>
									{session.current ? 'Sign out' : 'Revoke'}
								</button>
							</div>
						{/each}
					</div>
				{/if}
			</div>
		{/if}
			</main>
		</div>
	{:else}
		<main class="auth-main">
			<div class="card auth-card">
				<div class="auth-brand">
					<Logo size={38} />
					<div>
						<h1>mangez</h1>
						<p class="auth-brand-sub">Host management</p>
					</div>
				</div>
				<p class="auth-title">
					{mode === 'login' ? 'Sign in to your account' : 'Create an account and project'}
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
						Project name
						<input
							type="text"
							required
							maxlength="100"
							bind:value={projectName}
							autocomplete="organization"
						/>
					</label>
				{/if}
				{#if error}
					<p class="error">{error}</p>
				{/if}
				<button type="submit" disabled={busy}>
					{busy ? 'Working…' : mode === 'login' ? 'Sign in' : 'Create account'}
				</button>
				{#if !inviteToken}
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
				{:else}
					<p class="muted small">
						Sign in with {invitePreview?.email ?? 'the invited email'} to accept your invitation.
					</p>
				{/if}
			</form>
			</div>
		</main>
	{/if}

	{#if terminalAgent && selectedProject}
		<Terminal
			projectId={selectedProjectId}
			agentId={terminalAgent.id}
			agentName={terminalAgent.name}
			onclose={() => (terminalAgent = null)}
		/>
	{/if}

	{#if vncAgent && selectedProject}
		<Vnc
			projectId={selectedProjectId}
			agentId={vncAgent.id}
			agentName={vncAgent.name}
			onclose={() => (vncAgent = null)}
		/>
	{/if}
</div>
