<script lang="ts">
	import Plus from '@lucide/svelte/icons/plus';
	import RefreshCw from '@lucide/svelte/icons/refresh-cw';
	import { SvelteSet } from 'svelte/reactivity';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { call } from '#lib/api/client.ts';
	import type { DeviceRow } from '#lib/api/types.ts';
	import EditDevice from '#lib/device/EditDevice.svelte';
	import * as f from '#lib/format.ts';
	import { setParams } from '#lib/links.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { action, live } from '#lib/state/live.svelte.ts';
	import { pages } from '#lib/state/pages.svelte.ts';
	import ColumnMenu from '#lib/ui/ColumnMenu.svelte';
	import { columns as choice } from '#lib/ui/columns.svelte.ts';
	import Confirm from '#lib/ui/Confirm.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import ExportMenu from '#lib/ui/ExportMenu.svelte';
	import Facets from '#lib/ui/Facets.svelte';
	import Head from '#lib/ui/Head.svelte';
	import Meter from '#lib/ui/Meter.svelte';
	import QueryInput from '#lib/ui/QueryInput.svelte';
	import State from '#lib/ui/State.svelte';
	import Table, { type Column } from '#lib/ui/Table.svelte';
	import Views from '#lib/ui/Views.svelte';

	const query = $derived(page.url.searchParams.get('q') ?? '');
	const sort = $derived(page.url.searchParams.get('sort') ?? 'device');
	const descending = $derived(page.url.searchParams.get('desc') === '1');
	const rows = pages('devices.list', () => ({ query, sort, descending }), 'estate', 'policy', 'settings');
	const fields = live('query.fields', () => null);
	const search = (q: string) => setParams({ q });

	const picked = new SvelteSet<number>();
	let adding = $state(false);
	let removing = $state(false);

	const EXAMPLES: [string, string][] = [
		['data:failed,failing', 'Switches that could not be read'],
		['score<70 site:HQ', 'Switches at HQ that need work'],
		['version:16.*', 'A software release'],
		['security:weak', 'Switches that only offer outdated SSH'],
		['free<4', 'Almost no edge port left']
	];
	const MENUS = [
		{ field: 'site', label: 'Site' },
		{ field: 'role', label: 'Role' },
		{ field: 'os', label: 'System', names: f.OS },
		{ field: 'model', label: 'Model' },
		{ field: 'data', label: 'Data', names: f.DATA },
		{ field: 'security', label: 'SSH', names: f.POSTURE }
	];
	const all: Column<DeviceRow>[] = [
		{ id: 'device', label: 'Switch', width: 140, grow: true, sort: 'device', cell: device },
		{ id: 'site', label: 'Site', width: 134, sort: 'site', cell: site },
		{ id: 'address', label: 'Address', width: 116, sort: 'address', cell: address },
		{ id: 'model', label: 'Model', width: 144, sort: 'model', cell: model },
		{ id: 'version', label: 'Software', width: 134, sort: 'version', cell: version },
		{ id: 'data', label: 'Data', width: 134, sort: 'data', cell: data },
		{ id: 'score', label: 'Score', width: 64, num: true, sort: 'score', cell: score },
		{ id: 'used', label: 'Edge ports in use', width: 164, down: true, sort: 'used', cell: used },
		{
			id: 'reclaimable',
			label: 'To take back',
			width: 100,
			num: true,
			down: true,
			sort: 'reclaimable',
			cell: reclaimable
		},
		{ id: 'role', label: 'Role', width: 120, extra: true, sort: 'role', cell: role },
		{
			id: 'uptime',
			label: 'Up for',
			width: 96,
			num: true,
			down: true,
			extra: true,
			sort: 'uptime',
			cell: uptime
		},
		{ id: 'security', label: 'SSH', width: 130, extra: true, sort: 'security', cell: security },
		{ id: 'serial', label: 'Serial', width: 130, extra: true, cell: serial },
		{ id: 'tags', label: 'Tags', width: 140, extra: true, cell: tags },
		{ id: 'source', label: 'Source', width: 150, extra: true, cell: source }
	];
	const shown = choice('devices', () => all);

	const collect = action(async () => {
		try {
			await call('devices.collect', picked.size ? { ids: [...picked] } : query ? { query } : {});
			picked.clear();
		} catch (e) {
			app.fail(e);
		}
	});
</script>

