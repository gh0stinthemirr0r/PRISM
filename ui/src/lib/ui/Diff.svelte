<script lang="ts">
	import type { ConfigDiff } from '#lib/api/types.ts';
	import { scrolls } from './scrolls.ts';

	/** What changes in a configuration, each line under the section it belongs to. */
	let { diff, height = '60vh' }: { diff: ConfigDiff; height?: string } = $props();
	const LIMIT = 1500;
	let all = $state(false);
	const marks = { add: '+', remove: '−', context: ' ' } as const;
	const lines = $derived.by(() => {
		const out: { key: string; op: 'add' | 'remove' | 'context' | 'path'; text: string; depth: number }[] = [];
		for (const [i, s] of diff.sections.entries()) {
			s.path.forEach((p, d) => out.push({ key: `${i}p${d}`, op: 'path', text: p, depth: d }));
			s.lines.forEach((l, k) => out.push({ key: `${i}l${k}`, op: l.op, text: l.text, depth: s.path.length }));
		}
		return out;
	});
	const shown = $derived(all ? lines : lines.slice(0, LIMIT));
</script>

{#if diff.sections.length}
	<div class="diff mono" style:max-height={height} {@attach scrolls}>
		{#each shown as l (l.key)}
			<div class={l.op}>
				<span class="mark" aria-hidden="true">
					{l.op === 'path' ? '' : marks[l.op]}
				</span>{#if l.op === 'add' || l.op === 'remove'}<span class="sr">
						{l.op === 'add' ? 'added' : 'removed'}
					</span>{/if}<span class="text" style:padding-left="{l.depth}ch">{l.text}</span>
			</div>
		{/each}
		{#if shown.length < lines.length}
			<button class="btn quiet small" type="button" onclick={() => (all = true)}>
				Show {lines.length - shown.length} more lines
			</button>
		{/if}
	</div>
{:else}
	<p class="muted">Nothing differs.</p>
{/if}

<style>
	.diff {
		padding: 8px 0;
		overflow: auto;
		border-radius: var(--r);
		background: var(--well);
		font-size: 12.5px;
		line-height: 1.6;
	}
	.diff > div {
		display: flex;
		padding: 0 14px 0 8px;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	.mark {
		flex: none;
		width: 18px;
		text-align: center;
		color: var(--muted);
		user-select: none;
	}
	.add {
		background: var(--add);
	}
	.remove {
		background: var(--remove);
	}
	.path {
		color: var(--muted);
	}
	.context {
		color: var(--faint);
	}
</style>
