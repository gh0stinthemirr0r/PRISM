<script lang="ts">
	import type { Explanation } from '#lib/api/types.ts';

	/** The lines that decide a rule, so nobody has to take PRISM's word for it. */
	let { explanation }: { explanation: Explanation } = $props();
	const WORDS = {
		found: ['good', 'Found'],
		missing: ['critical', 'Missing'],
		negated: ['critical', 'Turned off'],
		forbidden: ['critical', 'Must not be there']
	} as const;
</script>

<ul class="evidence">
	{#each explanation.evidence.slice(0, 40) as e, i (i)}
		<li>
			<span class="small {WORDS[e.kind][0]}">{WORDS[e.kind][1]}</span>
			<code>{e.text}</code>
			{#if e.source}<span class="small faint">{e.source}</span>{/if}
		</li>
	{:else}
		<li class="muted small">
			{explanation.outcome === 'unknown'
				? 'The configuration has not been read, so nothing can be said.'
				: 'No single line decides this.'}
		</li>
	{/each}
	{#if explanation.evidence.length > 40}<li class="muted small">
			and {explanation.evidence.length - 40} more
		</li>{/if}
</ul>

<style>
	.evidence {
		display: grid;
		gap: 3px;
		padding: 8px 10px;
		border-radius: var(--r);
		background: var(--well);
	}
	li {
		display: grid;
		grid-template-columns: 78px minmax(0, 1fr) auto;
		gap: 8px;
		align-items: baseline;
	}
	li.muted {
		display: block;
	}
	code {
		overflow-wrap: anywhere;
		font-size: 12.5px;
	}
</style>
