<script lang="ts">
	import { api, responseError } from '#lib/state.svelte.js';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import FileEditor from '#lib/FileEditor.svelte';
	import { savedClipboard } from '#lib/fileClipboard.svelte.js';
	import {
		ArrowUp,
		ClipboardPaste,
		Copy,
		File,
		FilePlus,
		Folder,
		FolderPlus,
		Scissors,
		Trash2
	} from '@lucide/svelte';

	type Props = {
		projectId: string;
		agentId: string;
		resourceId?: string;
		canWrite?: boolean;
	};

	type FileEntry = {
		name: string;
		path: string;
		is_dir: boolean;
		size: number;
		modified?: number | null;
	};

	type Editing = {
		path: string;
		name: string;
		content: string;
		original: string;
	};

	let { projectId, agentId, resourceId = '', canWrite = false }: Props = $props();

	const base = $derived(`/api/projects/${projectId}/agents/${agentId}/files`);
	let currentPath = $state('/');
	let pathDraft = $state('/');
	let entries = $state<FileEntry[]>([]);
	let loading = $state(false);
	let busy = $state(false);
	let error = $state('');
	let notice = $state('');
	let editing = $state<Editing | null>(null);
	let saving = $state(false);
	let newItem = $state<'file' | 'directory' | null>(null);
	let newName = $state('');
	let clipboard = $derived(savedClipboard.value);

	const sortedEntries = $derived(
		[...entries].sort((left, right) => {
			if (left.is_dir !== right.is_dir) return left.is_dir ? -1 : 1;
			return left.name.localeCompare(right.name);
		})
	);
	const parentPath = $derived.by(() => {
		const trimmed = currentPath.replace(/\/+$/, '');
		if (!trimmed) return '/';
		const index = trimmed.lastIndexOf('/');
		return index <= 0 ? '/' : trimmed.slice(0, index);
	});

	function resourceParam() {
		return resourceId ? `resource_id=${encodeURIComponent(resourceId)}` : '';
	}

	function parentOf(path: string) {
		const index = path.lastIndexOf('/');
		return index <= 0 ? '/' : path.slice(0, index);
	}

	function joinPath(dir: string, name: string) {
		const baseDir = dir === '/' ? '' : dir.replace(/\/+$/, '');
		return `${baseDir}/${name}`;
	}

	function formatEntrySize(entry: FileEntry) {
		if (entry.is_dir) return 'dir';
		const size = entry.size;
		if (size < 1024) return `${size} B`;
		if (size < 1024 * 1024) return `${(size / 1024).toFixed(1)} KB`;
		return `${(size / 1024 / 1024).toFixed(1)} MB`;
	}

	function formatModified(value?: number | null) {
		if (!value) return '';
		const millis = value > 10_000_000_000 ? value : value * 1000;
		return new Date(millis).toLocaleString();
	}

	function bytesToBase64(bytes: Uint8Array) {
		let binary = '';
		const chunk = 0x8000;
		for (let index = 0; index < bytes.length; index += chunk) {
			binary += String.fromCharCode(...bytes.subarray(index, index + chunk));
		}
		return btoa(binary);
	}

	function base64ToBytes(value: string) {
		const binary = atob(value);
		const bytes = new Uint8Array(binary.length);
		for (let index = 0; index < binary.length; index += 1) {
			bytes[index] = binary.charCodeAt(index);
		}
		return bytes;
	}

	async function load(path = currentPath, silent = false) {
		if (!silent) loading = true;
		error = '';
		const query = resourceParam();
		try {
			const res = await api(
				`${base}?path=${encodeURIComponent(path)}${query ? `&${query}` : ''}`
			);
			if (!res.ok) {
				error = await responseError(res, 'Could not list files');
				return;
			}
			const payload = (await res.json()) as { entries?: FileEntry[] };
			currentPath = path || '/';
			pathDraft = currentPath;
			entries = payload.entries ?? [];
		} catch {
			error = 'API unreachable';
		} finally {
			loading = false;
		}
	}

	function goTo(path: string) {
		editing = null;
		newItem = null;
		notice = '';
		void load(path.trim() || '/');
	}

	async function openEntry(entry: FileEntry) {
		if (entry.is_dir) {
			goTo(entry.path);
			return;
		}
		await openFile(entry.path, entry.name);
	}

	async function openFile(path: string, name: string) {
		loading = true;
		error = '';
		notice = '';
		const query = resourceParam();
		try {
			const res = await api(
				`${base}/read?path=${encodeURIComponent(path)}${query ? `&${query}` : ''}`
			);
			if (!res.ok) {
				error = await responseError(res, 'Could not read file');
				return;
			}
			const payload = (await res.json()) as { content?: string };
			const content = new TextDecoder('utf-8', { fatal: false }).decode(
				base64ToBytes(payload.content ?? '')
			);
			editing = { path, name, content, original: content };
		} catch {
			error = 'API unreachable';
		} finally {
			loading = false;
		}
	}

	async function saveFile() {
		if (!editing || !canWrite || saving) return;
		saving = true;
		error = '';
		notice = '';
		try {
			const encoded = bytesToBase64(new TextEncoder().encode(editing.content));
			const res = await api(`${base}/write`, {
				method: 'PUT',
				body: JSON.stringify({
					path: editing.path,
					content: encoded,
					resource_id: resourceId || undefined
				})
			});
			if (!res.ok) {
				error = await responseError(res, 'Could not save file');
				return;
			}
			editing.original = editing.content;
			notice = `Saved ${editing.name}`;
			await load(currentPath, true);
		} catch {
			error = 'API unreachable';
		} finally {
			saving = false;
		}
	}

	async function submitNewItem(event: SubmitEvent) {
		event.preventDefault();
		if (!canWrite || !newItem || busy) return;
		const name = newName.trim();
		if (!name || name === '.' || name === '..' || name.includes('/')) {
			error = 'Enter a valid name without slashes.';
			return;
		}
		busy = true;
		error = '';
		notice = '';
		const wantsDirectory = newItem === 'directory';
		const path = joinPath(currentPath, name);
		try {
			const res = await api(`${base}/create`, {
				method: 'POST',
				body: JSON.stringify({
					path,
					directory: wantsDirectory,
					resource_id: resourceId || undefined
				})
			});
			if (!res.ok) {
				error = await responseError(res, 'Could not create item');
				return;
			}
			newItem = null;
			newName = '';
			await load(currentPath, true);
			if (!wantsDirectory) {
				await openFile(path, name);
			}
		} catch {
			error = 'API unreachable';
		} finally {
			busy = false;
		}
	}

	async function deleteEntry(entry: FileEntry) {
		if (!canWrite || busy) return;
		const confirmed = await confirmAction({
			title: entry.is_dir ? 'Delete directory' : 'Delete file',
			message: `Delete "${entry.path}"? This cannot be undone.`,
			confirmLabel: 'Delete',
			danger: true
		});
		if (!confirmed) return;
		busy = true;
		error = '';
		notice = '';
		try {
			const res = await api(`${base}/delete`, {
				method: 'POST',
				body: JSON.stringify({ path: entry.path, resource_id: resourceId || undefined })
			});
			if (!res.ok) {
				error = await responseError(res, 'Could not delete item');
				return;
			}
			if (editing?.path === entry.path) editing = null;
			await load(currentPath, true);
		} catch {
			error = 'API unreachable';
		} finally {
			busy = false;
		}
	}

	function stageClipboard(entry: FileEntry, copy: boolean) {
		savedClipboard.value = { path: entry.path, name: entry.name, copy };
		notice = `${entry.name} ready to ${copy ? 'copy' : 'move'} — open a folder and paste.`;
	}

	async function pasteClipboard() {
		if (!canWrite || !clipboard || busy) return;
		const toPath = joinPath(currentPath, clipboard.name);
		if (toPath === clipboard.path) {
			error = 'Source and destination are the same.';
			return;
		}
		busy = true;
		error = '';
		notice = '';
		try {
			const res = await api(`${base}/transfer`, {
				method: 'POST',
				body: JSON.stringify({
					from_path: clipboard.path,
					to_path: toPath,
					copy: clipboard.copy,
					resource_id: resourceId || undefined
				})
			});
			if (!res.ok) {
				error = await responseError(res, 'Could not paste item');
				return;
			}
			if (!clipboard.copy) {
				if (editing?.path === clipboard.path) editing = null;
				savedClipboard.value = null;
			}
			notice = `${clipboard.copy ? 'Copied' : 'Moved'} to ${toPath}`;
			await load(currentPath, true);
		} catch {
			error = 'API unreachable';
		} finally {
			busy = false;
		}
	}

	function copyCurrentPath() {
		void navigator.clipboard?.writeText(currentPath);
		notice = 'Path copied to clipboard.';
	}
