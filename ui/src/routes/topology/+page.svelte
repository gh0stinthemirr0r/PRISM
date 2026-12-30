<script lang="ts">
	import X from '@lucide/svelte/icons/x';
	import { tick } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import type { TopologyLink } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import { setParams } from '#lib/links.ts';
	import { live } from '#lib/state/live.svelte.ts';
	import { local } from '#lib/state/local.svelte.ts';
	import { terminals } from '#lib/terminal/terminals.svelte.ts';
	import { cutOff, graph, single } from '#lib/topology/graph.ts';
	import Map from '#lib/topology/Map.svelte';
	import Choice from '#lib/ui/Choice.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Head from '#lib/ui/Head.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import Table, { type Column } from '#lib/ui/Table.svelte';

	type Lens = 'speed' | 'load' | 'single';
	const params = $derived(page.url.searchParams);
	const lens = $derived((params.get('lens') as Lens) ?? 'speed');
	const list = $derived(params.get('view') === 'list');
	const chosen = $derived(params.get('device'));
	let text = $state('');
	let map = $state<ReturnType<typeof Map>>();
	let key = $state(0);

	const topology = live('estate.topology', () => null, 'estate');
	const nodes = $derived(topology.data?.nodes ?? []);
	const links = $derived(topology.data?.links ?? []);
	const net = $derived(graph(nodes, links));
	const alone = $derived(single(net));
	const byId = $derived(new globalThis.Map(nodes.map((n) => [n.id, n])));
	const name = (id: string) => byId.get(id)?.name ?? id;

	const node = $derived(chosen ? byId.get(chosen) : undefined);
	const near = $derived(
		node
			? [...(net.get(node.id) ?? [])].sort(
					(a, b) => b.link.speed - a.link.speed || name(a.id).localeCompare(name(b.id))
				)
			: []
	);
	const lost = $derived(node ? cutOff(net, node.id) : []);
	const affected = $derived(new Set(lost));

	const words = $derived(text.trim().toLowerCase());
	const found = $derived(
		words
			? new Set(
					nodes
						.filter((n) => `${n.name} ${n.platform ?? ''} ${n.site}`.toLowerCase().includes(words))
						.map((n) => n.id)
				)
			: undefined
	);

	/** How busy a link is, in five steps. */
	const LOAD = [
		[20, 'var(--h1)', 'Under 20%'],
		[40, 'var(--h2)', '20 to 40%'],
		[60, 'var(--h3)', '40 to 60%'],
		[80, 'var(--h4)', '60 to 80%'],
		[Infinity, 'var(--h5)', 'Over 80%']
	] as const;
	function color(l: TopologyLink): string | undefined {
		if (lens === 'load') return l.util === null ? undefined : LOAD.find(([top]) => l.util! < top)![1];
		if (lens === 'single') return alone.has(l) ? 'var(--c2)' : undefined;
		return undefined;
	}

	type Row = TopologyLink & { a: string; b: string };
	let sort = $state('util');
	let descending = $state(true);
	const rows = $derived.by(() => {
		const out: Row[] = links
			.map((l) => ({ ...l, a: name(l.from), b: name(l.to) }))
			.filter((r) => !found || found.has(r.from) || found.has(r.to));
		const by: Record<string, (x: Row, y: Row) => number> = {
			a: (x, y) => x.a.localeCompare(y.a, 'en', { numeric: true }),
			b: (x, y) => x.b.localeCompare(y.b, 'en', { numeric: true }),
			speed: (x, y) => x.speed - y.speed,
			util: (x, y) => (x.util ?? -1) - (y.util ?? -1)
		};
		out.sort((x, y) => (descending ? -1 : 1) * by[sort]!(x, y) || by.a!(x, y));
		return out;
	});
	const table = local(
		() => (topology.data ? rows : undefined),
		() => [sort, descending, words]
	);
	const isAlone = (r: Row) => [...alone].some((l) => l.from === r.from && l.to === r.to);
	const columns: Column<Row>[] = [
		{ id: 'a', label: 'From', width: 160, sort: 'a', cell: from },
		{ id: 'b', label: 'To', width: 160, sort: 'b', cell: to },
		{ id: 'speed', label: 'Speed', width: 100, sort: 'speed', down: true, num: true, cell: speed },
		{ id: 'util', label: 'Busy', width: 90, sort: 'util', down: true, num: true, cell: util },
		{ id: 'cables', label: 'Cables', width: 320, grow: true, cell: cables },
		{ id: 'note', label: 'Notes', width: 220, cell: note }
	];

	async function search() {
		const first = found?.values().next().value;
		if (!first) return;
		await setParams({ device: first });
		await tick();
		map?.show(first);
	}
	const choose = (id: string | null) => void setParams({ device: id });
	/** From one neighbor to the next, along the cable. */
	function follow(id: string) {
		choose(id);
		map?.show(id);
	}
