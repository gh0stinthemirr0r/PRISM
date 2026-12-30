<script lang="ts">
	import * as f from '#lib/format.ts';
	import Row from './Row.svelte';

	/** A setting that is a whole number within limits. */
	let {
		value = $bindable(),
		label,
		hint,
		unit = '',
		min,
		max
	}: { value: number; label: string; hint?: string; unit?: string; min: number; max: number } = $props();
	const error = $derived(
		Number.isInteger(value) && value >= min && value <= max
			? undefined
			: `Enter a number from ${f.n(min)} to ${f.n(max)}.`
	);
</script>

<Row {label} {hint} {error}>
	{#snippet children({ id, described })}
		<input
			{id}
			class="input num"
			type="number"
			required
			{min}
			{max}
			step="1"
			aria-describedby={described}
			aria-invalid={error ? 'true' : undefined}
			bind:value
		/>
		{#if unit}<span class="muted">{unit}</span>{/if}
	{/snippet}
</Row>

<style>
	input {
		flex: none;
		width: 110px;
	}
</style>
