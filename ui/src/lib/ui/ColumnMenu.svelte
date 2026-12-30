<script lang="ts" generics="R">
	import Columns3 from '@lucide/svelte/icons/columns-3';
	import type { columns } from './columns.svelte.ts';
	import Menu from './Menu.svelte';
	import type { Column } from './Table.svelte';

	let { all, chosen }: { all: Column<R>[]; chosen: ReturnType<typeof columns<R>> } = $props();
</script>

<Menu label="Columns" class="btn icon">
	{#snippet button()}<Columns3 size={15} />{/snippet}
	{#each all.slice(1) as c (c.id)}
		<label>
			<input type="checkbox" checked={chosen.isOn(c)} onchange={() => chosen.toggle(c)} />
			{c.label}
		</label>
	{/each}
</Menu>

<style>
	label {
		display: flex;
		align-items: center;
		gap: 9px;
		padding: 5px 9px;
		border-radius: 3px;
		font-size: 13px;
		cursor: pointer;
	}
	label:hover {
		background: var(--wash);
	}
</style>
