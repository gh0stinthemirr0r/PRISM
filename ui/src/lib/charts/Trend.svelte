<script lang="ts">
	import type { TrendPoint } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import { tip } from '#lib/state/tip.svelte.ts';

	/**
	 * One value over time. The latest one is written out, the rest is under the pointer,
	 * and days that the simulated network made up are drawn dashed.
	 */
	let {
		points,
		label,
		height = 120,
		max,
		format = (v: number) => `${f.round(v)}%`
	}: {
		points: TrendPoint[];
		label: string;
		height?: number;
		max?: number;
		format?: (v: number) => string;
	} = $props();

	let width = $state(400);
	let at = $state<number | null>(null);
	const pad = { top: 10, right: 46, bottom: 20, left: 4 };

	const times = $derived(points.map((p) => Date.parse(p.day)));
	const range = $derived.by(() => {
		const values = points.map((p) => p.value);
		const low = Math.min(...values);
		const high = Math.max(...values);
		const room = Math.max((high - low) * 0.25, 2);
		return [Math.max(0, low - room), Math.min(max ?? Infinity, high + room)] as const;
	});
	const x = (i: number) => {
		const [a, b] = [times[0] ?? 0, times.at(-1) ?? 1];
		return pad.left + ((times[i]! - a) / Math.max(1, b - a)) * (width - pad.left - pad.right);
	};
	const y = (v: number) =>
		pad.top + (1 - (v - range[0]) / Math.max(0.001, range[1] - range[0])) * (height - pad.top - pad.bottom);
	const path = (from: number, to: number) =>
		points
			.slice(from, to)
			.map((p, i) => `${i ? 'L' : 'M'}${x(from + i).toFixed(1)} ${y(p.value).toFixed(1)}`)
			.join('');
	const real = $derived.by(() => {
		const first = points.findIndex((p) => !p.simulated);
		return first < 0 ? points.length : first;
	});
	const last = $derived(points.at(-1));

	function near(e: PointerEvent) {
		const box = (e.currentTarget as Element).getBoundingClientRect();
		const px = e.clientX - box.left;
		let best = 0;
		for (let i = 1; i < points.length; i++) if (Math.abs(x(i) - px) < Math.abs(x(best) - px)) best = i;
		at = best;
		const p = points[best];
		if (p)
			tip.show(e, format(p.value), [
				f.date(p.day),
				...(p.simulated ? ['Made up by the simulated network'] : [])
			]);
	}
</script>

{#if points.length > 1}
	<div bind:clientWidth={width}>
		<svg
			{width}
			{height}
			role="img"
			aria-label="{label}: from {format(points[0]!.value)} on {f.date(points[0]!.day)} to {format(
				last!.value
			)} on {f.date(last!.day)}"
			onpointermove={near}
			onpointerleave={() => {
				at = null;
				tip.hide();
			}}
		>
			<line
				x1={pad.left}
				x2={width - pad.right}
				y1={height - pad.bottom}
				y2={height - pad.bottom}
				class="axis"
			/>
			<path d={path(0, real + 1)} class="line guess" />
			<path d={path(real, points.length)} class="line" />
			{#if at !== null && points[at]}
				<line x1={x(at)} x2={x(at)} y1={pad.top} y2={height - pad.bottom} class="cross" />
				<circle cx={x(at)} cy={y(points[at]!.value)} r="4" />
			{:else}
				<circle cx={x(points.length - 1)} cy={y(last!.value)} r="4" />
			{/if}
			<text x={width - pad.right + 8} y={y(last!.value) + 4} class="now">{format(last!.value)}</text>
			<text x={pad.left} y={height - 5}>{f.date(points[0]!.day)}</text>
			<text x={width - pad.right} y={height - 5} text-anchor="end">{f.date(last!.day)}</text>
		</svg>
	</div>
{:else}
	<p class="muted small">A line appears once there are two days of data.</p>
{/if}

<style>
	svg {
		display: block;
	}
	.line {
		fill: none;
		stroke: var(--c1);
		stroke-width: 2;
		stroke-linejoin: round;
	}
	.guess {
		stroke-dasharray: 3 3;
		stroke-width: 1.6;
	}
	.axis {
		stroke: var(--line);
	}
	.cross {
		stroke: var(--line-strong);
	}
	circle {
		fill: var(--c1);
		stroke: var(--panel);
		stroke-width: 2;
	}
	text {
		fill: var(--faint);
		font-size: 11px;
	}
	.now {
		fill: var(--ink);
		font-size: 13px;
		font-weight: 600;
	}
</style>
