/** Long lists that are read from the engine a piece at a time, around what is visible. */
import { ApiError, call } from '#lib/api/client.ts';
import type { Api, Facet, Search } from '#lib/api/types.ts';
import { app } from './app.svelte.ts';

type Paged = 'ports.list' | 'devices.list';
type Row<M extends Paged> = Api[M]['out']['rows'][number];
export type Sorting = Pick<Search, 'query' | 'sort' | 'descending'>;

export interface Rows<R> {
	readonly total: number;
	readonly facets: { [key in string]: Facet[] };
	readonly error: ApiError | undefined;
	/** There was an answer already. */
	readonly ready: boolean;
	/** Goes up when the list is a different one, so a table knows to start at the top. */
	readonly generation: number;
	row(i: number): R | undefined;
	/** These rows are visible now. */
	want(first: number, last: number): void;
	/** Rows by position, also those that were never on screen. */
	range(first: number, last: number): Promise<R[]>;
}

const CHUNK = 100;

export function pages<M extends Paged>(method: M, search: () => Sorting, ...topics: string[]): Rows<Row<M>> {
	let shown = $state.raw<{
		offset: number;
		rows: Row<M>[];
		total: number;
		facets: { [key in string]: Facet[] };
	}>();
	let error = $state.raw<ApiError>();
	let from = $state(0);
	let to = $state(2 * CHUNK);
	let generation = $state(0);
	let latest = 0;
	let last = '';

	const ask = (offset: number, limit: number) =>
		call(method as 'ports.list', { ...search(), offset, limit }) as unknown as Promise<Api[M]['out']>;

	$effect(() => {
		for (const t of topics) app.tick(t);
		const key = JSON.stringify(search());
		if (key !== last) {
			last = key;
			generation++;
			if (from !== 0) {
				// This runs the effect again, for the start of the new list.
				from = 0;
				to = 2 * CHUNK;
				return;
			}
		}
		const offset = from;
		const mine = ++latest;
		ask(offset, to - from).then(
			(page) => {
				if (mine !== latest) return;
				shown = { offset, rows: page.rows, total: page.total, facets: page.facets };
				error = undefined;
			},
			(e: unknown) => {
				if (mine === latest) error = ApiError.from(e);
			}
		);
	});

	return {
		get total() {
			return shown?.total ?? 0;
		},
		get facets() {
			return shown?.facets ?? {};
		},
		get error() {
			return error;
		},
		get ready() {
			return shown !== undefined;
		},
		get generation() {
			return generation;
		},
		row: (i) => (shown ? shown.rows[i - shown.offset] : undefined),
		want(first, end) {
			const a = Math.max(0, Math.floor(first / CHUNK) - 1) * CHUNK;
			const b = (Math.ceil(end / CHUNK) + 1) * CHUNK;
			// Stay put while the visible rows are well inside what is there.
			if (first >= from + (from ? CHUNK / 2 : 0) && end <= to - CHUNK / 2) return;
			from = a;
			to = b;
		},
		range: async (first, end) => (await ask(first, end - first + 1)).rows
	};
}