{#snippet device(r: DeviceRow)}<a class="mono" href="/devices/{r.id}">
		<strong>{r.hostname}</strong>
	</a>{/snippet}
{#snippet site(r: DeviceRow)}{r.site}{/snippet}
{#snippet address(r: DeviceRow)}<span class="mono">{r.address}</span>{/snippet}
{#snippet model(r: DeviceRow)}{r.model ?? ''}{r.members > 1 ? ` × ${r.members}` : ''}{/snippet}
{#snippet version(r: DeviceRow)}{r.os === 'unknown' ? '' : f.OS[r.os]} {r.version ?? ''}{/snippet}
{#snippet data(r: DeviceRow)}
	<span title={r.error}>
		{#if r.data === 'current'}<State tone="good" label={f.ago(r.collectedAt)} />{:else}<State
				tone={f.TONE.data[r.data]}
				label={f.DATA[r.data]}
			/>{/if}
	</span>
{/snippet}
{#snippet score(r: DeviceRow)}{r.score === null ? '' : f.round(r.score)}{/snippet}
{#snippet used(r: DeviceRow)}{#if r.ports}<span class="row">
			<Meter value={r.used} max={r.ports} /><span class="num">{r.used} of {r.ports}</span>
		</span>{/if}{/snippet}
{#snippet reclaimable(r: DeviceRow)}{r.reclaimable || ''}{/snippet}
{#snippet role(r: DeviceRow)}{r.role}{/snippet}
{#snippet uptime(r: DeviceRow)}{r.uptimeDays === null ? '' : f.days(r.uptimeDays)}{/snippet}
{#snippet security(r: DeviceRow)}{#if r.security}<State
			tone={f.TONE.posture[r.security]}
			label={f.POSTURE[r.security]}
		/>{/if}{/snippet}
{#snippet serial(r: DeviceRow)}<span class="mono">{r.serial ?? ''}</span>{/snippet}
{#snippet tags(r: DeviceRow)}{r.tags.join(', ')}{/snippet}
{#snippet source(r: DeviceRow)}{r.source}{/snippet}

<div class="page full">
	<Head title="Devices">
		<Views
			page="devices"
			view={{ query, sort, descending }}
			onopen={(v) => setParams({ q: v.query, sort: v.sort, desc: v.descending ? '1' : null })}
		/>
		<ColumnMenu {all} chosen={shown} />
		<ExportMenu kind="devices" {query} />
		<button class="btn" type="button" onclick={() => (adding = true)}><Plus size={15} />Add</button>
		<button
			class="btn primary"
			type="button"
			aria-busy={collect.busy}
			disabled={rows.total === 0}
			onclick={() => collect.run()}
		>
			<RefreshCw size={15} />{picked.size
				? `Read ${picked.size}`
				: query
					? `Read these ${f.n(rows.total)}`
					: 'Read all'}
		</button>
	</Head>
	<div class="row wrap">
		<QueryInput
			value={query}
			onsearch={search}
			fields={fields.data?.devices ?? []}
			facets={rows.facets}
			error={rows.error}
			placeholder="Search devices: a name, an address, or score<70 site:HQ"
			examples={EXAMPLES}
		/>
	</div>
	<div class="row wrap facets">
		<Facets menus={MENUS} facets={rows.facets} {query} onsearch={search} />
		<span class="grow"></span>
		{#if picked.size}
			<span class="muted num">{f.switches(picked.size)} selected</span>
			<button class="btn quiet small" type="button" onclick={() => (removing = true)}>Delete</button>
			<button class="btn quiet small" type="button" onclick={() => picked.clear()}>Drop the selection</button>
		{:else}
			<span class="muted num">{f.switches(rows.total)}</span>
		{/if}
	</div>
	<div class="panel table">
		<Table
			label="Devices"
			columns={shown.visible}
			{rows}
			key={(r) => String(r.id)}
			{sort}
			{descending}
			onsort={(s, d) => setParams({ sort: s, desc: d ? '1' : null })}
			onrow={(r) => goto(`/devices/${r.id}`)}
			picked={(r) => picked.has(r.id)}
			onpick={(list, on) => list.forEach((r) => (on ? picked.add(r.id) : picked.delete(r.id)))}
			selected={picked.size}
			onclear={() => picked.clear()}
			{query}
		>
			{#snippet empty()}
				{#if query}
					<Empty
						title="No switch matches"
						detail="Remove a part of the search, or check a value in the menus above."
					>
						<button class="btn" type="button" onclick={() => search('')}>Clear the search</button>
					</Empty>
				{:else}
					<Empty title="No switches yet" detail="Connect Catalyst Center, import a list, or add one by hand.">
						<a class="btn primary" href="/sources">Go to sources</a>
						<button class="btn" type="button" onclick={() => (adding = true)}>Add a switch</button>
					</Empty>
				{/if}
			{/snippet}
		</Table>
	</div>
</div>

<EditDevice bind:open={adding} onsaved={(id) => goto(`/devices/${id}`)} />
<Confirm
	bind:open={removing}
	title="Delete {f.switches(picked.size)}?"
	verb="Delete"
	work={async () => {
		await call('devices.remove', { ids: [...picked] });
		picked.clear();
	}}
>
	<p>
		Their ports, configurations and history go with them. Nothing changes on the switches themselves. A switch
		that comes from Catalyst Center returns with the next synchronization.
	</p>
</Confirm>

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
