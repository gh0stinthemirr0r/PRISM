<script lang="ts">
	import TriangleAlert from '@lucide/svelte/icons/triangle-alert';
	import type { Snippet } from 'svelte';
	import type { Failure } from '#lib/api/types.ts';
	import { scrolls } from './scrolls.ts';

	/** What went wrong and what to do next. The technical part is there for whoever wants it. */
	let {
		error,
		compact = false,
		unfolded = false,
		children
	}: {
		error:
			(Pick<Failure, 'message' | 'hint' | 'detail'> & Partial<Pick<Failure, 'reference'>>) | undefined | null;
		compact?: boolean;
		/** Show the technical part from the start, where it is what people came for. */
		unfolded?: boolean;
		children?: Snippet;
	} = $props();
</script>

{#if error}
	<div class={['problem', { compact }]} role="alert">
		<TriangleAlert size={16} aria-hidden="true" />
		<div class="grow">
			<p class="message">{error.message}</p>
			{#if error.hint}<p class="muted">{error.hint}</p>{/if}
			{#if error.reference}
				<p class="muted">Reference <code>{error.reference}</code>, also in PRISM's log</p>
			{/if}
			{#if error.detail}
				<details open={unfolded}>
					<summary class="muted small">Details</summary>
					<pre {@attach scrolls}>{error.detail}</pre>
				</details>
			{/if}
			{@render children?.()}
		</div>
	</div>
{/if}

<style>
	.problem {
		display: flex;
		gap: 10px;
		padding: 12px 14px;
		border: 1px solid color-mix(in srgb, var(--critical) 55%, var(--line));
		border-radius: var(--r);
		background: color-mix(in srgb, var(--critical) 8%, var(--panel));
	}
	.compact {
		padding: 8px 10px;
		font-size: 13px;
	}
	.problem > :global(svg) {
		margin-top: 2px;
		color: var(--critical-ink);
	}
	.message {
		font-weight: 500;
	}
	summary {
		margin-top: 4px;
		cursor: pointer;
	}
	pre {
		margin-top: 6px;
		padding: 8px;
		max-height: 220px;
		overflow: auto;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
		font-size: 12px;
		background: var(--well);
		border-radius: 3px;
	}
</style>
