<script lang="ts">
	/** One yes or no, with room for what it means. */
	let {
		checked = $bindable(),
		label,
		hint,
		disabled = false,
		onchange
	}: {
		checked: boolean;
		label: string;
		hint?: string;
		disabled?: boolean;
		onchange?: (v: boolean) => void;
	} = $props();
</script>

<label class={['check', { disabled }]}>
	<input type="checkbox" bind:checked {disabled} onchange={() => onchange?.(checked)} />
	<span>
		{label}
		{#if hint}<span class="muted small">{hint}</span>{/if}
	</span>
</label>

<style>
	.check {
		display: flex;
		gap: 9px;
		cursor: pointer;
	}
	.disabled {
		cursor: default;
		opacity: 0.6;
	}
	input {
		margin-top: 2px;
	}
	.small {
		display: block;
	}
</style>
