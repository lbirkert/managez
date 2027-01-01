import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig, loadEnv, type Plugin } from 'vite';

function monacoCssAsString(): Plugin {
	return {
		name: 'managez-monaco-css-as-string',
		enforce: 'pre',
		async resolveId(source, importer, options) {
			const resolved = await this.resolve(source, importer, options);
			if (!resolved) return null;
			if (
				resolved.id.match(
					/node_modules\/(@codingame\/monaco-vscode|vscode|monaco-editor).*\.css$/
				)
			) {
				return { ...resolved, id: resolved.id + '?inline' };
			}
			return undefined;
		}
	};
}

export default defineConfig(({ mode }) => {
	const env = loadEnv(mode, process.cwd(), '');
	const apiProxy = {
		'/api': {
			target: env.API_PROXY_TARGET || 'http://127.0.0.1:8080',
			changeOrigin: true,
			ws: true
		}
	};

	return {
		build: {
			target: 'esnext'
		},
		worker: {
			format: 'es'
		},
		optimizeDeps: {
			include: [
				'@codingame/monaco-vscode-api',
				'@codingame/monaco-vscode-files-service-override',
				'@codingame/monaco-vscode-workbench-service-override',
				'@vscode/vscode-languagedetection',
				'marked'
			]
		},
		plugins: [
			monacoCssAsString(),
			sveltekit({
				adapter: adapter({
					pages: 'build',
					assets: 'build',
					fallback: '200.html',
					precompress: true
				})
			})
		],
		server: {
			proxy: apiProxy
		},
		preview: {
			proxy: apiProxy
		}
	};
});
