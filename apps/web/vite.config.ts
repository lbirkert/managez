import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig, loadEnv } from 'vite';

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
		plugins: [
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
