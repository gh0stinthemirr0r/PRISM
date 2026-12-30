/** Which columns of a table someone wants to see, remembered on this computer. */
import type { Column } from './Table.svelte';

export function columns<R>(table: string, all: () => Column<R>[]) {
	const key = `prism-columns-${table}`;
	let shown = $state.raw<string[] | null>(null);
	try {
		shown = JSON.parse(localStorage.getItem(key) ?? 'null') as string[] | null;
	} catch {
		shown = null;
	}
	const isOn = (c: Column<R>) => (shown ? shown.includes(c.id) : !c.extra);
	return {
		get visible() {
			return all().filter(isOn);
		},
		isOn,
		toggle(c: Column<R>) {
			const on = all()
				.filter(isOn)
				.map((x) => x.id);
			shown = on.includes(c.id) ? on.filter((x) => x !== c.id) : [...on, c.id];
			localStorage.setItem(key, JSON.stringify(shown));
		}
	};
}
