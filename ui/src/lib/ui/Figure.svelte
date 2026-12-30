<script lang="ts">
	import type { Snippet } from 'svelte';

	/** One number that matters, and where it leads. */
	let {
		label,
		value,
		detail,
		href,
		extra
	}: { label: string; value: string; detail?: string; href?: string; extra?: Snippet } = $props();
</script>

<svelte:element this={href ? 'a' : 'div'} class="figure" {href}>
	<span class="muted small">{label}</span>
	<span class="line"><strong>{value}</strong>{@render extra?.()}</span>
	{#if detail}<span class="muted small">{detail}</span>{/if}
</svelte:element>

<style>
	.figure {
		display: grid;
		align-content: start;
		gap: 1px;
		min-width: 128px;
		padding: 6px 14px 8px;
		border-radius: var(--r);
		text-decoration: none;
	}
	a.figure:hover {
		background: var(--wash);
	}
	.line {
		display: flex;
		align-items: center;
		gap: 10px;
	}
	strong {
		font-size: 25px;
		font-weight: 600;
		line-height: 1.2;
		letter-spacing: -0.015em;
	}
</style>
