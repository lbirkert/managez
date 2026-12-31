<script lang="ts">
	import Avatar from '#lib/Avatar.svelte';
	import { api, responseError } from '#lib/state.svelte.js';

	type Props = {
		kind: 'user' | 'project' | 'agent' | 'resource';
		ownerId: string;
		name: string;
		url?: string | null;
		onchange?: (url: string) => void;
		disabled?: boolean;
	};

	let { kind, ownerId, name, url, onchange, disabled = false }: Props = $props();

	let overrideUrl = $state<string | null>(null);
	let busy = $state<'upload' | 'regenerate' | 'reset' | null>(null);
	let error = $state('');
	let fileInput: HTMLInputElement | undefined;

	const displayUrl = $derived(overrideUrl ?? url ?? '');

	$effect(() => {
		url;
		overrideUrl = null;
	});

	async function send(action: 'upload' | 'regenerate' | 'reset', path: string, init: RequestInit) {
		busy = action;
		error = '';
		try {
			const res = await api(path, init);
			if (!res.ok) {
				error = await responseError(res, 'Could not update avatar');
				return;
			}
			const payload = (await res.json()) as { avatar_url: string };
			overrideUrl = payload.avatar_url;
			onchange?.(payload.avatar_url);
		} catch {
			error = 'API unreachable';
		} finally {
			busy = null;
		}
	}

	function regenerate() {
		return send('regenerate', `/api/avatars/${kind}/${ownerId}/regenerate`, { method: 'POST' });
	}

	function reset() {
		return send('reset', `/api/avatars/${kind}/${ownerId}`, { method: 'DELETE' });
	}

	function handleFile(event: Event) {
		const input = event.currentTarget as HTMLInputElement;
		const file = input.files?.[0];
		input.value = '';
		if (!file) return;
		if (file.size > 1_500_000) {
			error = 'Avatar image must be smaller than 1.5 MB';
			return;
		}
		const reader = new FileReader();
		reader.onload = () => {
			const data = typeof reader.result === 'string' ? reader.result : '';
			if (!data) {
				error = 'Could not read image';
				return;
			}
			void send('upload', `/api/avatars/${kind}/${ownerId}/upload`, {
				method: 'POST',
				body: JSON.stringify({ data, mime: file.type || undefined })
			});
		};
		reader.onerror = () => {
			error = 'Could not read image';
		};
		reader.readAsDataURL(file);
	}

	const label = $derived(kind === 'user' ? 'avatar' : kind === 'project' ? 'project icon' : 'machine avatar');
</script>

<div class="avatar-controls">
	<Avatar name={name} url={displayUrl} size={64} />
	<div class="avatar-control-actions">
		<div class="avatar-control-buttons">
			<button
				type="button"
				class="secondary small"
				disabled={disabled || busy !== null}
				onclick={() => fileInput?.click()}
			>
				{busy === 'upload' ? 'Uploading…' : 'Upload image'}
			</button>
			<button
				type="button"
				class="secondary small"
				disabled={disabled || busy !== null}
				onclick={regenerate}
			>
				{busy === 'regenerate' ? 'Regenerating…' : 'Regenerate'}
			</button>
			<button
				type="button"
				class="secondary small"
				disabled={disabled || busy !== null}
				onclick={reset}
			>
				{busy === 'reset' ? 'Resetting…' : 'Reset'}
			</button>
		</div>
		<input
			bind:this={fileInput}
			class="avatar-file-input"
			type="file"
			accept="image/png,image/jpeg,image/webp,image/gif"
			onchange={handleFile}
		/>
		<p class="hint small">PNG, JPEG, WebP or GIF up to 1.5 MB. Upload, regenerate a random icon, or reset the {label}.</p>
		{#if error}
			<p class="error small" role="alert">{error}</p>
		{/if}
	</div>
</div>
