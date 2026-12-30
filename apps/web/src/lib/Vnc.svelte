<script lang="ts">
	import { onMount } from 'svelte';
	import {
		ChevronLeft,
		ChevronRight,
		Clipboard,
		Maximize,
		Minimize,
		Settings,
		X
	} from '@lucide/svelte';
	import { PUBLIC_API_URL } from '$app/env/public';
	import type RFB from '@novnc/novnc';

	type Props = {
		projectId: string;
		agentId: string;
		agentName: string;
		onclose: () => void;
	};

	let { projectId, agentId, agentName, onclose }: Props = $props();

	let container: HTMLDivElement;
	let modal: HTMLDivElement;
	let status = $state('connecting');
	let fullscreen = $state(false);
	let clipboardStatus = $state('');
	let clipboardTimer: ReturnType<typeof setTimeout> | undefined;
	let error = $state('');
	let needUsername = $state(false);
	let needPassword = $state(false);
	let username = $state('');
	let password = $state('');
	let sidebarOpen = $state(true);
	let panel = $state<'none' | 'clipboard' | 'settings'>('none');
	let clipboardText = $state('');
	let scaleViewport = $state(true);
	let viewOnly = $state(false);

	let rfb: RFB | undefined;
	let socket: WebSocket | undefined;
	let disposed = false;

	function vncUrl() {
		const base = PUBLIC_API_URL || window.location.origin;
		const url = new URL(base, window.location.origin);
		url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
		url.pathname = `/api/projects/${projectId}/agents/${agentId}/vnc`;
		return url.toString();
	}

	function flashClipboard(message: string) {
		clipboardStatus = message;
		if (clipboardTimer) clearTimeout(clipboardTimer);
		clipboardTimer = setTimeout(() => (clipboardStatus = ''), 2000);
	}

	function sendClipboardText() {
		if (!rfb || status !== 'connected') return;
		if (!clipboardText) return;
		rfb.clipboardPasteFrom(clipboardText);
		flashClipboard('Sent to remote');
	}

	async function pasteClipboard() {
		if (!rfb) return;
		try {
			const text = await navigator.clipboard.readText();
			if (!text) {
				flashClipboard('Clipboard empty');
				return;
			}
			clipboardText = text;
			rfb.clipboardPasteFrom(text);
			flashClipboard('Sent to remote');
		} catch {
			flashClipboard('Clipboard permission denied');
		}
	}

	async function toggleFullscreen() {
		try {
			if (document.fullscreenElement) {
				await document.exitFullscreen();
			} else {
				await modal.requestFullscreen();
			}
		} catch {
			flashClipboard('Fullscreen unavailable');
		}
	}

	function handleFullscreenChange() {
		fullscreen = document.fullscreenElement === modal;
	}

	function handlePaste(event: ClipboardEvent) {
		if (!rfb || document.fullscreenElement !== modal && !modal.contains(event.target as Node)) return;
		const text = event.clipboardData?.getData('text/plain');
		if (!text) return;
		event.preventDefault();
		clipboardText = text;
		rfb.clipboardPasteFrom(text);
		flashClipboard('Sent to remote');
	}

	function togglePanel(next: 'clipboard' | 'settings') {
		panel = panel === next ? 'none' : next;
	}

	function applyScale() {
		if (rfb) rfb.scaleViewport = scaleViewport;
	}

	function applyViewOnly() {
		if (rfb) rfb.viewOnly = viewOnly;
	}

	function submitCredentials(event: SubmitEvent) {
		event.preventDefault();
		if (!rfb) return;
		const credentials: { username?: string; password?: string } = {};
		if (needUsername) credentials.username = username;
		if (needPassword) credentials.password = password;
		rfb.sendCredentials(credentials);
		needUsername = false;
		needPassword = false;
		password = '';
		status = 'authenticating';
	}

	onMount(() => {
		void (async () => {
			try {
				const { default: RFBClient } = await import('@novnc/novnc');
				if (disposed) return;

				const ws = new WebSocket(vncUrl());
				ws.binaryType = 'arraybuffer';
				socket = ws;
				const client = new RFBClient(container, ws);
				rfb = client;
				client.background = '#000000';
				client.scaleViewport = scaleViewport;
				client.resizeSession = false;
				client.viewOnly = viewOnly;
				client.focusOnClick = true;

				client.addEventListener('clipboard', (event) => {
					if (disposed) return;
					const text = (event as CustomEvent<{ text?: string }>).detail?.text;
					if (typeof text === 'string' && text.length > 0) {
						clipboardText = text;
						if (navigator.clipboard) navigator.clipboard.writeText(text).catch(() => {});
						flashClipboard('Copied from remote');
					}
				});

				client.addEventListener('connect', () => {
					if (disposed) return;
					status = 'connected';
					error = '';
					needUsername = false;
					needPassword = false;
					client.focus();
				});

				client.addEventListener('credentialsrequired', (event) => {
					if (disposed) return;
					const detail = (event as CustomEvent<{ types?: string[] }>).detail;
					const types = detail?.types ?? ['password'];
					status = 'authentication required';
					needUsername = types.includes('username');
					needPassword = types.includes('password');
					error = '';
				});

				client.addEventListener('securityfailure', (event) => {
					if (disposed) return;
					const detail = (event as CustomEvent<{ status?: string }>).detail;
					status = 'error';
					error = detail?.status
						? `VNC authentication failed (${detail.status})`
						: 'VNC authentication failed';
				});

				ws.addEventListener('close', (event) => {
					if (disposed) return;
					rfb = undefined;
					socket = undefined;
					if (!error) {
						const reason = event.reason ? `: ${event.reason}` : '';
						error = `Connection closed (code ${event.code}${reason})`;
						status = event.code === 1000 ? 'disconnected' : 'error';
					}
				});

				client.addEventListener('disconnect', (event) => {
					if (disposed) return;
					const clean = (event as CustomEvent<{ clean?: boolean }>).detail?.clean;
					if (!error) status = clean ? 'disconnected' : 'connection lost';
				});
			} catch (err) {
				if (disposed) return;
				status = 'error';
				error = err instanceof Error ? err.message : 'Failed to initialize VNC client';
			}
		})();

		window.addEventListener('paste', handlePaste);
		document.addEventListener('fullscreenchange', handleFullscreenChange);

		return () => {
			disposed = true;
			if (clipboardTimer) clearTimeout(clipboardTimer);
			window.removeEventListener('paste', handlePaste);
			document.removeEventListener('fullscreenchange', handleFullscreenChange);
			if (document.fullscreenElement === modal) {
				document.exitFullscreen().catch(() => {});
			}
			if (socket && socket.readyState === WebSocket.OPEN) {
				rfb?.disconnect();
			}
			rfb = undefined;
			socket?.close();
			socket = undefined;
		};
	});
