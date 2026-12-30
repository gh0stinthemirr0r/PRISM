<script lang="ts">
	import { goto } from '$app/navigation';
	import type { WallDevice, WallPort } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import { openPort, portsWith } from '#lib/links.ts';
	import { selection } from '#lib/state/selection.svelte.ts';
	import { tip } from '#lib/state/tip.svelte.ts';
	import Choice from '#lib/ui/Choice.svelte';
	import State from '#lib/ui/State.svelte';
	import { LENSES, vlanLens } from './lenses.ts';
	import { extent, fit } from './plate.ts';
	import Plate from './Plate.svelte';
	import Swatch from './Swatch.svelte';

	/**
	 * Every port of the network at once. The same picture answers different questions
	 * depending on the lens; the legend carries the numbers and dims everything else.
	 */
	let {
		devices,
		lens = $bindable('status'),
		single = false
	}: {
		devices: WallDevice[];
		lens?: string;
		/** One switch on its own page, which says everything else already. */
		single?: boolean;
	} = $props();

	let only = $state<number | null>(null);
	let vlan = $state(0);
	let wall = $state<HTMLDivElement>();
	let marquee = $state.raw<{ x: number; y: number; w: number; h: number }>();
	const plates: Record<number, ReturnType<typeof Plate> | undefined> = $state({});

	const vlans = $derived.by(() => {
		const count = new Map<number, number>();
		for (const d of devices) for (const p of d.ports) if (p[7]) count.set(p[7], (count.get(p[7]) ?? 0) + 1);
		return [...count].sort((a, b) => b[1] - a[1]);
	});
	const current = $derived(
		lens === 'vlan'
			? vlanLens(vlan || (vlans[0]?.[0] ?? 1))
			: (LENSES.find((l) => l.id === lens) ?? LENSES[0]!)
	);
	const total = $derived(devices.reduce((sum, d) => sum + d.ports.length, 0));
	let width = $state(0);
	const widest = $derived(
		devices.reduce(
			(most, d) => {
				const e = extent(d.ports);
				return e.ports + e.gaps > most.ports + most.gaps ? e : most;
			},
			{ ports: 1, gaps: 0 }
		)
	);
	const { size, columns } = $derived(
		single
			? {
					size: {
						cell: Math.max(9, Math.min(22, Math.floor((width - 60 - widest.gaps * 6) / widest.ports) - 3)),
						gap: 3
					},
					columns: 1
				}
			: fit(width, widest, total)
	);
	const counts = $derived.by(() => {
		const out = current.keys.map(() => 0);
		for (const d of devices)
			for (const p of d.ports) {
				const k = current.of(p);
				if (k >= 0) out[k]!++;
			}
		return out;
	});
	const sites = $derived.by(() => {
		const out = new Map<string, WallDevice[]>();
		for (const d of devices) (out.get(d.site) ?? out.set(d.site, []).get(d.site)!).push(d);
		return [...out];
	});
	const options = [
		...LENSES.map((l) => ({ value: l.id, label: l.label, title: l.help })),
		{ value: 'vlan', label: 'VLAN', title: 'Where is a VLAN?' }
	];

	function describe(p: WallPort): string[] {
		const lines = [`${f.STATUS[p[1]]}, ${f.ROLE[p[2]].toLowerCase()}`];
		if (p[1] === 'not-connected')
			lines.push(p[6] >= 0 ? `Idle for ${f.days(p[6])}` : 'Idle for an unknown time');
		if (p[1] === 'connected' && p[9]) lines.push(`${f.speed(p[9])}, ${p[10]}% busy`);
		const more = [p[7] ? `VLAN ${p[7]}` : '', p[8] ? `${f.decimal(p[8])} W` : ''].filter(Boolean);
		if (more.length) lines.push(more.join(', '));
		if (p[5] && p[5] !== 'info') lines.push(`${f.SEVERITY[p[5]]} problem`);
		return lines;
	}

	function pick(d: WallDevice, p: WallPort, e: MouseEvent) {
		if (e.ctrlKey || e.metaKey || e.shiftKey) selection.toggle(d.id, p[0], d.hostname);
		else openPort(d.id, p[0]);
	}

	// Drag across the wall to pick many ports.
	let from: { x: number; y: number; id: number } | undefined;
	let dragged = false;
	function down(e: PointerEvent) {
		dragged = false;
		if (e.button === 0 && e.pointerType === 'mouse') from = { x: e.clientX, y: e.clientY, id: e.pointerId };
	}
	function move(e: PointerEvent) {
		if (!from) return;
		const w = Math.abs(e.clientX - from.x);
		const h = Math.abs(e.clientY - from.y);
		if (!marquee && w + h < 8) return;
		if (!marquee) wall?.setPointerCapture(from.id);
		tip.hide();
		marquee = { x: Math.min(e.clientX, from.x), y: Math.min(e.clientY, from.y), w, h };
	}
	function up(e: PointerEvent) {
		from = undefined;
		if (!marquee) return;
		dragged = true;
		const r = new DOMRect(marquee.x, marquee.y, marquee.w, marquee.h);
		marquee = undefined;
		if (!e.ctrlKey && !e.metaKey && !e.shiftKey) selection.clear();
		for (const d of devices)
			for (const p of plates[d.id]?.inside(r) ?? []) selection.add(d.id, p[0], d.hostname);
	}
