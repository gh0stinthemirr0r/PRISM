<script lang="ts">
	/** White light in, a spectrum out. */
	let { size = 22 }: { size?: number } = $props();
	const rays = ['--c8', '--c2', '--c4', '--c6', '--c1', '--c7'];
</script>

<svg width={size} height={size} viewBox="0 0 24 24" aria-hidden="true">
	<path d="M0 14.6 8.2 11.6" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" />
	{#each rays as ray, i (ray)}
		<path d="M13.4 {10.4 + i * 0.5} 24 {8.2 + i * 2.05}" stroke="var({ray})" stroke-width="1.35" />
	{/each}
	<path
		d="M11 3.2 19.6 19H2.4Z"
		fill="var(--panel)"
		fill-opacity="0.55"
		stroke="currentColor"
		stroke-width="1.5"
		stroke-linejoin="round"
	/>
</svg>
