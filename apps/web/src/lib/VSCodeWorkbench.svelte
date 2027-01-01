<script lang="ts">
	import { onMount } from 'svelte';
	import {
		IWorkbenchLayoutService,
		getService,
		initialize as initializeMonacoService,
		type IEditorOverrideServices,
		type IWorkbenchConstructionOptions
	} from '@codingame/monaco-vscode-api';
	import type { EnvironmentOverride } from '@codingame/monaco-vscode-api/workbench';
	import { URI } from '@codingame/monaco-vscode-api/vscode/vs/base/common/uri';
	import { registerCustomProvider } from '@codingame/monaco-vscode-files-service-override';
	import getAccessibilityServiceOverride from '@codingame/monaco-vscode-accessibility-service-override';
	import getConfigurationServiceOverride from '@codingame/monaco-vscode-configuration-service-override';
	import getEnvironmentServiceOverride from '@codingame/monaco-vscode-environment-service-override';
	import getExplorerServiceOverride from '@codingame/monaco-vscode-explorer-service-override';
	import getKeybindingsServiceOverride from '@codingame/monaco-vscode-keybindings-service-override';
	import getLanguagesServiceOverride from '@codingame/monaco-vscode-languages-service-override';
	import getLogServiceOverride from '@codingame/monaco-vscode-log-service-override';
	import getModelServiceOverride from '@codingame/monaco-vscode-model-service-override';
	import getNotificationServiceOverride from '@codingame/monaco-vscode-notifications-service-override';
	import getPreferencesServiceOverride from '@codingame/monaco-vscode-preferences-service-override';
	import getQuickAccessServiceOverride from '@codingame/monaco-vscode-quickaccess-service-override';
	import getStorageServiceOverride from '@codingame/monaco-vscode-storage-service-override';
	import getTextmateServiceOverride from '@codingame/monaco-vscode-textmate-service-override';
	import getThemeServiceOverride from '@codingame/monaco-vscode-theme-service-override';
	import getWorkbenchServiceOverride from '@codingame/monaco-vscode-workbench-service-override';
	import '@codingame/monaco-vscode-theme-defaults-default-extension';
	import '@codingame/monaco-vscode-theme-seti-default-extension';
	import '@codingame/monaco-vscode-javascript-default-extension';
	import '@codingame/monaco-vscode-typescript-basics-default-extension';
	import '@codingame/monaco-vscode-json-default-extension';
	import '@codingame/monaco-vscode-css-default-extension';
	import '@codingame/monaco-vscode-html-default-extension';
	import '@codingame/monaco-vscode-markdown-basics-default-extension';
	import '@codingame/monaco-vscode-yaml-default-extension';
	import '@codingame/monaco-vscode-shellscript-default-extension';
	import '@codingame/monaco-vscode-python-default-extension';
	import '@codingame/monaco-vscode-rust-default-extension';
	import '@codingame/monaco-vscode-go-default-extension';
	import '@codingame/monaco-vscode-cpp-default-extension';
	import '@codingame/monaco-vscode-java-default-extension';
	import '@codingame/monaco-vscode-php-default-extension';
	import '@codingame/monaco-vscode-ruby-default-extension';
	import '@codingame/monaco-vscode-sql-default-extension';
	import '@codingame/monaco-vscode-xml-default-extension';
	import '@codingame/monaco-vscode-powershell-default-extension';
	import '@codingame/monaco-vscode-diff-default-extension';
	import EditorWorker from '@codingame/monaco-vscode-api/workers/editor.worker?worker';
	import TextMateWorker from '@codingame/monaco-vscode-textmate-service-override/worker?worker';
	import { ManagezFileSystemProvider } from '#lib/ManagezFileSystemProvider.js';

	type Props = {
		projectId: string;
		agentId: string;
		resourceId?: string;
		canWrite?: boolean;
		label?: string;
	};

	let { projectId, agentId, resourceId = '', canWrite = false, label = 'managez' }: Props =
		$props();

	let container: HTMLDivElement | undefined = $state();
	let error = $state('');
	let loading = $state(true);

	onMount(() => {
		const target = container;
		if (!target) return;
		let cancelled = false;

		async function start() {
			try {
				(window as unknown as { MonacoEnvironment: unknown }).MonacoEnvironment = {
					getWorker(_moduleId: string, workerLabel: string) {
						if (workerLabel === 'TextMateWorker') return new TextMateWorker();
						return new EditorWorker();
					}
				};

				registerCustomProvider(
					'managez',
					new ManagezFileSystemProvider(projectId, agentId, resourceId, canWrite)
				);

				const rootUri = URI.from({ scheme: 'managez', path: '/' });
				const constructOptions: IWorkbenchConstructionOptions = {
					enableWorkspaceTrust: true,
					workspaceProvider: {
						trusted: true,
						async open() {
							return true;
						},
						workspace: { folderUri: rootUri }
					},
					configurationDefaults: {
						'workbench.colorTheme': 'Default Dark Modern',
						'workbench.preferredDarkColorTheme': 'Default Dark Modern',
						'workbench.iconTheme': 'vs-seti',
						'workbench.startupEditor': 'none',
						'workbench.tips.enabled': false,
						'workbench.editor.enablePreview': false,
						'workbench.activityBar.location': 'default',
						'workbench.layoutControl.enabled': false,
						'window.commandCenter': false,
						'files.autoSave': 'off'
					},
					productConfiguration: {
						nameShort: 'managez',
						nameLong: 'managez',
						version: '0.1.0'
					}
				};
				const envOptions: EnvironmentOverride = { userHome: rootUri };
				const overrides: IEditorOverrideServices = {
					...getAccessibilityServiceOverride(),
					...getConfigurationServiceOverride(),
					...getEnvironmentServiceOverride(),
					...getExplorerServiceOverride(),
					...getKeybindingsServiceOverride(),
					...getLanguagesServiceOverride(),
					...getLogServiceOverride(),
					...getModelServiceOverride(),
					...getNotificationServiceOverride(),
					...getPreferencesServiceOverride(),
					...getStorageServiceOverride(),
					...getTextmateServiceOverride(),
					...getThemeServiceOverride(),
					...getWorkbenchServiceOverride(),
					...getQuickAccessServiceOverride({
						isKeybindingConfigurationVisible: () => true,
						shouldUseGlobalPicker: () => true
					})
				};

				await initializeMonacoService(overrides, target, constructOptions, envOptions);
				await getService(IWorkbenchLayoutService);
				document.title = `${label} — Files`;
				if (!cancelled) loading = false;
			} catch (err) {
				console.error('Failed to initialize VS Code workbench', err);
				if (!cancelled) {
					error = err instanceof Error ? err.message : String(err);
					loading = false;
				}
			}
		}

		void start();
		return () => {
			cancelled = true;
		};
	});
</script>

<div class="vsc-workbench-root">
	{#if loading}
		<div class="vsc-workbench-status">Starting file workbench…</div>
	{/if}
	{#if error}
		<div class="vsc-workbench-status vsc-workbench-error">
			<strong>Could not start the file workbench</strong>
			<span>{error}</span>
		</div>
	{/if}
	<div class="vsc-workbench-host" bind:this={container}></div>
</div>

<style>
	.vsc-workbench-root {
		position: relative;
		width: 100%;
		height: 100%;
		min-height: 0;
		background: #1e1e1e;
		color: #cccccc;
	}

	.vsc-workbench-host {
		width: 100%;
		height: 100%;
		min-height: 0;
		overflow: hidden;
	}

	.vsc-workbench-status {
		position: absolute;
		inset: 0;
		z-index: 10;
		display: flex;
		align-items: center;
		justify-content: center;
		background: #1e1e1e;
		color: #cccccc;
		font-size: 0.86rem;
	}

	.vsc-workbench-error {
		flex-direction: column;
		gap: 0.4rem;
		padding: 1rem;
		text-align: center;
		color: #f48771;
	}
</style>
