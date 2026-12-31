<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import Avatar from '#lib/Avatar.svelte';
	import AvatarControls from '#lib/AvatarControls.svelte';
	import {
		api,
		formatDateTime,
		formatRelative,
		loadMe,
		logout,
		responseError,
		session,
		setUserAvatar
	} from '#lib/state.svelte.js';
	import { downloadRecoveryCodesPdf } from '#lib/recoveryPdf.js';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import { createPasskey, passkeyErrorMessage, passkeysAvailable } from '#lib/webauthn.js';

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

	type PasskeyInfo = {
		id: string;
		name: string;
		created_at: string;
		last_used_at: string | null;
	};

	type UpdateRelease = {
		channel: string;
		tag: string;
		version: string;
		name: string | null;
		published_at: string | null;
		commit: string | null;
		up_to_date: boolean;
	};

	type ServerUpdateStatus = {
		current_version: string;
		current_commit: string | null;
		can_update: boolean;
		helper_path: string;
		stable: UpdateRelease | null;
		nightly: UpdateRelease | null;
		check_error: string | null;
	};

	type TotpSetup = {
		secret: string;
		otpauth_url: string;
		qr_png: string;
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

	let totpSetup = $state<TotpSetup | null>(null);
	let totpCode = $state('');
	let totpBusy = $state(false);
	let totpError = $state('');
	let totpMessage = $state('');
	let recoveryCodes = $state<string[]>([]);
	let recoveryDownloaded = $state(false);
	let recoveryDownloadError = $state('');
	let disablePassword = $state('');
	let disableCode = $state('');
	let disableBusy = $state(false);
	let disableError = $state('');

	let serverUpdate = $state<ServerUpdateStatus | null>(null);
	let serverUpdateLoading = $state(false);
	let serverUpdateError = $state('');
	let serverUpdateMessage = $state('');
	let serverUpdateBusy = $state('');

	let passkeys = $state<PasskeyInfo[]>([]);
	let passkeysLoading = $state(false);
	let passkeysError = $state('');
	let passkeysBusy = $state(false);
	let passkeyName = $state('');

	let syncUserId = '';

	const canUsePasskey = passkeysAvailable();
	const twoFactorEnabled = $derived(session.me?.user.two_factor_enabled ?? false);
	const isServerAdmin = $derived(session.me?.user.is_server_admin ?? false);

	$effect(() => {
		const user = session.me?.user;
		if (user && user.id !== syncUserId) {
			syncUserId = user.id;
			profileDisplayName = user.display_name;
			totpSetup = null;
			totpCode = '';
			totpError = '';
			totpMessage = '';
			recoveryCodes = [];
			recoveryDownloaded = false;
			recoveryDownloadError = '';
			disablePassword = '';
			disableCode = '';
			disableError = '';
		}
	});

	onMount(() => {
		void loadSessions();
		void loadPasskeys();
		if (isServerAdmin) void loadServerUpdate();
	});

	async function loadServerUpdate() {
		serverUpdateLoading = true;
		serverUpdateError = '';
		try {
			const res = await api('/api/server/update');
			if (!res.ok) {
				serverUpdateError = await responseError(res, 'Could not check server updates');
				return;
			}
			serverUpdate = (await res.json()) as ServerUpdateStatus;
		} catch {
			serverUpdateError = 'API unreachable';
		} finally {
			serverUpdateLoading = false;
		}
	}

	async function startServerUpdate(release: UpdateRelease) {
		serverUpdateError = '';
		serverUpdateMessage = '';
		const confirmed = await confirmAction({
			title: 'Update server',
			message: `Update the server to ${release.tag}? The server will restart and in-flight connections will drop.`,
			confirmLabel: 'Update server',
			danger: true
		});
		if (!confirmed) return;
		serverUpdateBusy = release.channel;
		try {
			const res = await api('/api/server/update', {
				method: 'POST',
				body: JSON.stringify({ tag: release.tag })
			});
			if (!res.ok) {
				serverUpdateError = await responseError(res, 'Could not start server update');
				return;
			}
			const payload = (await res.json()) as { message?: string };
			serverUpdateMessage = payload.message || 'Server update started.';
		} catch {
			serverUpdateError = 'API unreachable';
		} finally {
			serverUpdateBusy = '';
		}
	}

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

	async function startTotpSetup() {
		totpBusy = true;
		totpError = '';
		totpMessage = '';
		recoveryCodes = [];
		recoveryDownloaded = false;
		recoveryDownloadError = '';
		try {
			const res = await api('/api/auth/2fa/setup', { method: 'POST' });
			if (!res.ok) {
				totpError = await responseError(res, 'Could not start two-factor setup');
				return;
			}
			totpSetup = (await res.json()) as TotpSetup;
			totpCode = '';
		} catch {
			totpError = 'API unreachable';
		} finally {
			totpBusy = false;
		}
	}

	function cancelTotpSetup() {
		totpSetup = null;
		totpCode = '';
		totpError = '';
	}

	async function downloadRecoveryCodes() {
		recoveryDownloadError = '';
		try {
			await downloadRecoveryCodesPdf(recoveryCodes, session.me?.user.email);
			recoveryDownloaded = true;
		} catch {
			recoveryDownloadError = 'Could not generate recovery codes PDF';
		}
	}

	async function enableTotp(event: SubmitEvent) {
		event.preventDefault();
		totpBusy = true;
		totpError = '';
		totpMessage = '';
		try {
			const res = await api('/api/auth/2fa/enable', {
				method: 'POST',
				body: JSON.stringify({ code: totpCode.trim() })
			});
			if (!res.ok) {
				totpError = await responseError(res, 'Could not enable two-factor authentication');
				return;
			}
			const payload = (await res.json()) as { recovery_codes: string[] };
			recoveryCodes = payload.recovery_codes;
			recoveryDownloaded = false;
			recoveryDownloadError = '';
			totpSetup = null;
			totpCode = '';
			totpMessage =
				'Two-factor authentication enabled. Download your recovery codes now; they are shown only once.';
			await loadMe(true);
		} catch {
			totpError = 'API unreachable';
		} finally {
			totpBusy = false;
		}
	}

	async function disableTotp(event: SubmitEvent) {
		event.preventDefault();
		disableBusy = true;
		disableError = '';
		totpMessage = '';
		try {
			const res = await api('/api/auth/2fa/disable', {
				method: 'POST',
				body: JSON.stringify({
					password: disablePassword || null,
					code: disableCode.trim()
				})
			});
			if (!res.ok) {
				disableError = await responseError(res, 'Could not disable two-factor authentication');
				return;
			}
			disablePassword = '';
			disableCode = '';
			recoveryCodes = [];
			totpSetup = null;
			totpMessage = 'Two-factor authentication disabled.';
			await loadMe(true);
		} catch {
			disableError = 'API unreachable';
		} finally {
			disableBusy = false;
		}
	}

	async function loadPasskeys() {
		passkeysLoading = true;
		passkeysError = '';
		try {
			const res = await api('/api/auth/passkeys');
			if (!res.ok) {
				passkeysError = await responseError(res, 'Failed to load passkeys');
				return;
			}
			const payload = (await res.json()) as { passkeys: PasskeyInfo[] };
			passkeys = payload.passkeys;
		} catch {
			passkeysError = 'API unreachable';
		} finally {
			passkeysLoading = false;
		}
	}

	async function registerPasskey() {
		passkeysBusy = true;
		passkeysError = '';
		try {
			const start = await api('/api/auth/passkeys/register/start', { method: 'POST' });
			if (!start.ok) {
				passkeysError = await responseError(start, 'Could not start passkey registration');
				return;
			}
			const startPayload = (await start.json()) as {
				challenge_token: string;
				options: Parameters<typeof createPasskey>[0];
			};
			const credential = await createPasskey(startPayload.options);
			const finish = await api('/api/auth/passkeys/register/finish', {
				method: 'POST',
				body: JSON.stringify({
					challenge_token: startPayload.challenge_token,
					credential,
					name: passkeyName.trim() || undefined
				})
			});
			if (!finish.ok) {
				passkeysError = await responseError(finish, 'Could not register passkey');
				return;
			}
			passkeyName = '';
			await loadPasskeys();
		} catch (err) {
			passkeysError = passkeyErrorMessage(err);
		} finally {
			passkeysBusy = false;
		}
	}

	async function removePasskey(passkey: PasskeyInfo) {
		passkeysError = '';
		try {
			const res = await api(`/api/auth/passkeys/${passkey.id}`, { method: 'DELETE' });
			if (!res.ok) {
				passkeysError = await responseError(res, 'Could not remove passkey');
				return;
			}
			await loadPasskeys();
		} catch {
			passkeysError = 'API unreachable';
		}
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
			<div class="avatar-settings">
				<span class="meta-label">Avatar</span>
				<AvatarControls
					kind="user"
					ownerId={session.me.user.id}
					name={session.me.user.display_name || session.me.user.email}
					url={session.me.user.avatar_url}
					onchange={(url) => setUserAvatar(url)}
				/>
			</div>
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

	<div class="account-grid">
		<div class="card">
			<div class="card-head">
				<div>
					<h3>Two-factor authentication</h3>
					<p class="muted small">
						{twoFactorEnabled
							? 'Enabled with an authenticator app.'
							: 'Protect sign-in with a time-based code.'}
					</p>
				</div>
				<span class={twoFactorEnabled ? 'badge badge-online' : 'badge'}>
					{twoFactorEnabled ? 'Enabled' : 'Disabled'}
				</span>
			</div>

			{#if totpMessage}
				<p class="ok">{totpMessage}</p>
			{/if}
			{#if totpError}
				<p class="error">{totpError}</p>
			{/if}

			{#if recoveryCodes.length > 0}
				<div class="recovery-codes">
					<p class="small">
						Store these one-time recovery codes somewhere safe. They are shown only once, so
						download the PDF and keep it in a secure place.
					</p>
					<div class="form-actions">
						<button type="button" onclick={downloadRecoveryCodes}>
							{recoveryDownloaded ? 'Download PDF again' : 'Download PDF'}
						</button>
						{#if recoveryDownloaded}
							<span class="ok small">PDF downloaded.</span>
						{/if}
					</div>
					{#if recoveryDownloadError}
						<p class="error small">{recoveryDownloadError}</p>
					{/if}
				</div>
			{/if}

			{#if twoFactorEnabled}
				<form onsubmit={disableTotp}>
					<label>
						Password
						<input
							type="password"
							bind:value={disablePassword}
							autocomplete="current-password"
						/>
					</label>
					<label>
						Authentication or recovery code
						<input
							type="text"
							required
							bind:value={disableCode}
							autocomplete="one-time-code"
						/>
					</label>
					{#if disableError}
						<p class="error">{disableError}</p>
					{/if}
					<div>
						<button type="submit" class="danger" disabled={disableBusy}>
							{disableBusy ? 'Disabling…' : 'Disable two-factor authentication'}
						</button>
					</div>
				</form>
			{:else if totpSetup}
				<div class="totp-setup">
					<img class="totp-qr" src={totpSetup.qr_png} alt="Authenticator QR code" />
					<p class="muted small">
						Scan the QR code, or enter this secret manually:
					</p>
					<code class="totp-secret">{totpSetup.secret}</code>
				</div>
				<form onsubmit={enableTotp}>
					<label>
						6-digit code
						<input
							type="text"
							required
							bind:value={totpCode}
							autocomplete="one-time-code"
							inputmode="numeric"
						/>
					</label>
					<div class="form-actions">
						<button type="submit" disabled={totpBusy}>
							{totpBusy ? 'Enabling…' : 'Enable two-factor authentication'}
						</button>
						<button type="button" class="secondary" onclick={cancelTotpSetup}>
							Cancel
						</button>
					</div>
				</form>
			{:else}
				<div>
					<button type="button" onclick={startTotpSetup} disabled={totpBusy}>
						{totpBusy ? 'Preparing…' : 'Set up two-factor authentication'}
					</button>
				</div>
			{/if}
		</div>

		<div class="card">
			<div class="card-head">
				<div>
					<h3>Passkeys</h3>
					<p class="muted small">Sign in with Touch ID, Windows Hello, or a security key.</p>
				</div>
			</div>
			{#if passkeysError}
				<p class="error">{passkeysError}</p>
			{/if}
			{#if canUsePasskey}
				<form
					class="passkey-form"
					onsubmit={(event) => {
						event.preventDefault();
						void registerPasskey();
					}}
				>
					<label>
						Passkey name
						<input
							type="text"
							bind:value={passkeyName}
							placeholder="e.g. MacBook Touch ID"
							maxlength="60"
						/>
					</label>
					<div>
						<button type="submit" disabled={passkeysBusy}>
							{passkeysBusy ? 'Waiting for authenticator…' : 'Add passkey'}
						</button>
					</div>
				</form>
			{:else}
				<p class="muted small">Passkeys are not supported in this browser.</p>
			{/if}
			{#if passkeysLoading && passkeys.length === 0}
				<p class="muted">Loading…</p>
			{:else if passkeys.length === 0}
				<p class="muted small">No passkeys registered yet.</p>
			{:else}
				<div class="list">
					{#each passkeys as passkey (passkey.id)}
						<div class="list-row">
							<div class="session-info">
								<strong>{passkey.name}</strong>
								<p class="muted small">
									Added {formatDateTime(passkey.created_at)} · Last used {passkey.last_used_at
										? formatRelative(passkey.last_used_at)
										: 'never'}
								</p>
							</div>
							<button
								class="secondary small-btn"
								onclick={() => removePasskey(passkey)}
								disabled={passkeysBusy}
							>
								Remove
							</button>
						</div>
					{/each}
				</div>
			{/if}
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

	{#if isServerAdmin}
		<div class="card server-update-card">
			<div class="card-head">
				<div>
					<h3>Server update</h3>
					<p class="muted small">Update this mangez server from GitHub releases.</p>
				</div>
				<button
					class="secondary small-btn"
					onclick={() => loadServerUpdate()}
					disabled={serverUpdateLoading}
				>
					{serverUpdateLoading ? 'Checking…' : 'Check for updates'}
				</button>
			</div>
			{#if serverUpdateError}
				<p class="error">{serverUpdateError}</p>
			{/if}
			{#if serverUpdateMessage}
				<p class="ok">{serverUpdateMessage}</p>
			{/if}
			{#if serverUpdate}
				<p class="muted small">
					Running <code>{serverUpdate.current_version}</code>
					{#if !serverUpdate.can_update}
						· web updates require a systemd installation created by install-server.sh
					{/if}
				</p>
				{#if serverUpdate.check_error}
					<p class="muted small">Release check: {serverUpdate.check_error}</p>
				{/if}
				<div class="list">
					{#each [serverUpdate.stable, serverUpdate.nightly].filter((release): release is UpdateRelease => release !== null) as release (release.channel)}
						<div class="list-row">
							<div class="session-info">
								<strong>
									{release.channel === 'nightly' ? 'Main nightly' : 'Stable release'} · {release.tag}
								</strong>
								<p class="muted small">
									{release.name || release.version}
									{#if release.published_at} · {formatDateTime(release.published_at)}{/if}
									{#if release.commit} · {release.commit}{/if}
								</p>
							</div>
							{#if release.up_to_date}
								<span class="badge badge-online">up to date</span>
							{:else}
								<button
									class="secondary small-btn"
									disabled={!serverUpdate.can_update || Boolean(serverUpdateBusy)}
									onclick={() => startServerUpdate(release)}
								>
									{serverUpdateBusy === release.channel ? 'Updating…' : 'Update'}
								</button>
							{/if}
						</div>
					{/each}
				</div>
			{/if}
		</div>
	{/if}
{/if}
