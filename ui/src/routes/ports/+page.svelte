<script lang="ts">
	import { page } from '$app/state';
	import type { PortRow } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import { openPort, setParams } from '#lib/links.ts';
	import { live } from '#lib/state/live.svelte.ts';
	import { pages } from '#lib/state/pages.svelte.ts';
	import { selection } from '#lib/state/selection.svelte.ts';
	import ColumnMenu from '#lib/ui/ColumnMenu.svelte';
	import { columns as choice } from '#lib/ui/columns.svelte.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import ExportMenu from '#lib/ui/ExportMenu.svelte';
	import Facets from '#lib/ui/Facets.svelte';
	import Head from '#lib/ui/Head.svelte';
	import QueryInput from '#lib/ui/QueryInput.svelte';
	import State from '#lib/ui/State.svelte';
	import Table, { type Column } from '#lib/ui/Table.svelte';
	import Views from '#lib/ui/Views.svelte';

	const query = $derived(page.url.searchParams.get('q') ?? '');
	const sort = $derived(page.url.searchParams.get('sort') ?? 'device');
	const descending = $derived(page.url.searchParams.get('desc') === '1');
	const rows = pages('ports.list', () => ({ query, sort, descending }), 'estate', 'policy', 'settings');
	const fields = live('query.fields', () => null);
	const key = (r: PortRow) => `${r.deviceId}:${r.port}`;

	const search = (q: string) => setParams({ q });
	const EXAMPLES: [string, string][] = [
		['status:not-connected idle>90 role:access', 'Access ports nobody has used for three months'],
		['site:HQ identity:non-compliant', 'Ports at HQ without 802.1X'],
		['neighbor:AP watts>15', 'Access points that draw a lot of power'],
		['vlan:20,30 -status:connected', 'Free ports in two VLANs'],
		['mac:0050.56', 'Where a kind of network card is plugged in']
	];
	const MENUS = [
		{ field: 'status', label: 'Status', names: f.STATUS },
		{ field: 'role', label: 'Role', names: f.ROLE },
		{ field: 'reclaim', label: 'Reclaim', names: f.RECLAIM },
		{ field: 'identity', label: '802.1X', names: f.IDENTITY },
		{ field: 'severity', label: 'Problems', names: f.SEVERITY },
		{ field: 'site', label: 'Site' }
	];

	const all: Column<PortRow>[] = [
		{ id: 'port', label: 'Port', width: 200, sort: 'device', cell: port },
		{
			id: 'description',
			label: 'Description',
			width: 170,
			grow: true,
			sort: 'description',
			cell: description
		},
		{ id: 'status', label: 'Status', width: 130, sort: 'status', cell: status },
		{ id: 'role', label: 'Role', width: 130, sort: 'role', cell: role },
		{ id: 'vlan', label: 'VLAN', width: 74, num: true, sort: 'vlan', cell: vlan },
		{ id: 'speed', label: 'Speed', width: 88, num: true, down: true, sort: 'speed', cell: speed },
		{ id: 'idle', label: 'Idle', width: 96, num: true, down: true, sort: 'idle', cell: idle },
		{ id: 'reclaim', label: 'Reclaim', width: 150, sort: 'reclaim', cell: reclaim },
		{ id: 'identity', label: '802.1X', width: 112, sort: 'identity', cell: identity },
		{ id: 'severity', label: 'Problem', width: 180, down: true, sort: 'severity', cell: issue },
		{ id: 'neighbor', label: 'Connected to', width: 150, sort: 'neighbor', cell: neighbor },
		{ id: 'site', label: 'Site', width: 130, extra: true, sort: 'site', cell: site },
		{ id: 'watts', label: 'PoE', width: 80, num: true, down: true, extra: true, sort: 'watts', cell: watts },
		{ id: 'macs', label: 'MACs', width: 72, num: true, down: true, extra: true, sort: 'macs', cell: macs },
		{ id: 'util', label: 'Load', width: 72, num: true, down: true, extra: true, sort: 'util', cell: util },
		{
			id: 'failing',
			label: 'Failed rules',
			width: 96,
			num: true,
			down: true,
			extra: true,
			sort: 'failing',
			cell: failing
		}
	];
	const shown = choice('ports', () => all);

	function pick(list: PortRow[], on: boolean) {
		for (const r of list) {
			if (on) selection.add(r.deviceId, r.port, r.device);
			else selection.remove(r.deviceId, r.port);
		}
	}
</script>

