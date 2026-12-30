<script lang="ts">
	import TriangleAlert from '@lucide/svelte/icons/triangle-alert';
	import { plural } from '#lib/format.ts';
	import Dialog from '#lib/ui/Dialog.svelte';
	import { scrolls } from '#lib/ui/scrolls.ts';
	import { terminals } from './terminals.svelte.ts';

	/** A pasted line runs at once, so more than one of them gets a look first. */
	const paste = $derived(terminals.paste);
	const why = $derived(new Map(paste?.warnings.map((w) => [w.line - 1, w.reason])));

	function send(run: boolean) {
		if (paste) terminals.type(paste.key, run ? `${paste.text}\n` : paste.text);
		terminals.paste = undefined;
	}
</script>

<Dialog
	bind:open={() => paste !== undefined, (v) => !v && (terminals.paste = undefined)}
	title={paste && paste.lines.length > 1 ? `Paste ${paste.lines.length} lines?` : 'Paste this?'}
	width={620}
>
	{#if paste}
		<div class="stack wide">
			{#if paste.warnings.length}
				<p>
					{plural(paste.warnings.length, 'line')} can interrupt service or cannot be undone. This goes straight
					to
					<strong>{terminals.tabs.find((t) => t.key === paste.key)?.title}</strong>, without a plan and
					without a way back.
				</p>
			{/if}
			<ol class="lines mono" {@attach scrolls}>
				{#each paste.lines.slice(0, 400) as line, i (i)}
					<li class={{ risky: why.has(i) }}>
						<span>{line || ' '}</span>
						{#if why.has(i)}<em class="small">
								<TriangleAlert size={12} aria-hidden="true" />
								{why.get(i)}
							</em>{/if}
					</li>
				{/each}
				{#if paste.lines.length > 400}<li class="muted">and {paste.lines.length - 400} more</li>{/if}
			</ol>
		</div>
	{/if}
	{#snippet footer()}
		<button class="btn quiet" type="button" onclick={() => (terminals.paste = undefined)}>Cancel</button>
		<button class="btn" type="button" onclick={() => send(false)}>Paste</button>
		<button
			class="btn {paste?.warnings.length ? 'danger' : 'primary'}"
			type="button"
			onclick={() => send(true)}
		>
			Paste and press Enter
		</button>
	{/snippet}
</Dialog>

<style>
	.lines {
		max-height: 46vh;
		padding: 8px 0;
		overflow: auto;
		border-radius: var(--r);
		background: var(--well);
		font-size: 13px;
	}
	li {
		display: flex;
		flex-wrap: wrap;
		gap: 2px 14px;
		padding: 0 12px;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	.risky {
		background: var(--remove);
	}
	em {
		display: inline-flex;
		align-items: center;
		gap: 5px;
		font-family: var(--sans);
		font-style: normal;
		color: var(--critical-ink);
	}
</style>
