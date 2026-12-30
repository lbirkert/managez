<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import Avatar from '#lib/Avatar.svelte';
	import {
		api,
		formatDateTime,
		formatRelative,
		loadMe,
		logout,
		responseError,
		session
	} from '#lib/state.svelte.js';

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

	let syncUserId = '';

	$effect(() => {
		const user = session.me?.user;
		if (user && user.id !== syncUserId) {
			syncUserId = user.id;
			profileDisplayName = user.display_name;
		}
	});

	onMount(() => {
		void loadSessions();
	});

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

	async function revokeSession(target: SessionInfo) {
		sessionsError = '';
		sessionsMessage = '';
		try {
			const res = await api(`/api/auth/sessions/${target.id}`, { method: 'DELETE' });
			if (!res.ok) {
				sessionsError = await responseError(res, 'Could not revoke session');
				return;
			}
			if (target.current) {
				await logout();
				await goto('/login', { replaceState: true });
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

	async function signOut() {
		await logout();
		await goto('/login', { replaceState: true });
	}
</script>

<section class="section-head">
	<div class="machine-title">
		{#if session.me}
			<Avatar
				name={session.me.user.display_name || session.me.user.email}
				url={session.me.user.avatar_url}
				size={38}
			/>
		{/if}
		<div>
			<h2>User settings</h2>
			<p class="muted">Manage your profile, password, and active sessions.</p>
		</div>
	</div>
	<button class="secondary" onclick={signOut}>Sign out</button>
</section>

{#if session.me}
	<div class="account-grid">
		<div class="card">
			<h3>Profile</h3>
			<form onsubmit={saveProfile}>
				<label>
					Email
					<input type="email" value={session.me.user.email} disabled />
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
				disabled={sessionsBusy || !sessions.some((item) => !item.current)}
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
				{#each sessions as item (item.id)}
					<div class="list-row">
						<div class="session-info">
							<strong>{item.current ? 'This device' : item.user_agent || 'Unknown device'}</strong>
							<p class="muted small">
								{item.ip_address || 'unknown IP'} · Created {formatDateTime(
									item.created_at
								)} · Last used {formatRelative(item.last_used_at)} · Expires {formatDateTime(
									item.expires_at
								)}{#if item.expired} · expired{/if}
							</p>
							{#if item.current && item.user_agent}
								<p class="muted small">{item.user_agent}</p>
							{/if}
						</div>
						<button class="secondary small-btn" onclick={() => revokeSession(item)}>
							{item.current ? 'Sign out' : 'Revoke'}
						</button>
					</div>
				{/each}
			</div>
		{/if}
	</div>
{/if}
