<script lang="ts">
	/** The shape of a trend, next to the number it leads to. */
	let { values, width = 90, height = 24 }: { values: number[]; width?: number; height?: number } = $props();
	const path = $derived.by(() => {
		const low = Math.min(...values);
		const span = Math.max(...values) - low || 1;
		return values
			.map(
				(v, i) =>
					`${i ? 'L' : 'M'}${((i / Math.max(1, values.length - 1)) * (width - 6) + 1).toFixed(1)} ${(height - 4 - ((v - low) / span) * (height - 8)).toFixed(1)}`
			)
			.join('');
	});
	const end = $derived(
		path
			.slice(path.lastIndexOf('L') + 1)
			.split(' ')
			.map(Number)
	);
</script>

{#if values.length > 1}
	<svg {width} {height} aria-hidden="true">
		<path d={path} />
		<circle cx={end[0]} cy={end[1]} r="2.5" />
	</svg>
{/if}

<style>
	path {
		fill: none;
		stroke: var(--p-quiet);
		stroke-width: 1.5;
		stroke-linejoin: round;
	}
	circle {
		fill: var(--c1);
	}
</style>
