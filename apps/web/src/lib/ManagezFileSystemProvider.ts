import type { Event } from '@codingame/monaco-vscode-api/vscode/vs/base/common/event';
import type { IDisposable } from '@codingame/monaco-vscode-api/vscode/vs/base/common/lifecycle';
import type { URI } from '@codingame/monaco-vscode-api/vscode/vs/base/common/uri';
import {
	FileSystemProviderCapabilities,
	FileSystemProviderErrorCode,
	FileType,
	createFileSystemProviderError,
	type IFileAtomicReadOptions,
	type IFileChange,
	type IFileDeleteOptions,
	type IFileOverwriteOptions,
	type IFileSystemProvider,
	type IFileWriteOptions,
	type IStat,
	type IWatchOptions
} from '@codingame/monaco-vscode-api/vscode/vs/platform/files/common/files';
import { apiBase } from '#lib/state.svelte.js';

type FileEntry = {
	name: string;
	path: string;
	is_dir: boolean;
	size: number;
	modified?: number | null;
};

class RequestError extends Error {
	constructor(
		message: string,
		readonly status: number
	) {
		super(message);
	}
}

function bytesToBase64(bytes: Uint8Array): string {
	let binary = '';
	const chunk = 0x8000;
	for (let offset = 0; offset < bytes.length; offset += chunk) {
		binary += String.fromCharCode(...bytes.subarray(offset, offset + chunk));
	}
	return btoa(binary);
}

function base64ToBytes(value: string): Uint8Array {
	const binary = atob(value);
	const bytes = new Uint8Array(binary.length);
	for (let index = 0; index < binary.length; index += 1) {
		bytes[index] = binary.charCodeAt(index);
	}
	return bytes;
}

function parentUriPath(path: string): string {
	if (path === '' || path === '/') return '/';
	const trimmed = path.endsWith('/') ? path.slice(0, -1) : path;
	const index = trimmed.lastIndexOf('/');
	return index <= 0 ? '/' : trimmed.slice(0, index);
}

function baseName(path: string): string {
	const trimmed = path.endsWith('/') ? path.slice(0, -1) : path;
	const index = trimmed.lastIndexOf('/');
	return index < 0 ? trimmed : trimmed.slice(index + 1);
}

function isRootPath(path: string): boolean {
	return path === '' || path === '/' || /^\/[A-Za-z]:\/?$/.test(path);
}

