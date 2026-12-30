<script lang="ts">
	import type { WallDevice, WallPort } from '#lib/api/types.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { selection } from '#lib/state/selection.svelte.ts';
	import type { Lens } from './lenses.ts';
	import { draw, hit, layout, type Size } from './plate.ts';

	/** The front of one switch. */
	let {
		device,
		lens,
		only,
		size,
		focus = -1,
		onport,
		onhover
	}: {
		device: WallDevice;
		lens: Lens;
		only: number | null;
		size: Size;
		focus?: number;
		onport: (p: WallPort, e: MouseEvent) => void;
		onhover: (p: WallPort | null, e: PointerEvent) => void;
	} = $props();

	let canvas = $state<HTMLCanvasElement>();
	let visible = $state(false);
	const plate = $derived(layout(device.ports, size));
	const chosen = $derived.by(() => {
		if (selection.size === 0) return null;
		return new Set(device.ports.flatMap((p, i) => (selection.has(device.id, p[0]) ? [i] : [])));
	});

	// Only what is on screen gets drawn, so a thousand switches cost as much as twenty.
	$effect(() => {
		if (!canvas) return;
		const watch = new IntersectionObserver(([e]) => (visible = e?.isIntersecting ?? false), {
			rootMargin: '200px'
		});
		watch.observe(canvas);
		return () => watch.disconnect();
	});

	$effect(() => {
		app.tick('theme');
		if (!canvas || !visible) return;
		const style = getComputedStyle(canvas);
		draw(canvas, device.ports, plate, size, {
			lens,
			only,
			focus,
			selected: (at) => chosen?.has(at) ?? false,
			colors: (name) => style.getPropertyValue(name)
		});
	});

	const find = (e: MouseEvent) => device.ports[hit(plate, size, e.offsetX - 2, e.offsetY - 2)] ?? null;

	/** Which ports lie inside a rectangle on the page. */
	export function inside(r: DOMRect): WallPort[] {
		if (!canvas) return [];
		const at = canvas.getBoundingClientRect();
		if (at.right < r.left || at.left > r.right || at.bottom < r.top || at.top > r.bottom) return [];
		return plate.cells.flatMap((c) => {
			const x = at.left + 2 + c.x;
			const y = at.top + 2 + c.y;
			const p = device.ports[c.at];
			return p && x + size.cell > r.left && x < r.right && y + size.cell > r.top && y < r.bottom ? [p] : [];
		});
	}
</script>

<canvas
	bind:this={canvas}
	aria-hidden="true"
	style:width="{plate.width + 4}px"
	style:height="{plate.height + 4}px"
	onclick={(e) => {
		const p = find(e);
		if (p) onport(p, e);
	}}
	onpointermove={(e) => onhover(find(e), e)}
	onpointerleave={(e) => onhover(null, e)}
></canvas>

<style>
	canvas {
		display: block;
		cursor: pointer;
	}
</style>
