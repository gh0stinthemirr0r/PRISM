<script lang="ts">
	import Maximize from '@lucide/svelte/icons/maximize';
	import Minus from '@lucide/svelte/icons/minus';
	import Plus from '@lucide/svelte/icons/plus';
	import { untrack } from 'svelte';
	import type { TopologyLink, TopologyNode } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import { tip } from '#lib/state/tip.svelte.ts';
	import { layout, line, NODE } from './layout.ts';

	/** The network as a map. Drag to move, turn the wheel to zoom. */
	let {
		nodes,
		links,
		color,
		found,
		chosen,
		affected,
		clear = 0,
		onchoose
	}: {
		nodes: readonly TopologyNode[];
		links: readonly TopologyLink[];
		/** What color a link has. Its thickness is always its speed. */
		color: (l: TopologyLink) => string | undefined;
		/** Devices that match the search. The others step back. */
		found?: ReadonlySet<string>;
		chosen: string | null;
		/** Devices that lose the network when the chosen one goes down. */
		affected: ReadonlySet<string>;
		/** Room to leave at the bottom, for the key that lies over the map. */
		clear?: number;
		onchoose: (id: string | null) => void;
	} = $props();

	let width = $state(0);
	let height = $state(0);
	const map = $derived(
		layout(
			nodes,
			links,
			untrack(() => (height ? width / height : 1.6))
		)
	);
	let view = $state.raw({ x: 0, y: 0, k: 1 });
	let moved = $state(false);
	let dragging = $state(false);
	/** Too far away to read a device: sites only. */
	const far = $derived(view.k < 0.34);

	const EDGE = 20;
	const whole = $derived(
		map.w && width ? Math.min(1.25, (width - 2 * EDGE) / map.w, (height - 2 * EDGE - clear) / map.h) : 1
	);
	function fit() {
		moved = false;
		view = {
			k: whole,
			x: (width - map.w * whole) / 2,
			y: Math.max(EDGE, (height - clear - map.h * whole) / 2)
		};
	}
	$effect(() => {
		void [width, height, map, clear];
		if (!untrack(() => moved)) untrack(fit);
	});

	function zoom(by: number, x = width / 2, y = height / 2) {
		const k = Math.max(whole * 0.7, Math.min(3, view.k * by));
		view = { k, x: x - ((x - view.x) / view.k) * k, y: y - ((y - view.y) / view.k) * k };
		moved = true;
	}
	const move = (x: number, y: number) => {
		view = { ...view, x: view.x + x, y: view.y + y };
		moved = true;
	};
	/** Bring a device to the middle, near enough to read. */
	export function show(id: string) {
		const n = map.nodes.get(id);
		if (!n) return;
		const k = Math.max(view.k, 0.9);
		view = { k, x: width / 2 - (n.x + NODE.w / 2) * k, y: height / 2 - (n.y + NODE.h / 2) * k };
		moved = true;
	}

	function wheel(el: SVGSVGElement) {
		const turn = (e: WheelEvent) => {
			e.preventDefault();
			const box = el.getBoundingClientRect();
			if (e.ctrlKey || Math.abs(e.deltaY) >= Math.abs(e.deltaX))
				zoom(Math.exp(-e.deltaY * 0.0014), e.clientX - box.left, e.clientY - box.top);
			else move(-e.deltaX, 0);
		};
		el.addEventListener('wheel', turn, { passive: false });
		return () => el.removeEventListener('wheel', turn);
	}
	let from: { x: number; y: number; far: number } | undefined;
	function keys(e: KeyboardEvent) {
		const by: Record<string, () => void> = {
			ArrowLeft: () => move(80, 0),
			ArrowRight: () => move(-80, 0),
			ArrowUp: () => move(0, 80),
			ArrowDown: () => move(0, -80),
			'+': () => zoom(1.25),
			'=': () => zoom(1.25),
			'-': () => zoom(0.8),
			'0': fit,
			Escape: () => onchoose(null)
		};
		const go = by[e.key];
		if (!go || e.ctrlKey || e.metaKey || e.altKey) return;
		e.preventDefault();
		go();
	}

	/** Only what is on screen is drawn, so a large network stays quick. */
	const seen = $derived.by(() => {
		const [x1, y1] = [-view.x / view.k, -view.y / view.k];
		return { x1, y1, x2: x1 + width / view.k, y2: y1 + height / view.k };
	});
	const boxes = $derived(
		map.boxes.filter((b) => b.x < seen.x2 && b.x + b.w > seen.x1 && b.y < seen.y2 && b.y + b.h > seen.y1)
	);
	const near = $derived(
		far
			? []
			: [...map.nodes.values()].filter(
					(n) => n.x < seen.x2 && n.x + NODE.w > seen.x1 && n.y < seen.y2 && n.y + NODE.h > seen.y1
				)
	);
	const lines = $derived(
		links.flatMap((link) => {
			const [a, b] = [map.nodes.get(link.from), map.nodes.get(link.to)];
			if (!a || !b || (far && a.node.site === b.node.site)) return [];
			if (
				Math.min(a.x, b.x) > seen.x2 ||
				Math.max(a.x, b.x) + NODE.w < seen.x1 ||
				Math.min(a.y, b.y) > seen.y2 ||
				Math.max(a.y, b.y) + NODE.h < seen.y1
			)
				return [];
			return [{ link, a, b, d: line(a, b) }];
		})
	);
	const thick = (speed: number) =>
		speed >= 100_000 ? 5 : speed >= 40_000 ? 4 : speed >= 10_000 ? 2.6 : speed >= 1000 ? 1.4 : 1;
	const quiet = (id: string) =>
		(found !== undefined && !found.has(id)) ||
		(chosen !== null && affected.size > 0 && id !== chosen && !affected.has(id));
	const touches = (l: TopologyLink) => l.from === chosen || l.to === chosen;

	function about(e: PointerEvent, l: TopologyLink, a: string, b: string) {
		tip.show(e, `${a} – ${b}`, [
			f.speed(l.speed) + (l.util === null ? '' : `, ${f.round(l.util)}% busy`),
			...l.cables.slice(0, 6),
			...(l.cables.length > 6 ? [`and ${l.cables.length - 6} more`] : []),
			...(l.oneSided ? ['Only one end reports this link'] : [])
		]);
	}
