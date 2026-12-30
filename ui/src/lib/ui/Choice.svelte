<script lang="ts" generics="T extends string">
	/** A few options that are all worth seeing. */
	let {
		value = $bindable(),
		options,
		label,
		onchange
	}: {
		value: T;
		options: readonly { value: T; label: string; title?: string; count?: string }[];
		label: string;
		onchange?: (v: T) => void;
	} = $props();
	const name = $props.id();
</script>

<div class="choice" role="radiogroup" aria-label={label}>
	{#each options as o (o.value)}
		<label title={o.title} class={{ on: o.value === value }}>
			<input
				class="sr"
				type="radio"
				{name}
				value={o.value}
				checked={o.value === value}
				onchange={() => {
					value = o.value;
					onchange?.(o.value);
				}}
			/>
			{o.label}
			{#if o.count !== undefined}<span class="faint num">{o.count}</span>{/if}
		</label>
	{/each}
</div>

<style>
	.choice {
		display: flex;
		flex-wrap: wrap;
		gap: 2px;
	}
	label {
		position: relative;
		display: inline-flex;
		align-items: center;
		gap: 6px;
		height: 28px;
		padding: 0 10px;
		border-radius: var(--r);
		font-size: 13px;
		color: var(--muted);
		cursor: pointer;
		white-space: nowrap;
	}
	label:hover {
		color: var(--ink);
		background: var(--wash);
	}
	.on {
		color: var(--ink);
		background: var(--press);
		font-weight: 500;
	}
	.on .faint {
		color: var(--muted);
	}
	label:has(:focus-visible) {
		outline: 2px solid var(--focus);
		outline-offset: 1px;
	}
</style>
