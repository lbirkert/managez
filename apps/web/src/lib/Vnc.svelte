<script lang="ts">
	import { onMount } from 'svelte';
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
	let status = $state('connecting');
	let error = $state('');
	let needPassword = $state(false);
	let password = $state('');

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

	function sendPassword(event: SubmitEvent) {
		event.preventDefault();
		if (!rfb) return;
		rfb.sendCredentials({ password });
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
				client.scaleViewport = true;
				client.resizeSession = false;
				client.focusOnClick = true;

				client.addEventListener('connect', () => {
					if (disposed) return;
					status = 'connected';
					error = '';
					needPassword = false;
					client.focus();
				});

				client.addEventListener('credentialsrequired', () => {
					if (disposed) return;
					status = 'authentication required';
					needPassword = true;
					error = '';
				});

				client.addEventListener('securityfailure', (event) => {
					const detail = (event as CustomEvent<{ status?: string }>).detail;
					status = 'error';
					error = detail?.status
						? `VNC authentication failed (${detail.status})`
						: 'VNC authentication failed';
				});

				ws.addEventListener('close', (event) => {
					if (disposed) return;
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

		return () => {
			disposed = true;
			rfb?.disconnect();
			rfb = undefined;
			socket?.close();
			socket = undefined;
		};
	});
</script>

<div class="modal-overlay" role="dialog" aria-modal="true" aria-label={`VNC for ${agentName}`}>
	<div class="modal">
		<header class="modal-header">
			<div class="modal-title">
				<strong>{agentName}</strong>
				<span class="muted small">VNC · {status}</span>
			</div>
			<div class="inline-actions">
				{#if error}
					<span class="error small">{error}</span>
				{/if}
				<button class="btn btn-secondary btn-sm" onclick={onclose}>Close</button>
			</div>
		</header>
		{#if needPassword}
			<form class="vnc-auth" onsubmit={sendPassword}>
				<label>
					VNC password
					<input type="password" bind:value={password} autocomplete="off" />
				</label>
				<button type="submit">Connect</button>
			</form>
		{/if}
		<div class="modal-body vnc-body" bind:this={container}></div>
	</div>
</div>
