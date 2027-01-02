<script lang="ts">
	import Popup from '#lib/Popup.svelte';
	import { api, resolveAssetUrl, responseError } from '#lib/state.svelte.js';

	type Props = {
		name: string;
		url?: string | null;
		size?: number;
		kind?: 'user' | 'project' | 'agent' | 'resource';
		ownerId?: string;
		onchange?: (url: string) => void;
		disabled?: boolean;
	};

	let {
		name,
		url,
		size = 32,
		kind,
		ownerId,
		onchange,
		disabled = false
	}: Props = $props();

	let failed = $state(false);
	let popupOpen = $state(false);
	let overrideUrl = $state<string | null>(null);
	let busy = $state<'upload' | 'regenerate' | 'reset' | null>(null);
	let error = $state('');
	let fileInput: HTMLInputElement | undefined;

	const editable = $derived(Boolean(kind && ownerId && !disabled));
	const displayUrl = $derived(overrideUrl ?? url ?? '');
	const resolvedUrl = $derived(resolveAssetUrl(displayUrl));

	const initials = $derived.by(() => {
		const parts = name.trim().split(/\s+/).filter(Boolean);
		if (parts.length === 0) return '?';
		return parts
			.slice(0, 2)
			.map((part) => part[0]?.toUpperCase() ?? '')
			.join('');
	});

	const hue = $derived.by(() => {
		let hash = 0;
		for (const char of name) {
			hash = (hash * 31 + char.codePointAt(0)!) >>> 0;
		}
		return hash % 360;
	});

	$effect(() => {
		resolvedUrl;
		failed = false;
	});

	$effect(() => {
		url;
		overrideUrl = null;
	});

	function openPopup() {
		if (!editable) return;
		error = '';
		popupOpen = true;
	}

	async function send(action: 'upload' | 'regenerate' | 'reset', path: string, init: RequestInit) {
		if (!kind || !ownerId) return;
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
		if (!kind || !ownerId) return;
		return send('regenerate', `/api/avatars/${kind}/${ownerId}/regenerate`, { method: 'POST' });
	}

	function reset() {
		if (!kind || !ownerId) return;
		return send('reset', `/api/avatars/${kind}/${ownerId}`, { method: 'DELETE' });
	}

	function handleFile(event: Event) {
		if (!kind || !ownerId) return;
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
</script>

{#if editable}
	<button
		type="button"
		class="avatar-trigger"
		aria-label={`Edit ${name} avatar`}
		title="Edit avatar"
		onclick={openPopup}
	>
		<span
			class="entity-avatar"
			style={`--avatar-size: ${size}px; --avatar-hue: ${hue}`}
			aria-hidden="true"
		>
			{#if resolvedUrl && !failed}
				<img
					src={resolvedUrl}
					alt=""
					loading="lazy"
					referrerpolicy="no-referrer"
					onerror={() => (failed = true)}
				/>
			{:else}
				<span class="entity-avatar-initials">{initials}</span>
			{/if}
		</span>
	</button>
{:else}
	<span
		class="entity-avatar"
		style={`--avatar-size: ${size}px; --avatar-hue: ${hue}`}
		title={name}
		aria-hidden="true"
	>
		{#if resolvedUrl && !failed}
			<img
				src={resolvedUrl}
				alt=""
				loading="lazy"
				referrerpolicy="no-referrer"
				onerror={() => (failed = true)}
			/>
		{:else}
			<span class="entity-avatar-initials">{initials}</span>
		{/if}
	</span>
{/if}

<Popup
	open={popupOpen}
	title="Avatar"
	size="sm"
	onclose={() => {
		popupOpen = false;
		error = '';
	}}
>
	<div class="avatar-popup">
		<span
			class="entity-avatar avatar-popup-preview"
			style={`--avatar-size: 128px; --avatar-hue: ${hue}`}
			aria-hidden="true"
		>
			{#if resolvedUrl && !failed}
				<img
					src={resolvedUrl}
					alt=""
					referrerpolicy="no-referrer"
					onerror={() => (failed = true)}
				/>
			{:else}
				<span class="entity-avatar-initials">{initials}</span>
			{/if}
		</span>
		<div class="avatar-popup-actions">
			<button
				type="button"
				class="secondary small-btn"
				disabled={disabled || busy !== null}
				onclick={() => fileInput?.click()}
			>
				{busy === 'upload' ? 'Uploading…' : 'Upload'}
			</button>
			<button
				type="button"
				class="secondary small-btn"
				disabled={disabled || busy !== null}
				onclick={regenerate}
			>
				{busy === 'regenerate' ? 'Regenerating…' : 'Regenerate'}
			</button>
			<button
				type="button"
				class="secondary small-btn"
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
		{#if error}
			<p class="error small" role="alert">{error}</p>
		{/if}
	</div>
</Popup>