</script>

{#snippet from(r: Row)}<button class="link mono" type="button" onclick={() => choose(r.from)}>
		{r.a}
	</button>{/snippet}
{#snippet to(r: Row)}<button class="link mono" type="button" onclick={() => choose(r.to)}>
		{r.b}
	</button>{/snippet}
{#snippet speed(r: Row)}{f.speed(r.speed)}{/snippet}
{#snippet util(r: Row)}{r.util === null ? '' : `${f.round(r.util)}%`}{/snippet}
{#snippet cables(r: Row)}<span class="mono small clip" title={r.cables.join('\n')}>
		{r.cables.join(', ')}
	</span>{/snippet}
{#snippet note(r: Row)}<span class="muted small">
		{isAlone(r) ? 'No alternative' : ''}{isAlone(r) && r.oneSided ? ', ' : ''}{r.oneSided
			? 'only one end reports it'
			: ''}
	</span>{/snippet}

<div class="whole">
	<div class="top">
		<Head title="Topology">
			<Choice
				value={list ? 'list' : 'map'}
				label="Show as"
				onchange={(v) => setParams({ view: v === 'list' ? v : null })}
				options={[
					{ value: 'map', label: 'Map' },
					{ value: 'list', label: 'List' }
				]}
			/>
		</Head>
		<Problem error={topology.error} />
		<div class="row wrap">
			<form
				onsubmit={(e) => {
					e.preventDefault();
					void search();
				}}
			>
				<input
					class="input"
					type="search"
					placeholder="Find a device, model or site"
					aria-label="Find a device, model or site"
					bind:value={text}
				/>
			</form>
			{#if !list}
				<Choice
					value={lens}
					label="Color of the links"
					onchange={(v) => setParams({ lens: v === 'speed' ? null : v })}
					options={[
						{ value: 'speed', label: 'Speed' },
						{ value: 'load', label: 'Load' },
						{ value: 'single', label: 'No alternative', count: f.n(alone.size) }
					]}
				/>
			{/if}
			<span class="muted small grow end">
				{#if found}{f.plural(found.size, 'device')} found{:else}{f.plural(nodes.length, 'device')}, {f.plural(
						links.length,
						'link'
					)}, as CDP and LLDP report them{/if}
			</span>
		</div>
	</div>
	<div class="stage">
		{#if topology.data && !nodes.length}
			<div class="pad">
				<Empty
					title="No links are known yet"
					detail="PRISM learns them from CDP and LLDP when it reads your switches."
				/>
			</div>
		{:else if list}
			<Table
				label="Links"
				{columns}
				rows={table}
				key={(r) => `${r.from} ${r.to}`}
				{sort}
				{descending}
				onsort={(s, d) => {
					sort = s;
					descending = d;
				}}
				onrow={(r) => choose(r.from)}
			>
				{#snippet empty()}<Empty title="No link matches" />{/snippet}
			</Table>
		{:else if nodes.length}
			<Map
				bind:this={map}
				{nodes}
				{links}
				{color}
				{found}
				chosen={node?.id ?? null}
				{affected}
				clear={key + 10}
				onchoose={choose}
			/>
			<div class="legend small muted" bind:offsetHeight={key}>
				{#if lens === 'load'}
					{#each LOAD as [, tone, label] (label)}<span><i style:background={tone}></i>{label}</span>{/each}
				{:else if lens === 'single'}
					<span>
						<i style:background="var(--c2)"></i>One cable, and nothing else connects what is behind it
					</span>
				{:else}
					<span><i class="thin"></i>{f.speed(1000)}</span><span><i></i>{f.speed(10_000)}</span><span>
						<i class="thick"></i>{f.speed(100_000)} and more
					</span>
				{/if}
				<span><b class="square"></b>Could not be read</span>
				<span><b class="dashed"></b>Seen as a neighbor only</span>
			</div>
		{/if}
		{#if node}
			<aside aria-label={node.name}>
				<header class="row">
					<h2 class="mono grow">{node.name}</h2>
					<button class="btn quiet icon small" type="button" aria-label="Close" onclick={() => choose(null)}>
						<X size={16} />
					</button>
				</header>
				<p class="muted small">{node.platform ?? 'Unknown model'}, {node.site}</p>
				{#if node.deviceId !== null}
					<div class="row">
						<button class="btn small" type="button" onclick={() => goto(`/devices/${node.deviceId}`)}>
							Open
						</button>
						<button
							class="btn small"
							type="button"
							onclick={() => terminals.openDevice(node.deviceId!, node.name)}
						>
							Terminal
						</button>
					</div>
				{:else}
					<p class="small">
						PRISM does not manage this device. It knows it only because a switch names it as a neighbor. <a
							href="/sources?add=devices"
						>
							Add it
						</a>
					</p>
				{/if}
				<section>
					<h3>If it goes down</h3>
					{#if lost.length}
						<p class="critical">
							{f.plural(lost.length, 'device')}
							{lost.length === 1 ? 'loses' : 'lose'} the network
						</p>
						<p class="hosts">
							{#each lost.slice(0, 24) as id (id)}<button
									class="link mono small"
									type="button"
									onclick={() => follow(id)}
								>
									{name(id)}
								</button>{/each}
							{#if lost.length > 24}<span class="muted small">and {f.n(lost.length - 24)} more</span>{/if}
						</p>
					{:else}
						<p class="muted">Every other device keeps a way through, as far as the known links tell.</p>
					{/if}
				</section>
				<section>
					<h3>{f.plural(near.length, 'neighbor')}</h3>
					<ul>
						{#each near as { id, link } (id)}
							<li>
								<div class="row">
									<button class="link mono grow" type="button" onclick={() => follow(id)}>{name(id)}</button>
									<span class="num small">{f.speed(link.speed)}</span>
								</div>
								<p class="muted small">
									{#each link.cables as c (c)}<span class="mono line">
											{link.from === node.id ? c : c.split(' ↔ ').reverse().join(' ↔ ')}
										</span>{/each}
									{#if link.util !== null}{f.round(link.util)}% busy{/if}{#if alone.has(link)}{link.util ===
										null
											? ''
											: ', '}no alternative{/if}{#if link.oneSided}<span class="line">
											Only one end reports it
										</span>{/if}
								</p>
							</li>
						{/each}
					</ul>
				</section>
			</aside>
		{/if}
	</div>
</div>

<style>
	.whole {
		display: flex;
		flex-direction: column;
		height: 100%;
	}
	.top {
		display: grid;
		gap: 10px;
		padding: 16px 20px 12px;
	}
	form .input {
		width: 280px;
	}
	.end {
		flex-basis: 260px;
		text-align: right;
	}
	.stage {
		position: relative;
		display: flex;
		flex: 1;
		min-height: 0;
		border-top: 1px solid var(--line);
	}
	.stage > :global(.frame) {
		flex: 1;
		min-width: 0;
	}
	.legend {
		position: absolute;
		bottom: 14px;
		left: 14px;
		display: flex;
		flex-wrap: wrap;
		gap: 4px 16px;
		max-width: calc(100% - 80px);
		padding: 6px 12px;
		border: 1px solid var(--line);
		border-radius: var(--r);
		background: var(--panel);
		pointer-events: none;
	}
	.legend span {
		display: inline-flex;
		align-items: center;
		gap: 6px;
	}
	.legend i {
		width: 18px;
		height: 3px;
		border-radius: 2px;
		background: var(--p-ring);
	}
	.legend .thin {
		height: 1.5px;
	}
	.legend .thick {
		height: 5px;
	}
	.square {
		width: 9px;
		height: 9px;
		background: var(--critical);
	}
	.dashed {
		width: 16px;
		height: 10px;
		border: 1px dashed var(--muted);
		border-radius: 2px;
	}
	aside {
		display: grid;
		align-content: start;
		gap: 12px;
		flex: none;
		width: 320px;
		padding: 14px 16px 40px;
		border-left: 1px solid var(--line);
		background: var(--panel);
		overflow-y: auto;
	}
	aside h2 {
		font-size: 16px;
	}
	aside h3 {
		margin-bottom: 4px;
	}
	.hosts {
		display: flex;
		flex-wrap: wrap;
		gap: 2px 12px;
		margin-top: 4px;
	}
	aside li {
		padding: 7px 0;
		border-top: 1px solid var(--line);
	}
	.line {
		display: block;
	}
	@media (max-width: 900px) {
		aside {
			position: absolute;
			inset: 0 0 0 auto;
			box-shadow: var(--shadow);
		}
	}
</style>
