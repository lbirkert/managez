<script lang="ts">
	import { onDestroy, onMount } from 'svelte';
	import { PUBLIC_API_URL } from '$app/env/public';
	import '@xterm/xterm/css/xterm.css';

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

	let term: import('@xterm/xterm').Terminal | undefined;
	let fitAddon: import('@xterm/addon-fit').FitAddon | undefined;
	let socket: WebSocket | undefined;
	let resizeObserver: ResizeObserver | undefined;
	let disposed = false;

	function terminalUrl(cols: number, rows: number) {
		const base = PUBLIC_API_URL || window.location.origin;
		const url = new URL(base, window.location.origin);
		url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
		url.pathname = `/api/projects/${projectId}/agents/${agentId}/terminal`;
		url.search = new URLSearchParams({ cols: String(cols), rows: String(rows) }).toString();
		return url.toString();
	}

	function handleWindowResize() {
		if (!fitAddon) return;
		try {
			fitAddon.fit();
		} catch {
			// ignore transient layout errors while the modal is closing
		}
	}

	onMount(() => {
		void (async () => {
			try {
				const [{ Terminal }, { FitAddon }] = await Promise.all([
					import('@xterm/xterm'),
					import('@xterm/addon-fit')
				]);
				if (disposed) return;

				term = new Terminal({
					cursorBlink: true,
					fontFamily: 'ui-monospace, SFMono-Regular, Menlo, Consolas, monospace',
					fontSize: 13,
					theme: {
						background: '#000000',
						foreground: '#f7f7f7',
						cursor: '#ffffff',
						cursorAccent: '#000000',
						selectionBackground: 'rgba(255, 255, 255, 0.25)'
					}
				});
				fitAddon = new FitAddon();
				term.loadAddon(fitAddon);
				term.open(container);
				fitAddon.fit();

				let ended = false;
				const markEnded = (message: string) => {
					if (ended) return;
					ended = true;
					term?.writeln(`\r\n\x1b[90m${message}\x1b[0m`);
				};

				const ws = new WebSocket(terminalUrl(term.cols, term.rows));
				socket = ws;

				ws.onopen = () => {
					status = 'connected';
					handleWindowResize();
					term?.focus();
				};

				ws.onmessage = (event) => {
					if (typeof event.data !== 'string') return;
					try {
						const message = JSON.parse(event.data);
						if (message.type === 'output') {
							const binary = atob(message.data);
							const bytes = new Uint8Array(binary.length);
							for (let i = 0; i < binary.length; i += 1) {
								bytes[i] = binary.charCodeAt(i);
							}
							term?.write(bytes);
						} else if (message.type === 'closed') {
							status = 'closed';
							if (message.reason) markEnded(`[${message.reason}]`);
							markEnded('[terminal session closed]');
							ws.close();
						} else if (message.type === 'error') {
							status = 'error';
							error = message.message;
							markEnded(`[${message.message}]`);
						}
					} catch {
						// ignore malformed frames
					}
				};

				ws.onerror = () => {
					if (!error) error = 'Terminal connection failed';
				};

				ws.onclose = () => {
					if (status === 'connected') status = 'closed';
					markEnded('[connection ended]');
				};

				term.onData((data) => {
					if (ws.readyState === WebSocket.OPEN) {
						ws.send(JSON.stringify({ type: 'input', data }));
					}
				});

				term.onResize(({ cols, rows }) => {
					if (ws.readyState === WebSocket.OPEN) {
						ws.send(JSON.stringify({ type: 'resize', cols, rows }));
					}
				});

				resizeObserver = new ResizeObserver(() => handleWindowResize());
				resizeObserver.observe(container);
				window.addEventListener('resize', handleWindowResize);
			} catch (err) {
				error = err instanceof Error ? err.message : 'Failed to initialize terminal';
				status = 'error';
			}
		})();
	});

	onDestroy(() => {
		disposed = true;
		resizeObserver?.disconnect();
		window.removeEventListener('resize', handleWindowResize);
		if (socket) {
			if (socket.readyState === WebSocket.OPEN) {
				socket.send(JSON.stringify({ type: 'close' }));
			}
			socket.close();
		}
		term?.dispose();
	});
</script>

<div class="modal-overlay" role="dialog" aria-modal="true" aria-label={`Terminal for ${agentName}`}>
	<div class="modal">
		<header class="modal-header">
			<div class="modal-title">
				<strong>{agentName}</strong>
				<span class="muted small">terminal · {status}</span>
			</div>
			<div class="inline-actions">
				{#if error}
					<span class="error small">{error}</span>
				{/if}
				<button class="btn btn-secondary btn-sm" onclick={onclose}>Close</button>
			</div>
		</header>
		<div class="modal-body" bind:this={container}></div>
	</div>
</div>