function toAgentPath(path: string): string {
	if (/^\/[A-Za-z]:(?:\/|$)/.test(path)) {
		const drive = path.slice(1, 3).toUpperCase();
		const rest = path.slice(3).replace(/\//g, '\\');
		return `${drive}\\${rest}`;
	}
	return path;
}

function mapProviderError(error: unknown): Error {
	if (error instanceof Error && error.name.endsWith('(FileSystemError)')) {
		return error;
	}
	if (error instanceof RequestError) {
		const message = error.message;
		const lower = message.toLowerCase();
		let code = FileSystemProviderErrorCode.Unknown;
		if (error.status === 401 || error.status === 403) {
			code = FileSystemProviderErrorCode.NoPermissions;
		} else if (
			lower.includes('already exists') ||
			lower.includes('file exists') ||
			lower.includes('path exists')
		) {
			code = FileSystemProviderErrorCode.FileExists;
		} else if (
			lower.includes('not found') ||
			lower.includes('no such file') ||
			lower.includes('does not exist')
		) {
			code = FileSystemProviderErrorCode.FileNotFound;
		} else if (lower.includes('not a directory')) {
			code = FileSystemProviderErrorCode.FileNotADirectory;
		} else if (lower.includes('is a directory')) {
			code = FileSystemProviderErrorCode.FileIsADirectory;
		} else if (lower.includes('too large') || lower.includes('too big')) {
			code = FileSystemProviderErrorCode.FileTooLarge;
		}
		return createFileSystemProviderError(message, code);
	}
	const message = error instanceof Error ? error.message : String(error);
	return createFileSystemProviderError(message, FileSystemProviderErrorCode.Unknown);
}

export class ManagezFileSystemProvider implements IFileSystemProvider {
	readonly capabilities: FileSystemProviderCapabilities;
	readonly onDidChangeCapabilities: Event<void> = () => ({ dispose() {} });
	readonly onDidChangeFile: Event<readonly IFileChange[]> = () => ({ dispose() {} });

	private readonly base: string;
	private readonly resourceId: string;

	constructor(
		projectId: string,
		agentId: string,
		resourceId: string,
		canWrite: boolean
	) {
		this.base = `${apiBase}/api/projects/${encodeURIComponent(projectId)}/agents/${encodeURIComponent(agentId)}`;
		this.resourceId = resourceId;
		this.capabilities = canWrite
			? FileSystemProviderCapabilities.PathCaseSensitive |
				FileSystemProviderCapabilities.FileReadWrite |
				FileSystemProviderCapabilities.FileFolderCopy
			: FileSystemProviderCapabilities.PathCaseSensitive |
				FileSystemProviderCapabilities.Readonly;
	}

	private async request<T>(path: string, init: RequestInit = {}): Promise<T> {
		let response: Response;
		try {
			response = await fetch(`${this.base}${path}`, {
				credentials: 'include',
				headers: { 'content-type': 'application/json', ...(init.headers ?? {}) },
				...init
			});
		} catch {
			throw new RequestError('API unreachable', 0);
		}
		if (!response.ok) {
			const payload = await response.json().catch(() => null);
			const message =
				payload?.error?.message ?? `File request failed (${response.status})`;
			throw new RequestError(message, response.status);
		}
		if (response.status === 204) return undefined as T;
		return (await response.json().catch(() => null)) as T;
	}

	private resourceQuery(extra: Record<string, string> = {}): string {
		const params = new URLSearchParams(extra);
		if (this.resourceId) params.set('resource_id', this.resourceId);
		return params.toString();
	}

	private async listPath(uriPath: string): Promise<FileEntry[]> {
		const path = toAgentPath(uriPath || '/');
		const query = this.resourceQuery({ path });
		const payload = await this.request<{ entries: FileEntry[] }>(`/files?${query}`);
		return payload.entries ?? [];
	}

	private pathResourceId(): string | undefined {
		return this.resourceId || undefined;
	}

	watch(_resource: URI, _opts: IWatchOptions): IDisposable {
		return { dispose() {} };
	}

	async stat(resource: URI): Promise<IStat> {
		try {
			const path = resource.path || '/';
			if (isRootPath(path)) {
				const now = Date.now();
				return { type: FileType.Directory, mtime: now, ctime: now, size: 0 };
			}
			const entries = await this.listPath(parentUriPath(path));
			const name = baseName(path);
			const entry = entries.find((candidate) => candidate.name === name);
			if (!entry) {
				throw createFileSystemProviderError(
					`File not found: ${path}`,
					FileSystemProviderErrorCode.FileNotFound
				);
			}
			const modified = (entry.modified ?? 0) * 1000;
			return {
				type: entry.is_dir ? FileType.Directory : FileType.File,
				mtime: modified,
				ctime: modified,
				size: entry.size
			};
		} catch (error) {
			throw mapProviderError(error);
		}
	}

	async readdir(resource: URI): Promise<[string, FileType][]> {
		try {
			const entries = await this.listPath(resource.path || '/');
			return entries.map((entry) => [
				entry.name,
				entry.is_dir ? FileType.Directory : FileType.File
			]);
		} catch (error) {
			throw mapProviderError(error);
		}
	}

	async mkdir(resource: URI): Promise<void> {
		try {
			const path = resource.path || '/';
			if (isRootPath(path)) return;
			const pending: string[] = [];
			let current = path;
			while (!isRootPath(current)) {
				pending.push(current);
				current = parentUriPath(current);
			}
			for (const directory of pending.reverse()) {
				const entries = await this.listPath(parentUriPath(directory));
				const existing = entries.find(
					(entry) => entry.name === baseName(directory)
				);
				if (existing) {
					if (existing.is_dir) continue;
					throw createFileSystemProviderError(
						`A file already exists at ${directory}`,
						FileSystemProviderErrorCode.FileExists
					);
				}
				await this.request('/files/create', {
					method: 'POST',
					body: JSON.stringify({
						path: toAgentPath(directory),
						directory: true,
						resource_id: this.pathResourceId()
					})
				});
			}
		} catch (error) {
			throw mapProviderError(error);
		}
	}

	async delete(resource: URI, _opts: IFileDeleteOptions): Promise<void> {
		try {
			const path = resource.path || '/';
			if (isRootPath(path)) {
				throw createFileSystemProviderError(
					'Refusing to delete the root directory',
					FileSystemProviderErrorCode.NoPermissions
				);
			}
			await this.request('/files/delete', {
				method: 'POST',
				body: JSON.stringify({
					path: toAgentPath(path),
					resource_id: this.pathResourceId()
				})
			});
		} catch (error) {
			throw mapProviderError(error);
		}
	}

	async rename(from: URI, to: URI, opts: IFileOverwriteOptions): Promise<void> {
		await this.transfer(from, to, opts, false);
	}

	async copy(from: URI, to: URI, opts: IFileOverwriteOptions): Promise<void> {
		await this.transfer(from, to, opts, true);
	}

	private async transfer(
		from: URI,
		to: URI,
		opts: IFileOverwriteOptions,
		copy: boolean
	): Promise<void> {
		try {
			if (!opts.overwrite) {
				const exists = await this.exists(to);
				if (exists) {
					throw createFileSystemProviderError(
						`Destination already exists: ${to.path}`,
						FileSystemProviderErrorCode.FileExists
					);
				}
			}
			await this.request('/files/transfer', {
				method: 'POST',
				body: JSON.stringify({
					from_path: toAgentPath(from.path || '/'),
					to_path: toAgentPath(to.path || '/'),
					copy,
					resource_id: this.pathResourceId()
				})
			});
		} catch (error) {
			throw mapProviderError(error);
		}
	}

	private async exists(resource: URI): Promise<boolean> {
		try {
			await this.stat(resource);
			return true;
		} catch (error) {
			if (
				error instanceof Error &&
				(error.name.startsWith(`${FileSystemProviderErrorCode.FileNotFound} `) ||
					error.message.toLowerCase().includes('not found'))
			) {
				return false;
			}
			throw error;
		}
	}

	async readFile(
		resource: URI,
		_opts?: IFileAtomicReadOptions,
		_token?: unknown
	): Promise<Uint8Array> {
		try {
			const query = this.resourceQuery({ path: toAgentPath(resource.path || '/') });
			const payload = await this.request<{ content?: string }>(`/files/read?${query}`);
			return base64ToBytes(payload?.content ?? '');
		} catch (error) {
			throw mapProviderError(error);
		}
	}

	async writeFile(
		resource: URI,
		content: Uint8Array,
		options: IFileWriteOptions
	): Promise<void> {
		try {
			if (!(this.capabilities & FileSystemProviderCapabilities.FileReadWrite)) {
				throw createFileSystemProviderError(
					'File is read-only',
					FileSystemProviderErrorCode.NoPermissions
				);
			}
			const path = resource.path || '/';
			if (!options.overwrite) {
				const exists = await this.exists(resource);
				if (exists) {
					throw createFileSystemProviderError(
						`File already exists: ${path}`,
						FileSystemProviderErrorCode.FileExists
					);
				}
			}
			let bytes = content;
			if (options.append) {
				try {
					const existing = await this.readFile(resource);
					bytes = new Uint8Array(existing.length + content.length);
					bytes.set(existing, 0);
					bytes.set(content, existing.length);
				} catch {
					// Appending to a new file just writes the supplied content.
				}
			}
			await this.request('/files/write', {
				method: 'PUT',
				body: JSON.stringify({
					path: toAgentPath(path),
					content: bytesToBase64(bytes),
					resource_id: this.pathResourceId()
				})
			});
		} catch (error) {
			throw mapProviderError(error);
		}
	}
}
