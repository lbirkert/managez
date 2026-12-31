<script lang="ts">
	import {
		api,
		formatBytes,
		formatDuration,
		resourceHref,
		responseError,
		usagePercent,
		type VirtualResource
	} from '#lib/state.svelte.js';

	type Props = {
		projectId: string;
		agentId: string;
		resources: VirtualResource[];
		canControl: boolean;
		online?: boolean;
		onchange?: () => void | Promise<void>;
	};

	let { projectId, agentId, resources, canControl, online = true, onchange }: Props = $props();

	let busyKey = $state<string | null>(null);
	let message = $state('');
	let error = $state('');

	function stateClass(state: string) {
		if (state === 'running') return 'badge badge-online';
		if (state === 'stopped') return 'badge badge-offline';
		if (state === 'paused') return 'badge badge-paused';
		return 'badge';
	}

	async function runAction(resource: VirtualResource, action: 'start' | 'stop' | 'restart') {
		const key = `${resource.id}:${action}`;
		busyKey = key;
		message = '';
		error = '';
		try {
			const res = await api(
				`/api/projects/${projectId}/agents/${agentId}/resources/${encodeURIComponent(resource.id)}/actions`,
				{ method: 'POST', body: JSON.stringify({ action }) }
			);
			if (!res.ok) {
				error = await responseError(res, `Could not ${action} ${resource.name}`);
				return;
			}
			message = `${action.charAt(0).toUpperCase() + action.slice(1)} requested for ${resource.name}.`;
			if (onchange) await onchange();
		} catch {
			error = 'API unreachable';
		} finally {
			busyKey = null;
		}
	}

	const label = (action: string) => action.charAt(0).toUpperCase() + action.slice(1);
</script>

{#if resources.length > 0}
	<div class="virtual-resources">
		{#if error}
			<p class="error small">{error}</p>
		{/if}
		{#if message}
			<p class="ok small">{message}</p>
		{/if}
		{#each resources as resource (resource.id)}
			<div class="virtual-resource-row" id={`resource-${resource.id}`}>
				<div class="virtual-resource-main">
					<div class="virtual-resource-title">
						<span class="badge">{resource.kind}</span>
						<a class="virtual-resource-link" href={resourceHref(projectId, agentId, resource.id)}>
							<strong>{resource.name}</strong>
						</a>
						<span class={stateClass(resource.state)}>{resource.state}</span>
						{#if resource.node}
							<span class="muted small">{resource.node}</span>
						{/if}
					</div>
					<div class="virtual-resource-meta muted small">
						{#if resource.cpu_percent != null}
							<span>CPU {resource.cpu_percent.toFixed(1)}%</span>
						{/if}
						{#if resource.memory_used_bytes != null || resource.memory_total_bytes != null}
							<span>
								Mem {formatBytes(resource.memory_used_bytes)} / {formatBytes(
									resource.memory_total_bytes
								)}
							</span>
						{/if}
						{#if resource.disk_used_bytes != null || resource.disk_total_bytes != null}
							<span>
								Disk {formatBytes(resource.disk_used_bytes)} / {formatBytes(
									resource.disk_total_bytes
								)}
							</span>
						{/if}
						{#if resource.uptime_seconds != null}
							<span>Up {formatDuration(resource.uptime_seconds)}</span>
						{/if}
						{#if resource.image}
							<span>{resource.image}</span>
						{/if}
					</div>
					{#if resource.memory_total_bytes}
						<div class="metric virtual-resource-metric">
							<div class="metric-label">
								<span>Memory</span>
								<span>
									{resource.memory_used_bytes != null
										? formatBytes(resource.memory_used_bytes)
										: '—'} / {formatBytes(resource.memory_total_bytes)}
								</span>
							</div>
							<div class="bar">
								<span
									style={`width: ${usagePercent(
										resource.memory_used_bytes,
										resource.memory_total_bytes
									)}%`}
								></span>
							</div>
						</div>
					{/if}
				</div>
				{#if canControl}
					<div class="resource-actions">
						<button
							type="button"
							class="secondary small-btn"
							disabled={!online || resource.state === 'running' || busyKey != null}
							title={online ? 'Start' : 'Agent is offline'}
							onclick={() => runAction(resource, 'start')}
						>
							{busyKey === `${resource.id}:start` ? 'Starting…' : 'Start'}
						</button>
						<button
							type="button"
							class="secondary small-btn"
							disabled={!online || resource.state === 'stopped' || busyKey != null}
							title={online ? 'Stop' : 'Agent is offline'}
							onclick={() => runAction(resource, 'stop')}
						>
							{busyKey === `${resource.id}:stop` ? 'Stopping…' : 'Stop'}
						</button>
						<button
							type="button"
							class="secondary small-btn"
							disabled={!online || resource.state === 'stopped' || busyKey != null}
							title={online ? 'Restart' : 'Agent is offline'}
							onclick={() => runAction(resource, 'restart')}
						>
							{busyKey === `${resource.id}:restart` ? 'Restarting…' : 'Restart'}
						</button>
					</div>
				{/if}
			</div>
		{/each}
	</div>
{/if}
