<script lang="ts">
	import type { Snippet } from 'svelte';

	/** Nothing here, why, and what would change that. */
	let { title, detail, children }: { title: string; detail?: string; children?: Snippet } = $props();
</script>

<div class="empty">
	<p class="title">{title}</p>
	{#if detail}<p class="muted">{detail}</p>{/if}
	{#if children}<div class="row wrap">{@render children()}</div>{/if}
</div>

<style>
	.empty {
		display: grid;
		justify-items: center;
		gap: 6px;
		padding: 40px 24px;
		text-align: center;
	}
	.title {
		font-weight: 500;
	}
	.empty > p {
		max-width: 52ch;
	}
	.row {
		justify-content: center;
		margin-top: 10px;
	}
</style>
