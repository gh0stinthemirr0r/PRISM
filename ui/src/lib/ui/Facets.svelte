<script lang="ts">
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import type { Facet } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import { choose, chosen } from '#lib/query.ts';
	import Menu from './Menu.svelte';

	/** The most useful ways to narrow a list, with how much each would leave. */
	let {
		menus,
		facets,
		query,
		onsearch
	}: {
		menus: { field: string; label: string; names?: Record<string, string> }[];
		facets: Record<string, Facet[]>;
		query: string;
		onsearch: (q: string) => void;
	} = $props();
</script>

{#each menus as m (m.field)}
	{const picked = $derived(chosen(query, m.field))}
	{const name = $derived((v: string) => m.names?.[v] ?? v)}
	{const options = $derived.by(() => {
		const list = facets[m.field] ?? [];
		// What is chosen stays in the menu, even when nothing matches any more.
		return [
			...list,
			...picked.filter((v) => !list.some((o) => o.value === v)).map((value) => ({ value, count: 0 }))
		];
	})}
	<Menu label={m.label} align="start" class={`btn small${picked.length ? '' : ' quiet'}`}>
		{#snippet button()}
			<span>
				{m.label}{picked.length ? `: ${picked.length > 2 ? picked.length : picked.map(name).join(', ')}` : ''}
			</span>
			<ChevronDown size={13} aria-hidden="true" />
		{/snippet}
		<div class="options">
			{#each options as o (o.value)}
				<label>
					<input
						type="checkbox"
						checked={picked.includes(o.value)}
						onchange={(e) =>
							onsearch(
								choose(
									query,
									m.field,
									e.currentTarget.checked ? [...picked, o.value] : picked.filter((v) => v !== o.value)
								)
							)}
					/>
					<span class="grow clip">{name(o.value)}</span>
					<span class="muted small num">{f.n(o.count)}</span>
				</label>
			{:else}
				<p class="muted small">Nothing to choose from.</p>
			{/each}
		</div>
		{#if picked.length}
			<hr />
			<button type="button" onclick={() => onsearch(choose(query, m.field, []))}>Clear</button>
		{/if}
	</Menu>
{/each}

<style>
	.options {
		max-height: 340px;
		overflow-y: auto;
	}
	label {
		display: flex;
		align-items: center;
		gap: 9px;
		min-width: 220px;
		padding: 5px 9px;
		border-radius: 3px;
		cursor: pointer;
	}
	label:hover {
		background: var(--wash);
	}
	p {
		padding: 6px 9px;
	}
</style>
