import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vitest/config';

// `prism serve` during development. Its token stays on this side of the proxy.
const engine = {
	target: process.env.PRISM_ENGINE ?? 'http://127.0.0.1:7420',
	changeOrigin: true,
	headers: { 'x-prism-token': process.env.PRISM_TOKEN ?? 'prism-dev' }
};

export default defineConfig({
	plugins: [
		sveltekit({
			adapter: adapter({ fallback: 'index.html' }),
			compilerOptions: { runes: true }
		})
	],
	// One file per icon: bundling them first would reload the page for every new one.
	optimizeDeps: { exclude: ['@lucide/svelte'] },
	server: { port: 7421, strictPort: true, proxy: { '/rpc': engine, '/events': engine, '/backup': engine } },
	build: {
		target: 'es2023',
		chunkSizeWarningLimit: 700,
		// What the pages are made of, for the list of components in the installers.
		license: { fileName: '.vite/components.json' }
	},
	test: { environment: 'happy-dom', include: ['src/**/*.test.ts'] }
});
