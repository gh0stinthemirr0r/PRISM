<script lang="ts">
	import type { Snippet } from 'svelte';
	import { action } from '#lib/state/live.svelte.ts';
	import Dialog from './Dialog.svelte';
	import Problem from './Problem.svelte';

	/** Asks once more. The button says what it does. */
	let {
		open = $bindable(),
		title,
		verb,
		work,
		danger = true,
		children
	}: {
		open: boolean;
		title: string;
		verb: string;
		work: () => Promise<unknown>;
		/** Something is lost, or real equipment changes. */
		danger?: boolean;
		children: Snippet;
	} = $props();
	const go = action(async () => {
		await work();
		open = false;
	});
</script>

<Dialog bind:open {title} width={440} onclose={go.clear}>
	<div class="stack wide">
		{@render children()}
		<Problem error={go.error} compact />
	</div>
	{#snippet footer()}
		<button class="btn quiet" type="button" onclick={() => (open = false)}>Cancel</button>
		<button
			class="btn {danger ? 'danger' : 'primary'}"
			type="button"
			aria-busy={go.busy}
			onclick={() => go.run()}
		>
			{verb}
		</button>
	{/snippet}
</Dialog>
