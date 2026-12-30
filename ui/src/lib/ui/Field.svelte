<script lang="ts">
	import type { Snippet } from 'svelte';

	/** A label, what goes in, and what to know about it. */
	let {
		label,
		hint,
		error,
		optional = false,
		children
	}: {
		label: string;
		hint?: string;
		error?: string;
		optional?: boolean;
		children: Snippet<[{ id: string; described: string | undefined }]>;
	} = $props();
	const id = $props.id();
	const described = $derived(hint || error ? `${id}-hint` : undefined);
</script>

<div class="field">
	<label for={id}>
		{label}{#if optional}{' '}<span class="faint">(optional)</span>{/if}
	</label>
	{@render children({ id, described })}
	{#if error}
		<p class="small critical" id={described}>{error}</p>
	{:else if hint}
		<p class="small muted" id={described}>{hint}</p>
	{/if}
</div>

<style>
	.field {
		display: grid;
		gap: 5px;
		align-content: start;
	}
	label {
		font-size: 13px;
		font-weight: 500;
	}
</style>
