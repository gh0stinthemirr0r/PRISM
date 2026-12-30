<script lang="ts">
	import { app } from '#lib/state/app.svelte.ts';
	import type { Shape } from './lenses.ts';
	import { swatch } from './plate.ts';

	/** The mark a lens uses for one of its keys. */
	let { shape, color }: { shape: Shape; color: string } = $props();
	let canvas = $state<HTMLCanvasElement>();

	$effect(() => {
		app.tick('theme');
		if (canvas) swatch(canvas, shape, color);
	});
</script>

<canvas bind:this={canvas} aria-hidden="true"></canvas>

<style>
	canvas {
		display: block;
		flex: none;
	}
</style>