</script>

<div class="modal-overlay" role="dialog" aria-modal="true" aria-label={`VNC for ${agentName}`}>
	<div class="modal vnc-modal" bind:this={modal}>
		<header class="modal-header">
			<div class="modal-title">
				<strong>{agentName}</strong>
				<span class="muted small">VNC · {status}</span>
			</div>
			<div class="inline-actions">
				{#if clipboardStatus}
					<span class="muted small">{clipboardStatus}</span>
				{/if}
				{#if error}
					<span class="error small">{error}</span>
				{/if}
				<button class="btn btn-secondary btn-sm" onclick={onclose}>Close</button>
			</div>
		</header>
		{#if needUsername || needPassword}
			<form class="vnc-auth" onsubmit={submitCredentials}>
				{#if needUsername}
					<label>
						Username
						<input
							type="text"
							bind:value={username}
							autocomplete="username"
							required
						/>
					</label>
				{/if}
				{#if needPassword}
					<label>
						{needUsername ? 'Password' : 'VNC password'}
						<input type="password" bind:value={password} autocomplete="off" required />
					</label>
				{/if}
				{#if needUsername}
					<p class="muted small vnc-auth-hint">
						macOS Screen Sharing expects your macOS account username and password.
					</p>
				{/if}
				<button type="submit">Connect</button>
			</form>
		{/if}
		<div class="modal-body vnc-stage">
			{#if sidebarOpen}
				<aside class="vnc-sidebar" aria-label="VNC controls">
					<button
						type="button"
						class="vnc-side-btn"
						title="Hide VNC sidebar"
						onclick={() => {
							sidebarOpen = false;
							panel = 'none';
						}}
					>
						<ChevronLeft size={17} />
					</button>
					<span class="vnc-side-sep"></span>
					<button
						type="button"
						class={{ 'vnc-side-btn': true, active: panel === 'clipboard' }}
						title="Clipboard"
						onclick={() => togglePanel('clipboard')}
					>
						<Clipboard size={17} />
					</button>
					<button
						type="button"
						class="vnc-side-btn"
						title={fullscreen ? 'Exit fullscreen' : 'Fullscreen'}
						onclick={toggleFullscreen}
					>
						{#if fullscreen}
							<Minimize size={17} />
						{:else}
							<Maximize size={17} />
						{/if}
					</button>
					<button
						type="button"
						class={{ 'vnc-side-btn': true, active: panel === 'settings' }}
						title="VNC settings"
						onclick={() => togglePanel('settings')}
					>
						<Settings size={17} />
					</button>
				</aside>
			{:else}
				<button
					type="button"
					class="vnc-side-open"
					title="Show VNC sidebar"
					onclick={() => (sidebarOpen = true)}
				>
					<ChevronRight size={17} />
				</button>
			{/if}

			{#if sidebarOpen && panel === 'clipboard'}
				<div class="vnc-panel">
					<div class="vnc-panel-head">
						<Clipboard size={14} />
						<span>Clipboard</span>
					</div>
					<p class="muted small">Edit clipboard content below to send it to the remote session.</p>
					<textarea
						class="vnc-clipboard-text"
						rows="5"
						placeholder="Clipboard content…"
						bind:value={clipboardText}
						oninput={sendClipboardText}
					></textarea>
					<button type="button" class="btn btn-secondary btn-sm" onclick={pasteClipboard}>
						Read browser clipboard
					</button>
				</div>
			{/if}

			{#if sidebarOpen && panel === 'settings'}
				<div class="vnc-panel">
					<div class="vnc-panel-head">
						<Settings size={14} />
						<span>Settings</span>
					</div>
					<label class="vnc-toggle">
						<input type="checkbox" bind:checked={scaleViewport} onchange={applyScale} />
						Scale viewport to window
					</label>
					<label class="vnc-toggle">
						<input type="checkbox" bind:checked={viewOnly} onchange={applyViewOnly} />
						View only
					</label>
				</div>
			{/if}

			<div class="vnc-canvas vnc-body" bind:this={container}></div>
		</div>
	</div>
</div>
