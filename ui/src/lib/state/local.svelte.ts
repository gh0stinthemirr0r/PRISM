/** A list that is already here, for the same table that shows the long ones. */
import type { Rows } from './pages.svelte.ts';

export function local<R>(all: () => readonly R[] | undefined, order: () => unknown): Rows<R> {
	const rows = $derived(all());
	let last = '';
	let count = 0;
	const generation = $derived.by(() => {
		const now = JSON.stringify(order());
		if (now !== last) count++;
		last = now;
		return count;
	});
	return {
		get total() {
			return rows?.length ?? 0;
		},
		facets: {},
		error: undefined,
		get ready() {
			return rows !== undefined;
		},
		get generation() {
			return generation;
		},
		row: (i) => rows?.[i],
		want() {},
		range: (first, last) => Promise.resolve(rows?.slice(first, last + 1) ?? [])
	};
}
