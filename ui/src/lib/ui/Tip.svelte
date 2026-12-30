<script lang="ts">
	import { tip } from '#lib/state/tip.svelte.ts';

	let width = $state(0);
	let height = $state(0);
	const x = $derived(tip.at ? Math.max(8, Math.min(tip.at.x + 14, innerWidth - width - 8)) : 0);
	const y = $derived(
		tip.at ? (tip.at.y + 18 + height > innerHeight ? tip.at.y - height - 10 : tip.at.y + 18) : 0
	);
</script>

{#if tip.at}
	<div
		class="tip"
		bind:offsetWidth={width}
		bind:offsetHeight={height}
		style:left="{x}px"
		style:top="{y}px"
		aria-hidden="true"
	>
		<strong>{tip.at.title}</strong>
		{#each tip.at.lines as line, i (i)}<span>{line}</span>{/each}
	</div>
{/if}

<style>
	.tip {
		position: fixed;
		z-index: 80;
		display: grid;
		max-width: 320px;
		padding: 7px 10px;
		font-size: 12px;
		line-height: 1.5;
		color: var(--muted);
		background: var(--raised);
		border-radius: 5px;
		box-shadow: var(--shadow);
		pointer-events: none;
	}
	strong {
		font-weight: 600;
		color: var(--ink);
	}
</style>
