import { defineConfig } from '@playwright/test';

/** Two real engines: one with the simulated network running, one that nobody has used yet. */
export const TOKEN = 'prism-e2e-token';
export const NETWORK = 7431;
export const EMPTY = 7432;

// CI builds it first and says where it is. At home `cargo run` keeps it up to date.
const prism = process.env.PRISM_BIN ?? 'cargo run -q -p prism-cli --';
const serve = (port: number, more = '') => ({
	command: `${prism} serve --throwaway --port ${port} --ui ui/build ${more}`,
	cwd: '..',
	url: `http://127.0.0.1:${port}/`,
	env: { PRISM_TOKEN: TOKEN },
	timeout: 300_000,
	reuseExistingServer: false
});

export default defineConfig({
	testDir: 'tests',
	// The tests share one network, and changing it in one would surprise another.
	workers: 1,
	timeout: 60_000,
	expect: { timeout: 10_000 },
	forbidOnly: !!process.env.CI,
	reporter: process.env.CI ? [['github'], ['html', { open: 'never' }]] : [['list']],
	use: {
		baseURL: `http://127.0.0.1:${NETWORK}`,
		// Windows brings it along, and the desktop app shows its pages with the same engine.
		channel: process.env.PRISM_BROWSER ?? 'msedge',
		viewport: { width: 1440, height: 900 },
		// Without a limit, one wrong name costs the time of a whole test.
		actionTimeout: 10_000,
		trace: 'retain-on-failure'
	},
	webServer: [serve(NETWORK, '--lab'), serve(EMPTY)]
});
