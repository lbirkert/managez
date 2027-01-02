<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import Logo from '#lib/Logo.svelte';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import { PERMISSION_OPTIONS, api, formatDateTime, responseError } from '#lib/state.svelte.js';

	type MailSettings = {
		enabled: boolean;
		host: string;
		port: number;
		security: string;
		username: string;
		password_set: boolean;
		from_email: string;
		from_name: string;
	};

	type Settings = {
		allow_registration: boolean;
		require_email_verification: boolean;
		guest_access_enabled: boolean;
		guest_permissions: string[];
		app_url: string;
		mail: MailSettings;
	};

	type Release = {
		channel: string;
		tag: string;
		version: string;
		name: string | null;
		published_at: string | null;
		commit: string | null;
		up_to_date: boolean;
	};

	type UpdateStatus = {
		current_version: string;
		current_commit: string | null;
		can_update: boolean;
		helper_path: string;
		stable: Release | null;
		nightly: Release | null;
		check_error: string | null;
	};

	let authenticated = $state(false);
	let checking = $state(true);
	let otp = $state('');
	let loginError = $state('');
	let loginBusy = $state(false);

	let settings = $state<Settings | null>(null);
	let loadError = $state('');
	let allowRegistration = $state(true);
	let requireVerification = $state(false);
	let guestAccessEnabled = $state(false);
	let guestPermissions = $state<string[]>([]);
	let appUrl = $state('');
	let mailEnabled = $state(false);
	let mailHost = $state('');
	let mailPort = $state(587);
	let mailSecurity = $state('starttls');
	let mailUsername = $state('');
	let mailPassword = $state('');
	let mailPasswordSet = $state(false);
	let mailFromEmail = $state('');
	let mailFromName = $state('managez');
	let saveBusy = $state(false);
	let saveError = $state('');
	let saveMessage = $state('');

	let testTo = $state('');
	let testBusy = $state(false);
	let testError = $state('');
	let testMessage = $state('');

	let updateStatus = $state<UpdateStatus | null>(null);
	let updateError = $state('');
	let updateMessage = $state('');
	let updateBusy = $state('');
	let customTag = $state('');

	async function handleUnauthorized(res: Response, fallback: string) {
		if (res.status === 401) {
			authenticated = false;
			settings = null;
			loginError = '';
			loginBusy = false;
			return '';
		}
		return responseError(res, fallback);
	}

	async function checkSession() {
		checking = true;
		try {
			const res = await api('/api/config/session');
			if (res.ok) {
				const data = (await res.json()) as { authenticated?: boolean };
				authenticated = Boolean(data.authenticated);
			}
		} catch {
			authenticated = false;
		} finally {
			checking = false;
		}
		if (authenticated) await loadConfig();
	}

	async function submitOtp(event: SubmitEvent) {
		event.preventDefault();
		loginBusy = true;
		loginError = '';
		try {
			const res = await api('/api/config/session', {
				method: 'POST',
				body: JSON.stringify({ otp: otp.trim() })
			});
			if (!res.ok) {
				loginError =
					res.status === 401
						? 'Invalid or expired code. Generate a new one on the server.'
						: await responseError(res, 'Could not sign in');
				return;
			}
			otp = '';
			authenticated = true;
			await loadConfig();
		} catch {
			loginError = 'API unreachable';
		} finally {
			loginBusy = false;
		}
	}

	async function endSession() {
		try {
			await api('/api/config/session', { method: 'DELETE' });
		} catch {
			// ignore
		}
		authenticated = false;
		settings = null;
		updateStatus = null;
	}

	async function loadConfig() {
		loadError = '';
		try {
			const res = await api('/api/config');
			if (!res.ok) {
				const msg = await handleUnauthorized(res, 'Could not load configuration');
				if (msg) loadError = msg;
				return;
			}
			const data = (await res.json()) as { settings: Settings };
			applySettings(data.settings);
			await loadUpdateStatus();
		} catch {
			loadError = 'API unreachable';
		}
	}

	function applySettings(next: Settings) {
		settings = next;
		allowRegistration = next.allow_registration;
		requireVerification = next.require_email_verification;
		guestAccessEnabled = Boolean(next.guest_access_enabled);
		guestPermissions = next.guest_permissions ?? [];
		appUrl = next.app_url;
		mailEnabled = next.mail.enabled;
		mailHost = next.mail.host;
		mailPort = next.mail.port;
		mailSecurity = next.mail.security;
		mailUsername = next.mail.username;
		mailPassword = '';
		mailPasswordSet = next.mail.password_set;
		mailFromEmail = next.mail.from_email;
		mailFromName = next.mail.from_name;
	}

	async function saveSettings(event: SubmitEvent) {
		event.preventDefault();
		saveBusy = true;
		saveError = '';
		saveMessage = '';
		try {
			const res = await api('/api/config', {
				method: 'PATCH',
				body: JSON.stringify({
					allow_registration: allowRegistration,
					require_email_verification: requireVerification,
					guest_access_enabled: guestAccessEnabled,
					guest_permissions: guestPermissions,
					app_url: appUrl,
					mail: {
						enabled: mailEnabled,
						host: mailHost,
						port: Number(mailPort),
						security: mailSecurity,
						username: mailUsername,
						password: mailPassword === '' ? null : mailPassword,
						from_email: mailFromEmail,
						from_name: mailFromName
					}
				})
			});
			if (!res.ok) {
				const msg = await handleUnauthorized(res, 'Could not save settings');
				if (msg) saveError = msg;
				return;
			}
			const data = (await res.json()) as { settings: Settings };
			applySettings(data.settings);
			saveMessage = 'Settings saved.';
		} catch {
			saveError = 'API unreachable';
		} finally {
			saveBusy = false;
		}
	}

	async function sendTestMail(event: SubmitEvent) {
		event.preventDefault();
		testBusy = true;
		testError = '';
		testMessage = '';
		try {
			const res = await api('/api/config/mail/test', {
				method: 'POST',
				body: JSON.stringify({ to: testTo.trim() })
			});
			if (!res.ok) {
				const msg = await handleUnauthorized(res, 'Could not send test email');
				if (msg) testError = msg;
				return;
			}
			testMessage = 'Test email sent. Check the inbox.';
		} catch {
			testError = 'API unreachable';
		} finally {
			testBusy = false;
		}
	}

	async function loadUpdateStatus() {
		updateError = '';
		try {
			const res = await api('/api/config/update');
			if (!res.ok) {
				const msg = await handleUnauthorized(res, 'Could not check server updates');
				if (msg) updateError = msg;
				return;
			}
			updateStatus = (await res.json()) as UpdateStatus;
		} catch {
			updateError = 'API unreachable';
		}
	}

	async function startUpdate(tag: string, label: string) {
		updateError = '';
		updateMessage = '';
		const confirmed = await confirmAction({
			title: 'Update server',
			message: `Update the server to ${label}? The server will restart and in-flight connections will drop.`,
			confirmLabel: 'Update server',
			danger: true
		});
		if (!confirmed) return;
		updateBusy = tag;
		try {
			const res = await api('/api/config/update', {
				method: 'POST',
				body: JSON.stringify({ tag })
			});
			if (!res.ok) {
				const msg = await handleUnauthorized(res, 'Could not start server update');
				if (msg) updateError = msg;
				return;
			}
			const payload = (await res.json()) as { message?: string };
			updateMessage = payload.message || 'Server update started.';
		} catch {
			updateError = 'API unreachable';
		} finally {
			updateBusy = '';
		}
	}

	function submitCustomUpdate(event: SubmitEvent) {
		event.preventDefault();
		const tag = customTag.trim();
		if (!tag) return;
		void startUpdate(tag, tag);
	}

	onMount(() => {
		void checkSession();
	});
