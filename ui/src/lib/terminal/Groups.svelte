<script lang="ts" generics="T extends { id: number }">
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import type { Snippet } from 'svelte';
	import { SvelteSet } from 'svelte/reactivity';
	import { n } from '#lib/format.ts';

	/** Rows under headings that open and close. */
	let {
		groups,
		usual,
		row,
		empty
	}: {
		groups: [string, T[]][];
		/** Whether a group is open as long as nobody has touched it. */
		usual: (group: string) => boolean;
		row: Snippet<[T]>;
		empty: Snippet;
	} = $props();
	const toggled = new SvelteSet<string>();
</script>

{#each groups as [group, items] (group)}
	{const open = $derived(usual(group) !== toggled.has(group))}
	<h3>
		<button
			type="button"
			class="group small"
			aria-expanded={open}
			onclick={() => (toggled.has(group) ? toggled.delete(group) : toggled.add(group))}
		>
			<span class={['turn', { open }]}><ChevronRight size={13} aria-hidden="true" /></span>
			<span class="grow clip">{group}</span>
			<span class="faint num">{n(items.length)}</span>
		</button>
	</h3>
	{#if open}
		<ul>
			{#each items as item (item.id)}<li>{@render row(item)}</li>{/each}
		</ul>
	{/if}
{:else}
	<p class="muted none">{@render empty()}</p>
{/each}

<style>
	.group {
		display: flex;
		align-items: center;
		gap: 5px;
		width: 100%;
		padding: 7px 8px 4px 4px;
		font-weight: 500;
		color: var(--muted);
	}
	.group:hover {
		color: var(--ink);
	}
	.turn {
		display: grid;
		transition: transform 0.12s;
	}
	.turn.open {
		transform: rotate(90deg);
	}
	li {
		display: flex;
		align-items: center;
		border-radius: var(--r);
	}
	li:hover {
		background: var(--wash);
	}
	/* What can be done with a row stays out of the way until somebody is there. */
	li > :global(.btn) {
		opacity: 0;
	}
	li:is(:hover, :focus-within) > :global(.btn),
	li > :global(.btn[aria-pressed='true']) {
		opacity: 1;
		background: none;
	}
	.none {
		padding: 14px 8px;
	}
</style>