</script>

<div class="lenses">
	<Choice bind:value={lens} {options} label="Lens" onchange={() => (only = null)} />
	{#if lens === 'vlan'}
		<select class="input pick" bind:value={vlan} aria-label="VLAN" onchange={() => (only = null)}>
			{#each vlans as [id, count] (id)}<option value={id}>VLAN {id} ({f.ports(count)})</option>{/each}
		</select>
	{/if}
</div>

<ul class="legend" aria-label={current.help}>
	{#each current.keys as k, i (k.label)}
		<li>
			<button
				type="button"
				aria-pressed={only === i}
				title="Show only these"
				onclick={() => (only = only === i ? null : i)}
			>
				<Swatch shape={k.shape} color={k.color} />
				<span class="count">{f.n(counts[i] ?? 0)}</span>
				<span class="muted">{k.label}</span>
			</button>
			{#if only === i}<a
					class="small"
					href={portsWith(single && devices[0] ? `device:"${devices[0].hostname}" ${k.query}` : k.query)}
				>
					List them
				</a>{/if}
		</li>
	{/each}
</ul>

<!-- The wall is a picture. Everything on it is also in the port table, which every legend entry links to. -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
	bind:this={wall}
	bind:clientWidth={width}
	class="wall"
	style:--columns={columns}
	onpointerdown={down}
	onpointermove={move}
	onpointerup={up}
	onpointercancel={() => (from = marquee = undefined)}
	onclickcapture={(e) => {
		if (dragged) e.stopPropagation();
		dragged = false;
	}}
>
	{#each sites as [site, members] (site)}
		<section>
			{#if !single}<h3>{site || 'No site'}</h3>{/if}
			<div class="plates">
				{#each members as d (d.id)}
					<div class="device">
						{#if !single}<a class="small mono" href="/devices/{d.id}" draggable="false">{d.hostname}</a>{/if}
						{#if d.data !== 'current' && !single}
							<span class="small"><State tone={f.TONE.data[d.data]} label={f.DATA[d.data]} /></span>
						{/if}
						{#if d.ports.length}
							<Plate
								bind:this={plates[d.id]}
								device={d}
								lens={current}
								{only}
								{size}
								onport={(p, e) => pick(d, p, e)}
								onhover={(p, e) =>
									p && !marquee ? tip.show(e, `${d.hostname} ${p[0]}`, describe(p)) : tip.hide()}
							/>
						{:else}
							<button class="blank small muted" type="button" onclick={() => goto(`/devices/${d.id}`)}>
								No ports read yet
							</button>
						{/if}
					</div>
				{/each}
			</div>
		</section>
	{/each}
</div>

{#if marquee}
	<div
		class="marquee"
		style:left="{marquee.x}px"
		style:top="{marquee.y}px"
		style:width="{marquee.w}px"
		style:height="{marquee.h}px"
	></div>
{/if}

<style>
	.lenses {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 8px;
		padding: 10px 12px 0;
	}
	.pick {
		width: auto;
		height: 28px;
	}
	.legend {
		display: flex;
		flex-wrap: wrap;
		gap: 2px 6px;
		padding: 8px 12px 10px;
		border-bottom: 1px solid var(--line);
	}
	.legend li {
		display: flex;
		align-items: center;
		gap: 6px;
	}
	.legend button {
		display: flex;
		align-items: center;
		gap: 7px;
		padding: 3px 9px;
		border-radius: var(--r);
	}
	.legend button:hover {
		background: var(--wash);
	}
	.legend [aria-pressed='true'] {
		background: var(--press);
	}
	.count {
		font-size: 17px;
		font-weight: 600;
	}
	.wall {
		padding: 14px 20px 18px;
		user-select: none;
		touch-action: pan-y;
	}
	section + section {
		margin-top: 18px;
	}
	h3 {
		margin-bottom: 8px;
		font-weight: 500;
		color: var(--muted);
	}
	.plates {
		display: grid;
		grid-template-columns: repeat(var(--columns), minmax(0, 1fr));
		gap: 14px 26px;
	}
	.device {
		display: grid;
		grid-template-columns: auto 1fr;
		align-content: start;
		align-items: baseline;
		gap: 3px 10px;
	}
	.device a {
		/* As high as a finger needs, without moving anything. */
		margin-block: -4px;
		padding-block: 4px;
		text-decoration: none;
		white-space: nowrap;
	}
	.device a:hover {
		text-decoration: underline;
	}
	.device > :global(canvas),
	.blank {
		grid-column: 1 / -1;
		margin-left: -2px;
	}
	.blank {
		padding: 8px 14px;
		border: 1px dashed var(--line-strong);
		border-radius: 3px;
	}
	.marquee {
		position: fixed;
		z-index: 40;
		border: 1px solid var(--focus);
		background: color-mix(in srgb, var(--focus) 14%, transparent);
		pointer-events: none;
	}
</style>
