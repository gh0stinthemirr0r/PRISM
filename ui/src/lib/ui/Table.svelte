<script lang="ts" module>
	import type { Snippet } from 'svelte';

	export interface Column<R> {
		id: string;
		label: string;
		/** In pixels. The first column with `grow` also takes what is left. */
		width: number;
		grow?: boolean;
		/** The engine's name for this order. */
		sort?: string;
		/** Most interesting when large, so that comes first. */
		down?: boolean;
		num?: boolean;
		/** Not shown until somebody asks for it. */
		extra?: boolean;
		cell: Snippet<[R]>;
	}
</script>

<script lang="ts" generics="R">
	import ArrowDown from '@lucide/svelte/icons/arrow-down';
	import ArrowUp from '@lucide/svelte/icons/arrow-up';
	import { n } from '#lib/format.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import type { Rows } from '#lib/state/pages.svelte.ts';

	/** Thousands of rows, of which only the visible ones exist. */
	let {
		label,
		columns,
		rows,
		key,
		sort,
		descending,
		onsort,
		onrow,
		current,
		picked,
		onpick,
		selected = 0,
		onclear,
		query = '',
		empty
	}: {
		label: string;
		columns: Column<R>[];
		rows: Rows<R>;
		key: (r: R) => string;
		sort: string;
		descending: boolean;
		onsort: (sort: string, descending: boolean) => void;
		onrow: (r: R) => void;
		/** The row that is open beside the table. */
		current?: string;
		picked?: (r: R) => boolean;
		onpick?: (rows: R[], on: boolean) => void;
		/** How many are selected, here and in other searches. */
		selected?: number;
		onclear?: () => void;
		/** What was searched for. */
		query?: string;
		empty: Snippet;
	} = $props();

	/** The engine hands out no more at once. */
	const MOST = 5000;
	const HEIGHT = 34;
	const SPARE = 6;
	let frame = $state<HTMLDivElement>();
	let top = $state(0);
	let height = $state(600);
	let anchor = -1;

	const first = $derived(Math.max(0, Math.floor(top / HEIGHT) - SPARE));
	const last = $derived(Math.min(rows.total, Math.ceil((top + height) / HEIGHT) + SPARE));
	const visible = $derived(Array.from({ length: Math.max(0, last - first) }, (_, i) => first + i));
	const least = $derived(columns.reduce((sum, c) => sum + c.width, picked ? 38 : 0));

	$effect(() => rows.want(first, last));
	$effect(() => {
		void rows.generation;
		frame?.scrollTo({ top: 0 });
		anchor = -1;
	});

	/** What the box in the header selected last, to know whether that is still so. */
	let everything = $state.raw<{ query: string; count: number }>();
	const box = $derived.by(() => {
		if (!selected) return 'none';
		const all = everything?.query === query && everything.count >= rows.total && selected >= everything.count;
		return all ? 'all' : 'some';
	});
	async function pickAll() {
		if (selected) return onclear?.();
		try {
			const list = await rows.range(0, MOST - 1);
			onpick?.(list, true);
			everything = { query, count: list.length };
			if (list.length < rows.total)
				app.toast({
					tone: 'warn',
					title: `The first ${n(list.length)} of ${n(rows.total)} are selected`,
					detail: 'Narrow the search to select the others.'
				});
		} catch (e) {
			app.fail(e);
		}
	}

	async function pick(e: MouseEvent, i: number, r: R) {
		const on = !picked?.(r);
		if (e.shiftKey && anchor >= 0 && anchor !== i)
			onpick?.(await rows.range(Math.min(anchor, i), Math.max(anchor, i)), on);
		else onpick?.([r], on);
		anchor = i;
	}

	function keys(e: KeyboardEvent) {
		const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
		if (!step || e.target instanceof HTMLSelectElement) return;
		const cell = (e.target as HTMLElement).closest('td');
		const row = cell?.parentElement;
		const next = step > 0 ? row?.nextElementSibling : row?.previousElementSibling;
		const target = next?.children[cell?.cellIndex ?? 0]?.querySelector<HTMLElement>('a, input, button');
		if (!target) return;
		e.preventDefault();
		target.focus({ preventScroll: true });
		next?.scrollIntoView({ block: 'nearest' });
	}