</script>

<div class="file-browser">
	<div class="file-toolbar">
		<button
			type="button"
			class="secondary small-btn"
			disabled={currentPath === '/' || loading}
			title="Parent folder"
			onclick={() => goTo(parentPath)}
		>
			<ArrowUp size={13} strokeWidth={2} aria-hidden="true" />
		</button>
		<input
			class="file-path-input"
			type="text"
			aria-label="Path"
			bind:value={pathDraft}
			onkeydown={(event) => {
				if (event.key === 'Enter') {
					event.preventDefault();
					goTo(pathDraft);
				}
			}}
		/>
		<button type="button" class="secondary small-btn" disabled={loading} onclick={() => goTo(pathDraft)}>
			Go
		</button>
		{#if canWrite}
			<button
				type="button"
				class="secondary small-btn"
				disabled={busy}
				onclick={() => {
					newItem = 'file';
					newName = '';
					error = '';
				}}
			>
				<FilePlus size={13} strokeWidth={2} aria-hidden="true" />
				New file
			</button>
			<button
				type="button"
				class="secondary small-btn"
				disabled={busy}
				onclick={() => {
					newItem = 'directory';
					newName = '';
					error = '';
				}}
			>
				<FolderPlus size={13} strokeWidth={2} aria-hidden="true" />
				New folder
			</button>
			<button
				type="button"
				class="secondary small-btn"
				disabled={!clipboard || busy}
				title={clipboard ? `Paste ${clipboard.name}` : 'Copy or cut a file first'}
				onclick={() => void pasteClipboard()}
			>
				<ClipboardPaste size={13} strokeWidth={2} aria-hidden="true" />
				Paste
			</button>
		{/if}
		<button type="button" class="secondary small-btn" onclick={copyCurrentPath}>Copy path</button>
	</div>

	{#if newItem}
		<form class="file-new-form" onsubmit={submitNewItem}>
			<span class="muted small">{newItem === 'directory' ? 'New folder in' : 'New file in'} {currentPath}</span>
			<input
				type="text"
				placeholder="Name"
				aria-label="Name"
				bind:value={newName}
			/>
			<button type="submit" class="small-btn" disabled={busy}>
				{newItem === 'directory' ? 'Create folder' : 'Create file'}
			</button>
			<button type="button" class="secondary small-btn" onclick={() => (newItem = null)}>Cancel</button>
		</form>
	{/if}

	{#if clipboard}
		<p class="muted small file-clipboard-hint">
			Clipboard: {clipboard.copy ? 'copy' : 'move'} {clipboard.path}
		</p>
	{/if}
	{#if error}
		<p class="error small">{error}</p>
	{/if}
	{#if notice}
		<p class="muted small">{notice}</p>
	{/if}

	<div class="file-layout">
		<div class="file-list-pane">
			{#if loading && entries.length === 0}
				<p class="muted small">Loading files…</p>
			{:else if sortedEntries.length === 0}
				<p class="muted small">This folder is empty.</p>
			{:else}
				<ul class="file-list">
					{#each sortedEntries as entry (entry.path)}
						<li class={`file-row${editing?.path === entry.path ? ' active' : ''}`}>
							<button type="button" class="file-open" onclick={() => void openEntry(entry)}>
								{#if entry.is_dir}
									<Folder size={14} strokeWidth={1.8} aria-hidden="true" />
								{:else}
									<File size={14} strokeWidth={1.8} aria-hidden="true" />
								{/if}
								<span class="file-name">{entry.name}</span>
								<span class="file-size">{formatEntrySize(entry)}</span>
								<span class="file-time">{formatModified(entry.modified)}</span>
							</button>
							{#if canWrite}
								<span class="file-actions">
									<button
										type="button"
										class="icon-btn"
										title="Copy"
										aria-label={`Copy ${entry.name}`}
										onclick={() => stageClipboard(entry, true)}
									>
										<Copy size={12} strokeWidth={2} aria-hidden="true" />
									</button>
									<button
										type="button"
										class="icon-btn"
										title="Move"
										aria-label={`Move ${entry.name}`}
										onclick={() => stageClipboard(entry, false)}
									>
										<Scissors size={12} strokeWidth={2} aria-hidden="true" />
									</button>
									<button
										type="button"
										class="icon-btn"
										title="Delete"
										aria-label={`Delete ${entry.name}`}
										onclick={() => void deleteEntry(entry)}
									>
										<Trash2 size={12} strokeWidth={2} aria-hidden="true" />
									</button>
								</span>
							{/if}
						</li>
					{/each}
				</ul>
			{/if}
		</div>

		<div class="file-editor-pane">
			{#if editing}
				<div class="file-editor-head">
					<div class="file-editor-title">
						<strong>{editing.name}</strong>
						<span class="muted small">{editing.path}</span>
					</div>
					<div class="inline-actions">
						{#if canWrite}
							<button
								type="button"
								class="small-btn"
								disabled={saving || editing.content === editing.original}
								onclick={() => void saveFile()}
							>
								{saving ? 'Saving…' : 'Save'}
							</button>
						{/if}
						<button
							type="button"
							class="secondary small-btn"
							onclick={() => {
								editing = null;
							}}
						>
							Close
						</button>
					</div>
				</div>
				{#key editing.path}
					<FileEditor
						value={editing.content}
						readOnly={!canWrite}
						onchange={(value) => {
							if (editing) editing.content = value;
						}}
					/>
				{/key}
			{:else}
				<div class="file-editor-empty">
					<p class="muted small">Select a file to view or edit, or choose a folder to browse.</p>
				</div>
			{/if}
		</div>
	</div>
</div>
