<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import AuthShell from '#lib/AuthShell.svelte';
	import { api, defaultProjectHref, loadMe, responseError, session } from '#lib/state.svelte.js';
	import { getPasskey, passkeyErrorMessage, passkeysAvailable } from '#lib/webauthn.js';

	type LoginStep = 'email' | 'auth' | 'guest' | 'totp';

	let step = $state<LoginStep>('email');
	let email = $state('');
	let password = $state('');
	let passkeyAvailable = $state(false);
	let error = $state('');
	let busy = $state(false);
	let challengeToken = $state('');
	let code = $state('');
	let resendMessage = $state('');
	let resendError = $state('');
	let resendBusy = $state(false);
	let guestEnabled = $state(false);
	let guestBusy = $state(false);
	let guestName = $state('');
	let guestError = $state('');
	let authMode = $state<'passkey' | 'password'>('password');

	const redirect = $derived.by(() => {
		const value = page.url.searchParams.get('redirect') ?? '';
		return value.startsWith('/') && !value.startsWith('//') ? value : '';
	});
	const signupHref = $derived(
		redirect ? `/signup?redirect=${encodeURIComponent(redirect)}` : '/signup'
	);
	const forgotHref = $derived(
		email.trim() ? `/forgot-password?email=${encodeURIComponent(email.trim())}` : '/forgot-password'
	);
	const canUsePasskey = passkeysAvailable();

	onMount(async () => {
		try {
			const res = await api('/api/settings/public');
			if (res.ok) {
				const payload = (await res.json()) as { guest_access_enabled?: boolean };
				guestEnabled = Boolean(payload.guest_access_enabled);
			}
		} catch {
			guestEnabled = false;
		}
	});

	function startGuest() {
		guestName = '';
		guestError = '';
		error = '';
		step = 'guest';
	}

	function backToEmail() {
		step = 'email';
		guestName = '';
		guestError = '';
		error = '';
	}

	function choosePassword() {
		authMode = 'password';
		error = '';
	}

	function choosePasskey() {
		authMode = 'passkey';
		error = '';
	}

	async function continueAsGuest(event: SubmitEvent) {
		event.preventDefault();
		if (guestBusy) return;
		const displayName = guestName.trim();
		if (!displayName) {
			guestError = 'Enter a display name to continue as guest';
			return;
		}
		guestBusy = true;
		guestError = '';
		try {
			const res = await api('/api/auth/guest', {
				method: 'POST',
				body: JSON.stringify({ display_name: displayName })
			});
			if (!res.ok) {
				guestError = await responseError(res, 'Guest access is unavailable');
				return;
			}
			await finishLogin();
		} catch {
			guestError = 'API unreachable';
		} finally {
			guestBusy = false;
		}
	}

	async function finishLogin() {
		await loadMe(true);
		await goto(redirect || defaultProjectHref(session.me), { replaceState: true });
	}

	async function submitEmail(event: SubmitEvent) {
		event.preventDefault();
		const trimmed = email.trim();
		if (!trimmed) {
			error = 'Enter your email address';
			return;
		}
		busy = true;
		error = '';
		try {
			const res = await api('/api/auth/login/options', {
				method: 'POST',
				body: JSON.stringify({ email: trimmed })
			});
			if (!res.ok) {
				error = await responseError(res, 'Could not continue sign-in');
				return;
			}
			const payload = (await res.json()) as { passkey_available?: boolean };
			email = trimmed;
			passkeyAvailable = Boolean(payload.passkey_available);
			password = '';
			authMode = canUsePasskey && passkeyAvailable ? 'passkey' : 'password';
			step = 'auth';
		} catch {
			error = 'API unreachable';
		} finally {
			busy = false;
		}
	}

	function changeEmail() {
		step = 'email';
		password = '';
		passkeyAvailable = false;
		authMode = 'password';
		challengeToken = '';
		code = '';
		error = '';
	}

	async function submitAuth(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = '';
		try {
			const res = await api('/api/auth/login', {
				method: 'POST',
				body: JSON.stringify({ email: email.trim(), password })
			});
			if (!res.ok) {
				error = await responseError(res, 'Could not sign in');
				return;
			}
			const payload = (await res.json()) as {
				two_factor_required?: boolean;
				challenge_token?: string;
			};
			if (payload.two_factor_required && payload.challenge_token) {
				challengeToken = payload.challenge_token;
				code = '';
				password = '';
				step = 'totp';
				return;
			}
			await finishLogin();
		} catch {
			error = 'API unreachable';
		} finally {
			busy = false;
		}
	}

	async function submitTwoFactor(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = '';
		try {
			const res = await api('/api/auth/login/2fa', {
				method: 'POST',
				body: JSON.stringify({ challenge_token: challengeToken, code: code.trim() })
			});
			if (!res.ok) {
				error = await responseError(res, 'Could not verify authentication code');
				return;
			}
			await finishLogin();
		} catch {
			error = 'API unreachable';
		} finally {
			busy = false;
		}
	}

	async function signInWithPasskey() {
		const trimmed = email.trim();
		if (!trimmed) {
			error = 'Enter your email address first';
			return;
		}
		busy = true;
		error = '';
		try {
			const start = await api('/api/auth/passkeys/login/start', {
				method: 'POST',
				body: JSON.stringify({ email: trimmed })
			});
			if (!start.ok) {
				error = await responseError(start, 'Could not start passkey sign-in');
				return;
			}
			const startPayload = (await start.json()) as {
				challenge_token: string;
				options: Parameters<typeof getPasskey>[0];
			};
			const credential = await getPasskey(startPayload.options);
			const finish = await api('/api/auth/passkeys/login/finish', {
				method: 'POST',
				body: JSON.stringify({
					challenge_token: startPayload.challenge_token,
					credential
				})
			});
			if (!finish.ok) {
				error = await responseError(finish, 'Passkey sign-in failed');
				return;
			}
			await finishLogin();
		} catch (err) {
			error = passkeyErrorMessage(err);
		} finally {
			busy = false;
		}
	}

	function backToAuth() {
		step = 'auth';
		challengeToken = '';
		code = '';
		error = '';
	}

	async function resendVerification() {
		resendBusy = true;
		resendMessage = '';
		resendError = '';
		try {
			const res = await api('/api/auth/email/resend', {
				method: 'POST',
				body: JSON.stringify({ email: email.trim() })
			});
			if (!res.ok) {
				resendError = await responseError(res, 'Could not resend verification email');
				return;
			}
			resendMessage = 'Verification email sent.';
		} catch {
			resendError = 'API unreachable';
		} finally {
			resendBusy = false;
		}
	}
