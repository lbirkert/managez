<script lang="ts">
	import { api, responseError } from '#lib/state.svelte.js';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import { savedClipboard } from '#lib/fileClipboard.svelte.js';
	import { onMount } from 'svelte';
	import * as monaco from 'monaco-editor';
	import editorWorker from 'monaco-editor/editor/editor.worker?worker';
	import jsonWorker from 'monaco-editor/language/json/json.worker?worker';
	import cssWorker from 'monaco-editor/language/css/css.worker?worker';
	import htmlWorker from 'monaco-editor/language/html/html.worker?worker';
	import tsWorker from 'monaco-editor/language/typescript/ts.worker?worker';
	import {
		ChevronDown,
		ChevronRight,
		ClipboardPaste,
		Copy,
		File,
		FilePlus,
		Folder,
		FolderOpen,
		FolderPlus,
		Pencil,
		RefreshCw,
		Save,
		Scissors,
		Trash2,
		X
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

	type OpenTab = {
		path: string;
		name: string;
		content: string;
		original: string;
		loading: boolean;
		saving: boolean;
	};

	type InlineEdit =
		| { kind: 'new-file' | 'new-folder'; parent: string }
		| { kind: 'rename'; entry: FileEntry };

	let { projectId, agentId, resourceId = '', canWrite = false }: Props = $props();

	self.MonacoEnvironment = {
		getWorker(_moduleId: string, label: string) {
			if (label === 'json') return new jsonWorker();
			if (label === 'css' || label === 'scss' || label === 'less') return new cssWorker();
			if (label === 'html' || label === 'handlebars' || label === 'razor') return new htmlWorker();
			if (label === 'typescript' || label === 'javascript') return new tsWorker();
			return new editorWorker();
		}
	};

	const base = $derived(`/api/projects/${projectId}/agents/${agentId}/files`);
	let children = $state<Record<string, FileEntry[]>>({});
	let expanded = $state<Record<string, boolean>>({ '/': true });
	let loadingDirs = $state<Record<string, boolean>>({});
	let selectedPath = $state<string | null>(null);
	let tabs = $state<OpenTab[]>([]);
	let activePath = $state('');
	let error = $state('');
	let notice = $state('');
	let inlineEdit = $state<InlineEdit | null>(null);
	let inlineName = $state('');
	let refreshing = $state(false);
	let editorHost: HTMLDivElement;
	let inlineInput: HTMLInputElement | undefined = $state();
	let editor: monaco.editor.IStandaloneCodeEditor | undefined;
	const models = new Map<string, monaco.editor.ITextModel>();
	const clipboard = $derived(savedClipboard.value);

	const activeTab = $derived(tabs.find((tab) => tab.path === activePath) ?? null);
	const selectedEntry = $derived.by(() => {
		if (!selectedPath) return null;
		for (const list of Object.values(children)) {
			const found = list.find((entry) => entry.path === selectedPath);
			if (found) return found;
		}
		return null;
	});
	const targetDirectory = $derived.by(() => {
		if (!selectedPath) return '/';
		if (selectedEntry?.is_dir) return selectedPath;
		return parentOf(selectedPath);
	});
	const flatRows = $derived.by(() => {
		const rows: { entry: FileEntry; depth: number }[] = [];
		const walk = (entries: FileEntry[], depth: number) => {
			for (const entry of sorted(entries)) {
				rows.push({ entry, depth });
				if (entry.is_dir && expanded[entry.path]) {
					walk(children[entry.path] ?? [], depth + 1);
				}
			}
		};
		walk(children['/'] ?? [], 0);
		return rows;
	});

	function resourceQuery() {
		return resourceId ? `resource_id=${encodeURIComponent(resourceId)}` : '';
	}

	function withResource(params: string) {
		const query = resourceQuery();
		if (!query) return params;
		return params ? `${params}&${query}` : query;
	}

	function sorted(entries: FileEntry[]) {
		return [...entries].sort((left, right) => {
			if (left.is_dir !== right.is_dir) return left.is_dir ? -1 : 1;
			return left.name.localeCompare(right.name);
		});
	}

	function parentOf(path: string) {
		const trimmed = path.replace(/\/+$/, '');
		if (!trimmed) return '/';
		const index = trimmed.lastIndexOf('/');
		return index <= 0 ? '/' : trimmed.slice(0, index);
	}

	function joinPath(dir: string, name: string) {
		const baseDir = dir === '/' ? '' : dir.replace(/\/+$/, '');
		return `${baseDir}/${name}`;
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

	function languageFor(name: string) {
		const lower = name.toLowerCase();
		const ext = lower.includes('.') ? lower.slice(lower.lastIndexOf('.') + 1) : '';
		const map: Record<string, string> = {
			ts: 'typescript',
			tsx: 'typescript',
			js: 'javascript',
			jsx: 'javascript',
			mjs: 'javascript',
			cjs: 'javascript',
			json: 'json',
			jsonc: 'json',
			html: 'html',
			htm: 'html',
			css: 'css',
			scss: 'scss',
			less: 'less',
			md: 'markdown',
			markdown: 'markdown',
			svelte: 'html',
			rs: 'rust',
			py: 'python',
			sh: 'shell',
			bash: 'shell',
			zsh: 'shell',
			yml: 'yaml',
			yaml: 'yaml',
			toml: 'ini',
			ini: 'ini',
			conf: 'ini',
			sql: 'sql',
			go: 'go',
			java: 'java',
			c: 'c',
			h: 'c',
			cpp: 'cpp',
			hpp: 'cpp',
			xml: 'xml',
			svg: 'xml',
			dockerfile: 'dockerfile'
		};
		if (lower === 'dockerfile') return 'dockerfile';
		return map[ext] ?? 'plaintext';
	}

	async function listDirectory(path: string, silent = false) {
		if (!silent) loadingDirs[path] = true;
		try {
			const res = await api(`${base}?path=${encodeURIComponent(path)}${withResource('') ? `&${withResource('')}` : ''}`);
			if (!res.ok) {
				error = await responseError(res, `Could not list ${path}`);
				return false;
			}
			const payload = (await res.json()) as { entries?: FileEntry[] };
			children[path] = payload.entries ?? [];
			return true;
		} catch {
			error = 'API unreachable';
			return false;
		} finally {
			loadingDirs[path] = false;
		}
	}

	async function toggleDirectory(entry: FileEntry) {
		selectedPath = entry.path;
		if (expanded[entry.path]) {
			expanded[entry.path] = false;
			return;
		}
		expanded[entry.path] = true;
		if (!children[entry.path]) {
			await listDirectory(entry.path);
		}
	}

	async function refreshAll() {
		refreshing = true;
		error = '';
		const openDirs = Object.entries(expanded)
			.filter(([, open]) => open)
			.map(([path]) => path);
		for (const path of openDirs) {
			await listDirectory(path, true);
		}
		if (!openDirs.includes('/')) await listDirectory('/', true);
		refreshing = false;
	}

	function entryForPath(path: string) {
		for (const list of Object.values(children)) {
			const found = list.find((entry) => entry.path === path);
			if (found) return found;
		}
		return null;
	}

	function modelFor(tab: OpenTab) {
		let model = models.get(tab.path);
		if (!model || model.isDisposed()) {
			model = monaco.editor.createModel(
				tab.content,
				languageFor(tab.name),
				monaco.Uri.parse(`inmemory://managez/${encodeURIComponent(tab.path)}`)
			);
			models.set(tab.path, model);
		}
		return model;
	}

	async function openFile(entry: FileEntry) {
		selectedPath = entry.path;
		error = '';
		notice = '';
		const existing = tabs.find((tab) => tab.path === entry.path);
		if (existing) {
			activePath = existing.path;
			return;
		}
		const res = await api(
			`${base}/read?path=${encodeURIComponent(entry.path)}${withResource('') ? `&${withResource('')}` : ''}`
		);
		if (!res.ok) {
			error = await responseError(res, 'Could not read file');
			return;
		}
		const payload = (await res.json()) as { content?: string };
		const content = new TextDecoder('utf-8', { fatal: false }).decode(
			base64ToBytes(payload.content ?? '')
		);
		if (tabs.some((tab) => tab.path === entry.path)) {
			const tab = tabs.find((candidate) => candidate.path === entry.path);
			if (tab) {
				tab.content = content;
				tab.original = content;
				activePath = tab.path;
			}
			return;
		}
		tabs.push({
			path: entry.path,
			name: entry.name,
			content,
			original: content,
			loading: false,
			saving: false
		});
		activePath = entry.path;
	}

	async function saveTab(tab: OpenTab | null = activeTab) {
		if (!tab || !canWrite || tab.saving) return;
		tab.saving = true;
		error = '';
		notice = '';
		try {
			const encoded = bytesToBase64(new TextEncoder().encode(tab.content));
			const res = await api(`${base}/write`, {
				method: 'PUT',
				body: JSON.stringify({
					path: tab.path,
					content: encoded,
					resource_id: resourceId || undefined
				})
			});
			if (!res.ok) {
				error = await responseError(res, 'Could not save file');
				return;
			}
			tab.original = tab.content;
			notice = `Saved ${tab.name}`;
		} catch {
			error = 'API unreachable';
		} finally {
			tab.saving = false;
		}
	}

	async function closeTab(tab: OpenTab) {
		if (tab.content !== tab.original) {
			const confirmed = await confirmAction({
				title: 'Close unsaved file',
				message: `Discard unsaved changes to "${tab.name}"?`,
				confirmLabel: 'Discard',
				danger: true
			});
			if (!confirmed) return;
		}
		const model = models.get(tab.path);
		if (model && !model.isDisposed()) model.dispose();
		models.delete(tab.path);
		const index = tabs.findIndex((candidate) => candidate.path === tab.path);
		tabs = tabs.filter((candidate) => candidate.path !== tab.path);
		if (activePath === tab.path) {
			const next = tabs[index] ?? tabs[index - 1] ?? tabs[0];
			activePath = next?.path ?? '';
		}
	}

	function beginInline(edit: InlineEdit) {
		if (!canWrite) return;
		inlineEdit = edit;
		inlineName = edit.kind === 'rename' ? edit.entry.name : '';
	}

	function cancelInline() {
		inlineEdit = null;
		inlineName = '';
	}


	async function submitInline(event: SubmitEvent) {
		event.preventDefault();
		event.stopPropagation();
		if (!inlineEdit || !canWrite) return;
		const name = inlineName.trim();
		if (!name || name === '.' || name === '..' || name.includes('/')) {
			error = 'Enter a valid name without slashes.';
			return;
		}
		error = '';
		notice = '';
		const edit = inlineEdit;
		if (edit.kind === 'rename') {
			const toPath = joinPath(parentOf(edit.entry.path), name);
			if (toPath === edit.entry.path) {
				cancelInline();
				return;
			}
			const res = await api(`${base}/transfer`, {
				method: 'POST',
				body: JSON.stringify({
					from_path: edit.entry.path,
					to_path: toPath,
					copy: false,
					resource_id: resourceId || undefined
				})
			});
			if (!res.ok) {
				error = await responseError(res, 'Could not rename item');
				return;
			}
			const openTab = tabs.find((tab) => tab.path === edit.entry.path);
			if (openTab) {
				const model = models.get(openTab.path);
				models.delete(openTab.path);
				openTab.path = toPath;
				openTab.name = name;
				if (model) models.set(toPath, model);
				if (activePath === edit.entry.path) activePath = toPath;
			}
			selectedPath = toPath;
			notice = `Renamed to ${name}`;
			cancelInline();
			await listDirectory(parentOf(toPath), true);
			if (edit.entry.is_dir) await listDirectory(toPath, true);
			return;
		}
		const path = joinPath(edit.parent, name);
		const isDirectory = edit.kind === 'new-folder';
		const res = await api(`${base}/create`, {
			method: 'POST',
			body: JSON.stringify({
				path,
				directory: isDirectory,
				resource_id: resourceId || undefined
			})
		});
		if (!res.ok) {
			error = await responseError(res, 'Could not create item');
			return;
		}
		cancelInline();
		expanded[edit.parent] = true;
		await listDirectory(edit.parent, true);
		selectedPath = path;
		if (isDirectory) {
			await listDirectory(path, true);
		} else {
			await openFile({ name, path, is_dir: false, size: 0 });
		}
	}

	async function deleteSelected() {
		const entry = selectedEntry;
		if (!entry || !canWrite) return;
		const confirmed = await confirmAction({
			title: entry.is_dir ? 'Delete directory' : 'Delete file',
			message: `Delete "${entry.path}"? This cannot be undone.`,
			confirmLabel: 'Delete',
			danger: true
		});
		if (!confirmed) return;
		error = '';
		notice = '';
		const res = await api(`${base}/delete`, {
			method: 'POST',
			body: JSON.stringify({ path: entry.path, resource_id: resourceId || undefined })
		});
		if (!res.ok) {
			error = await responseError(res, 'Could not delete item');
			return;
		}
		for (const tab of [...tabs]) {
			if (tab.path === entry.path || tab.path.startsWith(`${entry.path}/`)) {
				const model = models.get(tab.path);
				if (model && !model.isDisposed()) model.dispose();
				models.delete(tab.path);
				tabs = tabs.filter((candidate) => candidate.path !== tab.path);
			}
		}
		if (!tabs.some((tab) => tab.path === activePath)) activePath = tabs[0]?.path ?? '';
		if (selectedPath === entry.path) selectedPath = parentOf(entry.path);
		for (const key of Object.keys(children)) {
			if (key === entry.path || key.startsWith(`${entry.path}/`)) delete children[key];
		}
		for (const key of Object.keys(expanded)) {
			if (key === entry.path || key.startsWith(`${entry.path}/`)) delete expanded[key];
		}
		await listDirectory(parentOf(entry.path), true);
		notice = `Deleted ${entry.name}`;
	}

	function startClipboard(copy: boolean) {
		const entry = selectedEntry;
		if (!entry) return;
		savedClipboard.value = { path: entry.path, name: entry.name, copy };
		notice = `${copy ? 'Copied' : 'Cut'} ${entry.name}`;
	}

	async function pasteClipboard() {
		const item = clipboard;
		if (!item || !canWrite) return;
		const destination = joinPath(targetDirectory, item.name);
		if (destination === item.path) {
			error = 'Source and destination are the same.';
			return;
		}
		error = '';
		notice = '';
		const res = await api(`${base}/transfer`, {
			method: 'POST',
			body: JSON.stringify({
				from_path: item.path,
				to_path: destination,
				copy: item.copy,
				resource_id: resourceId || undefined
			})
		});
		if (!res.ok) {
			error = await responseError(res, 'Could not paste item');
			return;
		}
		if (!item.copy) savedClipboard.value = null;
		expanded[targetDirectory] = true;
		await listDirectory(targetDirectory, true);
		selectedPath = destination;
		notice = `${item.copy ? 'Copied' : 'Moved'} ${item.name}`;
	}

	onMount(() => {
		editor = monaco.editor.create(editorHost, {
			theme: 'vs-dark',
			automaticLayout: true,
			fontSize: 13,
			fontFamily: "'JetBrains Mono', 'Fira Code', monospace",
			minimap: { enabled: true },
			scrollBeyondLastLine: false,
			padding: { top: 8 }
		});
		editor.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyS, () => {
			void saveTab();
		});
		editor.onDidChangeModelContent(() => {
			const tab = activeTab;
			if (!tab || !editor) return;
			const value = editor.getValue();
			if (tab.content !== value) tab.content = value;
		});
		void listDirectory('/');
		return () => {
			editor?.dispose();
			editor = undefined;
			for (const model of models.values()) {
				if (!model.isDisposed()) model.dispose();
			}
			models.clear();
		};
	});

	$effect(() => {
		if (inlineEdit) inlineInput?.focus();
	});

	$effect(() => {
		const tab = activeTab;
		if (!editor) return;
		if (!tab) {
			editor.setModel(null);
			return;
		}
		const model = modelFor(tab);
		if (editor.getModel() !== model) editor.setModel(model);
		editor.updateOptions({ readOnly: !canWrite });
	});
</script>

<div class="vsc-workbench">
	<div class="vsc-titlebar">
		<span class="vsc-title">Files — {resourceId ? `${resourceId.slice(0, 12)}:/` : 'Host:/'}</span>
		<div class="vsc-title-actions">
			<span class="vsc-path">{selectedPath ?? '/'}</span>
			<button
				type="button"
				class="vsc-icon-btn"
				title="Refresh"
				aria-label="Refresh"
				disabled={refreshing}
				onclick={() => void refreshAll()}
			>
				<RefreshCw size={14} class={refreshing ? 'vsc-spin' : ''} />
			</button>
		</div>
	</div>
	<div class="vsc-body">
		<aside class="vsc-sidebar">
			<div class="vsc-sidebar-head">
				<span>Explorer</span>
				<div class="vsc-sidebar-actions">
					<button
						type="button"
						class="vsc-icon-btn"
						title="New file"
						aria-label="New file"
						disabled={!canWrite}
						onclick={() => beginInline({ kind: 'new-file', parent: targetDirectory })}
					>
						<FilePlus size={14} />
					</button>
					<button
						type="button"
						class="vsc-icon-btn"
						title="New folder"
						aria-label="New folder"
						disabled={!canWrite}
						onclick={() => beginInline({ kind: 'new-folder', parent: targetDirectory })}
					>
						<FolderPlus size={14} />
					</button>
					<button
						type="button"
						class="vsc-icon-btn"
						title="Rename"
						aria-label="Rename"
						disabled={!canWrite || !selectedEntry}
						onclick={() => selectedEntry && beginInline({ kind: 'rename', entry: selectedEntry })}
					>
						<Pencil size={14} />
					</button>
					<button
						type="button"
						class="vsc-icon-btn"
						title="Delete"
						aria-label="Delete"
						disabled={!canWrite || !selectedEntry}
						onclick={() => void deleteSelected()}
					>
						<Trash2 size={14} />
					</button>
				</div>
			</div>
			{#if inlineEdit}
				<form class="vsc-inline-form" onsubmit={submitInline}>
					<input
						type="text"
						aria-label="Name"
						placeholder={inlineEdit.kind === 'new-folder'
							? 'New folder name'
							: inlineEdit.kind === 'new-file'
								? 'New file name'
								: 'New name'}
						bind:value={inlineName}
						onkeydown={(event) => {
							if (event.key === 'Escape') cancelInline();
						}}
						bind:this={inlineInput}
					/>
				</form>
			{/if}
			<div class="vsc-tree" role="tree" aria-label="Files">
				{#if loadingDirs['/'] && !(children['/']?.length)}
					<p class="vsc-muted">Loading…</p>
				{:else if !(children['/']?.length)}
					<p class="vsc-muted">Empty directory</p>
				{/if}
				{#each flatRows as row (row.entry.path)}
					<div
						class={`vsc-tree-row${selectedPath === row.entry.path ? ' selected' : ''}${activePath === row.entry.path ? ' active-file' : ''}`}
						style={`padding-left: ${6 + row.depth * 14}px`}
						role="treeitem"
						aria-selected={selectedPath === row.entry.path}
						tabindex="0"
						onclick={() => {
							if (row.entry.is_dir) void toggleDirectory(row.entry);
							else void openFile(row.entry);
						}}
						onkeydown={(event) => {
							if (event.key === 'Enter' || event.key === ' ') {
								event.preventDefault();
								if (row.entry.is_dir) void toggleDirectory(row.entry);
								else void openFile(row.entry);
							}
						}}
					>
						{#if row.entry.is_dir}
							{#if expanded[row.entry.path]}
								<ChevronDown size={13} class="vsc-chevron" />
							{:else}
								<ChevronRight size={13} class="vsc-chevron" />
							{/if}
							{#if expanded[row.entry.path]}
								<FolderOpen size={14} class="vsc-folder" />
							{:else}
								<Folder size={14} class="vsc-folder" />
							{/if}
						{:else}
							<span class="vsc-chevron-spacer"></span>
							<File size={14} class="vsc-file" />
						{/if}
						<span class="vsc-entry-name">{row.entry.name}</span>
					</div>
				{/each}
			</div>
			<div class="vsc-clipboard">
				<button
					type="button"
					class="vsc-icon-btn"
					title="Copy"
					aria-label="Copy"
					disabled={!selectedEntry}
					onclick={() => startClipboard(true)}
				>
					<Copy size={13} />
				</button>
				<button
					type="button"
					class="vsc-icon-btn"
					title="Cut"
					aria-label="Cut"
					disabled={!canWrite || !selectedEntry}
					onclick={() => startClipboard(false)}
				>
					<Scissors size={13} />
				</button>
				<button
					type="button"
					class="vsc-icon-btn"
					title={clipboard ? `Paste ${clipboard.name}` : 'Paste'}
					aria-label="Paste"
					disabled={!canWrite || !clipboard}
					onclick={() => void pasteClipboard()}
				>
					<ClipboardPaste size={13} />
				</button>
				{#if clipboard}
					<span class="vsc-clipboard-label" title={clipboard.path}>
						{clipboard.copy ? 'Copy' : 'Cut'}: {clipboard.name}
					</span>
				{/if}
			</div>
		</aside>
		<section class="vsc-main">
			<div class="vsc-tabs">
				{#each tabs as tab (tab.path)}
					<button
						type="button"
						class={`vsc-tab${tab.path === activePath ? ' active' : ''}`}
						title={tab.path}
						onclick={() => (activePath = tab.path)}
					>
						<File size={12} />
						<span class="vsc-tab-name">{tab.name}</span>
						{#if tab.content !== tab.original}
							<span class="vsc-dirty" title="Unsaved changes">●</span>
						{/if}
						<span
							class="vsc-tab-close"
							role="button"
							tabindex="0"
							aria-label={`Close ${tab.name}`}
							onclick={(event) => {
								event.stopPropagation();
								void closeTab(tab);
							}}
							onkeydown={(event) => {
								if (event.key === 'Enter') {
									event.stopPropagation();
									void closeTab(tab);
								}
							}}
						>
							<X size={12} />
						</span>
					</button>
				{/each}
				<div class="vsc-tabs-spacer"></div>
				<button
					type="button"
					class="vsc-save-btn"
					title="Save (Ctrl/Cmd+S)"
					disabled={!canWrite || !activeTab || activeTab.saving || activeTab.content === activeTab.original}
					onclick={() => void saveTab()}
				>
					<Save size={13} />
					{activeTab?.saving ? 'Saving…' : 'Save'}
				</button>
			</div>
			<div class="vsc-editor-wrap">
				<div class="vsc-editor" bind:this={editorHost}></div>
				{#if !activeTab}
					<div class="vsc-welcome">
						<div class="vsc-welcome-mark">VS</div>
						<h3>Files</h3>
						<p>Select a file in the Explorer to edit it.</p>
						<p class="vsc-muted">Root: /</p>
					</div>
				{/if}
			</div>
			{#if error}
				<div class="vsc-status error">{error}</div>
			{:else}
				<div class="vsc-status">
					<span>{activeTab?.path ?? 'Ready'}</span>
					<span>{notice}</span>
				</div>
			{/if}
		</section>
	</div>
</div>
