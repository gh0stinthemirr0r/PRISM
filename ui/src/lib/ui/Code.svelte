<script lang="ts">
	import Check from '@lucide/svelte/icons/check';
	import Copy from '@lucide/svelte/icons/copy';
	import { writeClipboard } from '#lib/api/client.ts';
	import { scrolls } from './scrolls.ts';

	/** Commands or configuration, to read or to take along. */
	let { text, height = '50vh' }: { text: string; height?: string } = $props();
	let copied = $state(false);

	async function copy() {
		await writeClipboard(text);
		copied = true;
		setTimeout(() => (copied = false), 1600);
	}
</script>

<div class="code">
	<pre style:max-height={height} {@attach scrolls}>{text}</pre>
	<button class="btn small icon" type="button" aria-label="Copy" title="Copy" onclick={copy}>
		{#if copied}<Check size={14} />{:else}<Copy size={14} />{/if}
	</button>
</div>

<style>
	.code {
		position: relative;
	}
	pre {
		padding: 10px 14px;
		overflow: auto;
		border-radius: var(--r);
		background: var(--well);
		font-size: 12.5px;
		line-height: 1.6;
	}
	.btn {
		position: absolute;
		top: 6px;
		right: 8px;
		background: var(--panel);
		opacity: 0;
	}
	.code:is(:hover, :focus-within) .btn {
		opacity: 1;
	}
</style>
