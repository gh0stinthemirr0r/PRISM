import { ApiError, call, type Input, type Method, type Output } from '#lib/api/client.ts';
import { app } from './app.svelte.ts';

export interface Live<T> {
	readonly data: T | undefined;
	readonly error: ApiError | undefined;
	/** A request is on its way. The last answer stays visible meanwhile. */
	readonly loading: boolean;
	reload(): void;
}

/**
 * An answer from the engine that keeps itself current: asked again when its input
 * changes, and when one of `topics` does. An input of `undefined` waits.
 */
export function live<M extends Method>(
	method: M,
	input: () => Input<M> | undefined,
	...topics: string[]
): Live<Output<M>> {
	let data = $state.raw<Output<M>>();
	let error = $state.raw<ApiError>();
	let loading = $state(false);
	let again = $state(0);
	let latest = 0;

	$effect(() => {
		void again;
		for (const t of topics) app.tick(t);
		const wanted = input();
		const mine = ++latest;
		if (wanted === undefined) {
			data = undefined;
			return;
		}
		loading = true;
		(call as (m: M, i: Input<M>) => Promise<Output<M>>)(method, wanted)
			.then(
				(d) => {
					if (mine !== latest) return;
					data = d;
					error = undefined;
				},
				(e: unknown) => {
					if (mine !== latest) return;
					error = ApiError.from(e);
					if (error.code === 'locked') void app.refresh();
				}
			)
			.finally(() => {
				if (mine === latest) loading = false;
			});
	});

	return {
		get data() {
			return data;
		},
		get error() {
			return error;
		},
		get loading() {
			return loading;
		},
		reload: () => void again++
	};
}

/** Something a person starts with a click: busy while it runs, and its failure kept. */
export function action<A extends unknown[], T>(work: (...args: A) => Promise<T>) {
	let busy = $state(false);
	let error = $state.raw<ApiError>();
	return {
		get busy() {
			return busy;
		},
		get error() {
			return error;
		},
		clear: () => void (error = undefined),
		async run(...args: A): Promise<T | undefined> {
			if (busy) return undefined;
			busy = true;
			error = undefined;
			try {
				return await work(...args);
			} catch (e) {
				error = ApiError.from(e);
				return undefined;
			} finally {
				busy = false;
			}
		}
	};
}
