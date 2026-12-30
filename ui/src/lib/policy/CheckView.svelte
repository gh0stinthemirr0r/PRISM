<script lang="ts">
	import type { Statement } from './check.ts';
	import Self from './CheckView.svelte';

	/** What a rule looks for, in words. */
	let { statement }: { statement: Statement } = $props();
</script>

<div class="statement">
	<p>
		{statement.text}
		{#if statement.code !== undefined}<code>{statement.code}</code>{/if}
		{statement.after ?? ''}
	</p>
	{#if statement.parts.length}
		<ul>
			{#each statement.parts as part, i (i)}<li><Self statement={part} /></li>{/each}
		</ul>
	{/if}
</div>

<style>
	code {
		padding: 1px 6px;
		border-radius: 3px;
		background: var(--well);
		overflow-wrap: anywhere;
	}
	ul {
		display: grid;
		gap: 5px;
		margin-top: 5px;
		padding-left: 14px;
		border-left: 1px solid var(--line-strong);
	}
</style>
