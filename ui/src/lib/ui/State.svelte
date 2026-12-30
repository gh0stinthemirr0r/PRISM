<script lang="ts">
	import type { Tone } from '#lib/format.ts';

	/** A state: a shape and color, and always a word. */
	let { tone, label, title }: { tone: Tone; label: string; title?: string } = $props();
</script>

<span class="state {tone}" {title}>
	<svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
		{#if tone === 'good'}
			<circle cx="5" cy="5" r="4" />
		{:else if tone === 'warn'}
			<path d="M5 .8 9.4 9H.6Z" />
		{:else if tone === 'serious'}
			<path d="M5 .4 9.6 5 5 9.6.4 5Z" />
		{:else if tone === 'critical'}
			<path d="M1 1h8v8H1Z" />
		{:else}
			<circle cx="5" cy="5" r="3.4" fill="none" stroke-width="1.6" />
		{/if}
	</svg>
	{label}
</span>

<style>
	.state {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		white-space: nowrap;
		/* The mark carries the color. Words stay readable. */
		color: var(--ink);
	}
	svg {
		fill: var(--tone);
		stroke: var(--tone);
		stroke-width: 0;
	}
	.good {
		--tone: var(--good);
	}
	.warn {
		--tone: var(--warn);
	}
	.serious {
		--tone: var(--serious);
	}
	.critical {
		--tone: var(--critical);
	}
	.quiet {
		--tone: var(--faint);
		color: var(--muted);
	}
	.live {
		--tone: var(--focus);
	}
	.live svg {
		animation: beat 1.4s ease-in-out infinite;
	}
	@keyframes beat {
		50% {
			opacity: 0.35;
		}
	}
</style>
