<script lang="ts">
	import Field from '#lib/ui/Field.svelte';

	/** A passphrase, typed twice because nobody can read it back. The form checks both. */
	let {
		value = $bindable(),
		label,
		hint
	}: { value: string; label: string; hint: (min: number) => string } = $props();
	const MIN = 10;
	let again = $state('');
	// No complaint while the second one is still being typed.
	const wrong = $derived(value.startsWith(again) ? undefined : 'This is not the same.');
</script>

<Field {label} hint={hint(MIN)}>
	{#snippet children({ id, described })}
		<input
			{id}
			class="input"
			type="password"
			required
			minlength={MIN}
			autocomplete="new-password"
			aria-describedby={described}
			bind:value
		/>
	{/snippet}
</Field>
<Field label="Once more" error={wrong}>
	{#snippet children({ id, described })}
		<input
			{id}
			class="input"
			type="password"
			required
			autocomplete="new-password"
			aria-describedby={described}
			aria-invalid={wrong ? 'true' : undefined}
			bind:value={again}
			{@attach (node) => node.setCustomValidity(again === value ? '' : 'This is not the same.')}
		/>
	{/snippet}
</Field>