{#snippet port(r: PortRow)}<a
		class="mono"
		href="?port={encodeURIComponent(key(r))}"
		onclick={(e) => {
			e.preventDefault();
			void openPort(r.deviceId, r.port);
		}}
	>
		{r.device} <strong>{r.port}</strong>
	</a>{/snippet}
{#snippet description(r: PortRow)}<span title={r.description}>{r.description ?? ''}</span>{/snippet}
{#snippet status(r: PortRow)}<State tone={f.TONE.status[r.status]} label={f.STATUS[r.status]} />{/snippet}
{#snippet role(r: PortRow)}{f.ROLE[r.role]}{/snippet}
{#snippet vlan(r: PortRow)}{r.trunk ? '' : (r.vlan ?? '')}{/snippet}
{#snippet speed(r: PortRow)}{r.status === 'connected' ? f.speed(r.speed) : ''}{/snippet}
{#snippet idle(r: PortRow)}
	{#if r.status !== 'connected'}
		{#if r.idleDays === null}<span class="faint">Unknown</span>{:else}{r.idleBound === 'at-least'
				? '≥ '
				: ''}{f.days(r.idleDays)}{/if}
	{/if}
{/snippet}
{#snippet reclaim(r: PortRow)}{#if r.reclaim !== 'not-applicable' && r.status !== 'connected'}{f.RECLAIM[
			r.reclaim
		]}{/if}{/snippet}
{#snippet identity(r: PortRow)}{#if r.identity !== 'not-applicable'}<State
			tone={f.TONE.identity[r.identity]}
			label={f.IDENTITY[r.identity]}
		/>{/if}{/snippet}
{#snippet issue(r: PortRow)}{#if r.severity && r.issue}<State
			tone={f.TONE.severity[r.severity]}
			label={r.issue}
		/>{/if}{/snippet}
{#snippet neighbor(r: PortRow)}{r.neighbor ?? ''}{/snippet}
{#snippet site(r: PortRow)}{r.site}{/snippet}
{#snippet watts(r: PortRow)}{r.watts ? `${f.decimal(r.watts)} W` : ''}{/snippet}
{#snippet macs(r: PortRow)}{r.macs || ''}{/snippet}
{#snippet util(r: PortRow)}{r.util === null ? '' : `${f.decimal(r.util)}%`}{/snippet}
{#snippet failing(r: PortRow)}{r.failing || ''}{/snippet}

<div class="page full">
	<Head title="Ports">
		<Views
			page="ports"
			view={{ query, sort, descending }}
			onopen={(v) => setParams({ q: v.query, sort: v.sort, desc: v.descending ? '1' : null })}
		/>
		<ColumnMenu {all} chosen={shown} />
		<ExportMenu kind="ports" {query} />
	</Head>
	<div class="row wrap">
		<QueryInput
			value={query}
			onsearch={search}
			fields={fields.data?.ports ?? []}
			facets={rows.facets}
			error={rows.error}
			placeholder="Search ports: a name, a MAC address, or status:not-connected idle>90"
			examples={EXAMPLES}
		/>
	</div>
	<div class="row wrap facets">
		<Facets menus={MENUS} facets={rows.facets} {query} onsearch={search} />
		<span class="grow"></span>
		<span class="muted num">{f.ports(rows.total)}</span>
	</div>
	<div class="panel table">
		<Table
			label="Ports"
			columns={shown.visible}
			{rows}
			{key}
			{sort}
			{descending}
			onsort={(s, d) => setParams({ sort: s, desc: d ? '1' : null })}
			onrow={(r) => openPort(r.deviceId, r.port)}
			current={page.url.searchParams.get('port') ?? undefined}
			picked={(r) => selection.has(r.deviceId, r.port)}
			onpick={pick}
			selected={selection.size}
			onclear={() => selection.clear()}
			{query}
		>
			{#snippet empty()}
				{#if query}
					<Empty
						title="No port matches"
						detail="Remove a part of the search, or check a value in the menus above."
					>
						<button class="btn" type="button" onclick={() => search('')}>Clear the search</button>
					</Empty>
				{:else}
					<Empty title="No ports yet" detail="Ports appear once PRISM has read a switch.">
						<a class="btn" href="/devices">Go to devices</a>
					</Empty>
				{/if}
			{/snippet}
		</Table>
	</div>
</div>

<style>
	.facets {
		gap: 4px;
	}
	.table {
		flex: 1;
		min-height: 200px;
		overflow: hidden;
	}
	strong {
		font-weight: 600;
	}
</style>