</script>

<AuthShell>
	<p class="auth-title">Sign in to your account</p>
	{#if step === 'totp'}
		<form onsubmit={submitTwoFactor}>
			<p class="muted small">
				Enter the 6-digit code from your authenticator app, or one of your recovery codes.
			</p>
			<label>
				Authentication code
				<input
					type="text"
					required
					bind:value={code}
					autocomplete="one-time-code"
					autocapitalize="characters"
				/>
			</label>
			{#if error}
				<p class="error">{error}</p>
			{/if}
			<button type="submit" disabled={busy}>
				{busy ? 'Verifying…' : 'Verify'}
			</button>
			<button class="link" type="button" onclick={backToAuth} disabled={busy}>
				Back to sign-in options
			</button>
		</form>
	{:else if step === 'auth'}
		<div class="login-account">
			<span class="login-account-email">{email}</span>
			<button class="link" type="button" onclick={changeEmail} disabled={busy}>
				Change account
			</button>
		</div>
		{#if canUsePasskey && passkeyAvailable && authMode === 'passkey'}
			<button
				class="auth-passkey-button"
				type="button"
				onclick={signInWithPasskey}
				disabled={busy}
			>
				{busy ? 'Waiting for passkey…' : 'Sign in with a passkey'}
			</button>
			{#if error}
				<p class="error">{error}</p>
			{/if}
			<div class="auth-links">
				<button class="link" type="button" onclick={choosePassword} disabled={busy}>
					Sign in with password
				</button>
				<a class="link" href={forgotHref}>Forgot password?</a>
			</div>
		{:else}
			{#if canUsePasskey && passkeyAvailable}
				<button
					class="link auth-passkey-link"
					type="button"
					onclick={choosePasskey}
					disabled={busy}
				>
					Sign in with a passkey
				</button>
			{/if}
			<form onsubmit={submitAuth}>
				<label>
					Password
					<input
						type="password"
						required
						minlength="12"
						bind:value={password}
						autocomplete="current-password"
					/>
				</label>
				{#if error}
					<p class="error">{error}</p>
					{#if error.toLowerCase().includes('verify your email')}
						{#if resendMessage}
							<p class="ok">{resendMessage}</p>
						{/if}
						{#if resendError}
							<p class="error">{resendError}</p>
						{/if}
						<button
							class="link"
							type="button"
							onclick={resendVerification}
							disabled={resendBusy}
						>
							{resendBusy ? 'Sending…' : 'Resend verification email'}
						</button>
					{/if}
				{/if}
				<button type="submit" disabled={busy}>
					{busy ? 'Signing in…' : 'Sign in'}
				</button>
				<a class="link" href={forgotHref}>Forgot password?</a>
			</form>
		{/if}
	{:else if step === 'guest'}
		<form onsubmit={continueAsGuest}>
			<label>
				Display name
				<input
					type="text"
					required
					maxlength="64"
					bind:value={guestName}
					autocomplete="nickname"
				/>
			</label>
			{#if guestError}
				<p class="error">{guestError}</p>
			{/if}
			<button type="submit" disabled={guestBusy || busy}>
				{guestBusy ? 'Entering…' : 'Continue as guest'}
			</button>
			<button class="link" type="button" onclick={backToEmail} disabled={guestBusy || busy}>
				Back to sign in
			</button>
		</form>
	{:else}
		<form onsubmit={submitEmail}>
			<p class="muted small">Enter your email address to continue.</p>
			<label>
				Email
				<input type="email" required bind:value={email} autocomplete="username" />
			</label>
			{#if error}
				<p class="error">{error}</p>
			{/if}
			<button type="submit" disabled={busy}>
				{busy ? 'Checking…' : 'Next'}
			</button>
			<a class="link" href={signupHref}>Need an account? Register</a>
			<a class="link" href="/forgot-password">Forgot password?</a>
		</form>
		{#if guestEnabled}
			<div class="auth-divider"><span>or</span></div>
			<button type="button" class="secondary" onclick={startGuest} disabled={busy}>
				Continue as guest
			</button>
		{/if}
	{/if}
</AuthShell>