</script>

<div class="map" bind:clientWidth={width} bind:clientHeight={height}>
	<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
	<svg
		{width}
		{height}
		class={{ dragging }}
		role="application"
		aria-label="Map of {f.plural(nodes.length, 'device')} and {f.plural(
			links.length,
			'link'
		)}. Arrow keys move it, plus and minus zoom, 0 shows everything. The list has the same links as text."
		tabindex="0"
		{@attach wheel}
		onkeydown={keys}
		onpointerdown={(e) => {
			if (e.button !== 0) return;
			from = { x: e.clientX, y: e.clientY, far: 0 };
		}}
		onpointermove={(e) => {
			if (!from) return;
			const [x, y] = [e.clientX - from.x, e.clientY - from.y];
			from.far += Math.abs(x) + Math.abs(y);
			if (!dragging && from.far > 4) {
				dragging = true;
				e.currentTarget.setPointerCapture(e.pointerId);
				tip.hide();
			}
			if (dragging) move(x, y);
			from.x = e.clientX;
			from.y = e.clientY;
		}}
		onpointerup={(e) => {
			if (from && !dragging)
				onchoose((e.target as Element).closest('[data-id]')?.getAttribute('data-id') ?? null);
			from = undefined;
			dragging = false;
		}}
		onpointercancel={() => {
			from = undefined;
			dragging = false;
		}}
	>
		<g transform="translate({view.x} {view.y}) scale({view.k})">
			{#each boxes as b (b.site)}
				<g class="site">
					<rect x={b.x} y={b.y} width={b.w} height={b.h} rx="8" />
					{#if far && b.w * view.k > b.site.length * 7}
						<text x={b.x + b.w / 2} y={b.y + b.h / 2} text-anchor="middle" style:font-size="{13 / view.k}px">
							{b.site}
						</text>
						<text
							x={b.x + b.w / 2}
							y={b.y + b.h / 2 + 16 / view.k}
							text-anchor="middle"
							class="count"
							style:font-size="{12 / view.k}px"
						>
							{b.devices}
						</text>
					{:else if !far}
						<text x={b.x + 14} y={b.y + 22}>{b.site}</text>
					{/if}
				</g>
			{/each}
			{#each lines as { link, a, b, d } (link)}
				<g
					class={[
						'link',
						{
							chosen: touches(link),
							quiet:
								!touches(link) &&
								(quiet(link.from) || quiet(link.to) || (chosen !== null && affected.size === 0))
						}
					]}
					role="presentation"
					onpointermove={(e) => !dragging && about(e, link, a.node.name, b.node.name)}
					onpointerleave={() => tip.hide()}
				>
					<path {d} class="hit" />
					<path
						{d}
						style:stroke={color(link)}
						style:stroke-width={thick(link.speed)}
						stroke-dasharray={link.oneSided ? '6 5' : undefined}
					/>
				</g>
			{/each}
			{#each near as { node, x, y } (node.id)}
				<g
					class={[
						'node',
						{
							unmanaged: node.deviceId === null,
							chosen: node.id === chosen,
							affected: affected.has(node.id),
							quiet: quiet(node.id)
						}
					]}
					data-id={node.id}
					transform="translate({x} {y})"
				>
					<rect width={NODE.w} height={NODE.h} rx="4" />
					<text x="10" y="17" class="name">
						{node.name.length > 17 ? `${node.name.slice(0, 16)}…` : node.name}
					</text>
					<text x="10" y="31" class="platform">
						{(node.platform ?? 'Unknown model').replace(/^cisco /i, '').slice(0, 20)}
					</text>
					{#if node.data === 'failed' || node.data === 'never'}
						<path d="M{NODE.w - 17} 8h8v8h-8Z" class="bad"><title>Could not be read</title></path>
					{:else if node.data === 'stale' || node.data === 'failing'}
						<path d="M{NODE.w - 13} 8l4.4 8.2h-8.8Z" class="old"><title>Old data</title></path>
					{/if}
				</g>
			{/each}
		</g>
	</svg>
	<div class="zoom">
		<button class="btn icon" type="button" aria-label="Closer" title="Closer (+)" onclick={() => zoom(1.35)}>
			<Plus size={16} />
		</button>
		<button
			class="btn icon"
			type="button"
			aria-label="Further away"
			title="Further away (-)"
			onclick={() => zoom(0.74)}
		>
			<Minus size={16} />
		</button>
		<button
			class="btn icon"
			type="button"
			aria-label="Show everything"
			title="Show everything (0)"
			onclick={fit}
		>
			<Maximize size={15} />
		</button>
	</div>
</div>

<style>
	.map {
		position: relative;
		flex: 1;
		min-width: 0;
		min-height: 0;
		overflow: hidden;
		background: var(--well);
	}
	svg {
		display: block;
	}
	.map > svg {
		position: absolute;
		inset: 0;
		cursor: grab;
		touch-action: none;
		user-select: none;
	}
	.map > svg.dragging {
		cursor: grabbing;
	}
	.map > svg:focus-visible {
		outline-offset: -2px;
	}
	.site rect {
		fill: var(--panel);
		stroke: var(--line);
	}
	text {
		fill: var(--ink);
		font-size: 13px;
	}
	.site text {
		fill: var(--muted);
		font-weight: 500;
	}
	.site .count {
		fill: var(--faint);
		font-weight: 400;
	}
	path {
		fill: none;
		stroke: var(--p-ring);
	}
	.hit {
		stroke: transparent;
		stroke-width: 14;
	}
	.link:hover path:not(.hit),
	.link.chosen path:not(.hit) {
		stroke: var(--ink);
	}
	/* The box itself stays opaque, or the lines behind it would show. */
	.link.quiet,
	.node.quiet :is(text, path) {
		opacity: 0.3;
	}
	.node {
		cursor: pointer;
	}
	.node rect {
		fill: var(--raised);
		stroke: var(--line-strong);
	}
	.node.quiet rect {
		fill: var(--panel);
		stroke: var(--line);
	}
	.node:hover rect {
		stroke: var(--muted);
	}
	.node .name {
		font-family: var(--mono);
		font-size: 13px;
	}
	.node .platform {
		fill: var(--muted);
		font-size: 11px;
	}
	.unmanaged rect {
		fill: var(--panel);
		stroke-dasharray: 4 3;
	}
	.node.chosen rect {
		stroke: var(--ink);
		stroke-width: 2;
	}
	.node.affected rect {
		stroke: var(--critical);
		stroke-width: 2;
	}
	.bad {
		fill: var(--critical);
		stroke: none;
	}
	.old {
		fill: var(--warn);
		stroke: none;
	}
	.zoom {
		position: absolute;
		right: 14px;
		bottom: 14px;
		display: grid;
		gap: 4px;
	}
	.zoom .btn {
		background: var(--panel);
	}
</style>