</script>

{#if checking}
	<main class="auth-main">
		<div class="loading-state"><p class="muted">Loading…</p></div>
	</main>
{:else if !authenticated}
	<main class="auth-main">
		<div class="card auth-card">
			<div class="auth-brand">
				<Logo size={38} />
				<div>
					<h1>managez</h1>
				</div>
			</div>
			<form onsubmit={submitOtp}>
				<p class="muted small">
					Generate a one-time code on the server with <code>/opt/managez/managez-server config-otp</code>.
					The code expires after 5 minutes without activity; each request resets the timer.
				</p>
				<label>
					Config access code
					<input type="text" required bind:value={otp} autocomplete="one-time-code" />
				</label>
				{#if loginError}
					<p class="error">{loginError}</p>
				{/if}
				<button type="submit" disabled={loginBusy}>
					{loginBusy ? 'Checking…' : 'Unlock configuration'}
				</button>
				<a class="link" href="/login">Back to sign in</a>
			</form>
		</div>
	</main>
{:else}
	<div class="config-page">
		<header class="config-header">
			<div class="config-brand">
				<Logo size={30} />
				<div>
					<h1>Server configuration</h1>
				</div>
			</div>
			<button class="secondary" type="button" onclick={endSession}>End access</button>
		</header>

		{#if loadError}
			<p class="error">{loadError}</p>
		{/if}

		{#if settings}
			<div class="config-grid">
				<form class="card config-card" onsubmit={saveSettings}>
					<div class="card-head">
						<div>
							<h3>General</h3>
							<p class="muted small">Registration, verification, and public URL settings.</p>
						</div>
					</div>
					<label class="checkbox-row">
						<input type="checkbox" bind:checked={allowRegistration} />
						<span>Allow new account registration</span>
					</label>
					<label class="checkbox-row">
						<input type="checkbox" bind:checked={requireVerification} />
						<span>Require email verification before sign-in (requires mail)</span>
					</label>
					<label class="checkbox-row">
						<input type="checkbox" bind:checked={guestAccessEnabled} />
						<span>Allow guest accounts (temporary accounts with a display name)</span>
					</label>
					<fieldset class="guest-permissions-fieldset">
						<legend>Guest permissions</legend>
						<p class="muted small">
							Maximum permissions a guest can hold. Project roles and invitations can grant
							less, never more.
						</p>
						<div class="role-checkbox-grid">
							{#each PERMISSION_OPTIONS as option (option.value)}
								<label class="checkbox-row role-checkbox">
									<input
										type="checkbox"
										checked={guestPermissions.includes(option.value)}
										onchange={() => {
											guestPermissions = guestPermissions.includes(option.value)
												? guestPermissions.filter((item) => item !== option.value)
												: [...guestPermissions, option.value];
										}}
									/>
									<span>{option.label}</span>
								</label>
							{/each}
						</div>
					</fieldset>
					<label>
						Public app URL
						<input
							type="url"
							bind:value={appUrl}
							placeholder="https://managez.example.com"
							autocomplete="off"
						/>
					</label>
					<p class="muted small">
						Used in verification and password reset links. Leave empty to use the request origin.
					</p>

					<div class="config-divider"></div>
					<h3>Mail server</h3>
					<label class="checkbox-row">
						<input type="checkbox" bind:checked={mailEnabled} />
						<span>Enable outgoing mail (SMTP)</span>
					</label>
					<div class="form-row">
						<label>
							SMTP host
							<input type="text" bind:value={mailHost} placeholder="smtp.example.com" />
						</label>
						<label>
							Port
							<input type="number" min="1" max="65535" bind:value={mailPort} />
						</label>
						<label>
							Security
							<select bind:value={mailSecurity}>
								<option value="starttls">STARTTLS</option>
								<option value="tls">TLS</option>
								<option value="none">None</option>
							</select>
						</label>
					</div>
					<div class="form-row">
						<label>
							Username
							<input type="text" bind:value={mailUsername} autocomplete="off" />
						</label>
						<label>
							Password
							<input
								type="password"
								bind:value={mailPassword}
								placeholder={mailPasswordSet ? 'Leave blank to keep saved password' : ''}
								autocomplete="new-password"
							/>
						</label>
					</div>
					<div class="form-row">
						<label>
							From email
							<input type="email" bind:value={mailFromEmail} placeholder="managez@example.com" />
						</label>
						<label>
							From name
							<input type="text" bind:value={mailFromName} />
						</label>
					</div>
					{#if saveError}
						<p class="error">{saveError}</p>
					{/if}
					{#if saveMessage}
						<p class="ok">{saveMessage}</p>
					{/if}
					<div class="form-actions">
						<button type="submit" disabled={saveBusy}>
							{saveBusy ? 'Saving…' : 'Save settings'}
						</button>
					</div>
				</form>

				<div class="config-side">
					<form class="card config-card" onsubmit={sendTestMail}>
						<div class="card-head">
							<div>
								<h3>Test mail</h3>
								<p class="muted small">Send a test email using the saved settings.</p>
							</div>
						</div>
						<label>
							Recipient
							<input type="email" required bind:value={testTo} placeholder="you@example.com" />
						</label>
						{#if testError}
							<p class="error">{testError}</p>
						{/if}
						{#if testMessage}
							<p class="ok">{testMessage}</p>
						{/if}
						<div class="form-actions">
							<button class="secondary" type="submit" disabled={testBusy}>
								{testBusy ? 'Sending…' : 'Send test email'}
							</button>
						</div>
					</form>

					<div class="card config-card">
						<div class="card-head">
							<div>
								<h3>Server update</h3>
								<p class="muted small">Update this server from GitHub releases.</p>
							</div>
							<button
								class="secondary small-btn"
								type="button"
								onclick={() => loadUpdateStatus()}
							>
								Refresh
							</button>
						</div>
						{#if updateError}
							<p class="error">{updateError}</p>
						{/if}
						{#if updateMessage}
							<p class="ok">{updateMessage}</p>
						{/if}
						{#if updateStatus}
							<p class="muted small">
								Running <code>{updateStatus.current_version}</code>
								{#if !updateStatus.can_update}
									· web updates require a systemd installation created by install-server.sh
								{/if}
							</p>
							{#if updateStatus.check_error}
								<p class="muted small">Release check: {updateStatus.check_error}</p>
							{/if}
							<div class="list">
								{#each [updateStatus.stable, updateStatus.nightly].filter((release): release is Release => release !== null) as release (release.channel)}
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
												type="button"
												disabled={!updateStatus.can_update || Boolean(updateBusy)}
												onclick={() => startUpdate(release.tag, release.tag)}
											>
												{updateBusy === release.tag ? 'Updating…' : 'Update'}
											</button>
										{/if}
									</div>
								{/each}
							</div>
							<form class="config-custom-update" onsubmit={submitCustomUpdate}>
								<label>
									Update to a specific release tag
									<input
										type="text"
										bind:value={customTag}
										placeholder="v0.1.0 or main-nightly"
										autocomplete="off"
									/>
								</label>
								<button
									class="secondary"
									type="submit"
									disabled={!updateStatus.can_update || Boolean(updateBusy) || !customTag.trim()}
								>
									{updateBusy === customTag.trim() ? 'Updating…' : 'Update to tag'}
								</button>
							</form>
						{/if}
					</div>
				</div>
			</div>
		{/if}
	</div>
{/if}
