<script lang="ts">
	import { PUBLIC_API_URL } from '$app/env/public';

	type Props = {
		projectId: string;
		agentId: string;
		agentName?: string;
		resourceId?: string;
	};

	let { projectId, agentId, agentName = 'machine', resourceId = '' }: Props = $props();

	function frameSrc() {
		const origin = typeof window !== 'undefined' ? window.location.origin : 'http://localhost';
		const base = PUBLIC_API_URL || origin;
		const url = new URL(base, origin);
		url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
		url.pathname = resourceId
			? `/api/projects/${projectId}/agents/${agentId}/resources/${encodeURIComponent(resourceId)}/vnc`
			: `/api/projects/${projectId}/agents/${agentId}/vnc`;
		url.search = '';
		url.hash = '';
		const params = new URLSearchParams({
			autoconnect: '1',
			resize: 'scale',
			path: url.toString()
		});
		return `/novnc/vnc.html?${params.toString()}`;
	}
</script>

<iframe
	class="vnc-frame"
	src={frameSrc()}
	title={`VNC for ${agentName}`}
	allow="clipboard-read; clipboard-write; fullscreen"
	allowfullscreen
></iframe>
