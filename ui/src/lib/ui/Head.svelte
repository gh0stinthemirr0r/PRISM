<script lang="ts">
	import type { Snippet } from 'svelte';

	/** The top of a page: what it is, and the things to do there. */
	let { title, note, children }: { title: string; note?: string; children?: Snippet } = $props();
</script>

<svelte:head><title>{title} · PRISM</title></svelte:head>
<header>
	<div class="grow">
		<h1>{title}</h1>
		{#if note}<p class="muted">{note}</p>{/if}
	</div>
	{#if children}<div class="row wrap">{@render children()}</div>{/if}
</header>

<style>
	header {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: 10px 16px;
		min-height: 36px;
	}
	p {
		margin-top: 2px;
		max-width: 110ch;
	}
</style>
