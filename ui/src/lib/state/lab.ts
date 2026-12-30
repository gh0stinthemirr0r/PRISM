import { call } from '#lib/api/client.ts';
import { app } from './app.svelte.ts';

/** Start the simulated network and read its switches, so that there is something to see. */
export async function startLab(extra = 0) {
	await call('lab.start', { extra });
	const names = (await call('sources.list')).filter((s) => s.lab).map((s) => `source:"${s.name}"`);
	await call('devices.collect', { query: names.join(' OR ') });
	await app.refresh();
}
