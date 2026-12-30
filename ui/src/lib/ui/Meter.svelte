<script lang="ts">
	/** A share of a whole, beside the figure that says it. */
	let {
		value,
		max = 100,
		tone = 'var(--c1)',
		width = 72
	}: { value: number; max?: number; tone?: string; width?: number } = $props();
	const share = $derived(max > 0 ? Math.min(1, Math.max(0, value / max)) : 0);
</script>

<span class="meter" style:width="{width}px" style:--tone={tone} aria-hidden="true">
	<span style:width="{share * 100}%"></span>
</span>

<style>
	.meter {
		display: inline-block;
		flex: none;
		height: 6px;
		border-radius: 3px;
		background: color-mix(in srgb, var(--tone) 22%, var(--panel));
		overflow: hidden;
	}
	.meter span {
		display: block;
		height: 100%;
		border-radius: 3px;
		background: var(--tone);
	}
</style>