</script>

<div
	class="frame"
	bind:this={frame}
	bind:clientHeight={height}
	onscroll={() => (top = frame?.scrollTop ?? 0)}
>
	{#if rows.ready && rows.total === 0}
		{@render empty()}
	{:else}
		<table aria-label={label} aria-rowcount={rows.total + 1} style:min-width="{least}px">
			<colgroup>
				{#if picked}<col style:width="38px" />{/if}
				{#each columns as c (c.id)}<col style:width={c.grow ? undefined : `${c.width}px`} />{/each}
			</colgroup>
			<thead>
				<tr aria-rowindex={1}>
					{#if picked}
						<th class="box">
							<input
								type="checkbox"
								aria-label="Select everything that matches"
								checked={box === 'all'}
								indeterminate={box === 'some'}
								onclick={(e) => {
									// It shows what is selected, and that is not known yet.
									e.preventDefault();
									void pickAll();
								}}
							/>
						</th>
					{/if}
					{#each columns as c (c.id)}
						{const mine = $derived(c.sort !== undefined && c.sort === sort)}
						<th
							class={{ num: c.num }}
							aria-sort={mine ? (descending ? 'descending' : 'ascending') : undefined}
						>
							{#if c.sort}
								<button type="button" onclick={() => onsort(c.sort!, mine ? !descending : !!c.down)}>
									<span class="clip">{c.label}</span>
									{#if mine}{#if descending}<ArrowDown size={13} />{:else}<ArrowUp size={13} />{/if}{/if}
								</button>
							{:else}
								<span class="clip">{c.label}</span>
							{/if}
						</th>
					{/each}
				</tr>
			</thead>
			<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
			<tbody onkeydown={keys}>
				<tr aria-hidden="true" style:height="{first * HEIGHT}px"></tr>
				{#each visible as i (i)}
					{const r = $derived(rows.row(i))}
					{#if r}
						<tr
							aria-rowindex={i + 2}
							class={{ item: true, open: current !== undefined && current === key(r), picked: picked?.(r) }}
							onclick={(e) => {
								if (!(e.target as Element).closest('a, input, button') && !getSelection()?.toString())
									onrow(r);
							}}
						>
							{#if picked}
								<td class="box">
									<input
										type="checkbox"
										aria-label="Select this row"
										checked={picked(r)}
										onclick={(e) => pick(e, i, r)}
									/>
								</td>
							{/if}
							{#each columns as c (c.id)}<td class={{ num: c.num }}>{@render c.cell(r)}</td>{/each}
						</tr>
					{:else}
						<tr class="item" aria-rowindex={i + 2}><td colspan={columns.length + (picked ? 1 : 0)}></td></tr>
					{/if}
				{/each}
				<tr aria-hidden="true" style:height="{Math.max(0, rows.total - last) * HEIGHT}px"></tr>
			</tbody>
		</table>
	{/if}
</div>

<style>
	.frame {
		height: 100%;
		overflow: auto;
		overflow-anchor: none;
	}
	table {
		width: 100%;
		border-collapse: separate;
		border-spacing: 0;
		table-layout: fixed;
		font-size: 13px;
	}
	th {
		position: sticky;
		top: 0;
		z-index: 2;
		height: 32px;
		padding: 0 10px;
		border-bottom: 1px solid var(--line);
		background: var(--panel);
		font-size: 12px;
		font-weight: 500;
		text-align: left;
		color: var(--muted);
	}
	th button {
		display: inline-flex;
		align-items: center;
		gap: 4px;
		max-width: 100%;
	}
	th button:hover,
	th[aria-sort] {
		color: var(--ink);
	}
	td {
		height: 34px;
		padding: 0 10px;
		border-bottom: 1px solid var(--line);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.num {
		text-align: right;
	}
	.box {
		padding: 0 0 0 14px;
	}
	.item {
		cursor: pointer;
	}
	.item:hover {
		background: var(--wash);
	}
	.item:is(.open, .picked) {
		background: var(--press);
	}
	.open td:first-child {
		box-shadow: inset 2px 0 0 var(--focus);
	}
</style>
