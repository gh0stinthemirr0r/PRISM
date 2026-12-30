<script lang="ts" module>
	import type { PortKey } from '#lib/api/types.ts';

	/** What a change touches: a list somebody picked, or whatever matches a search. */
	export interface Target {
		unit: 'ports' | 'switches';
		by: 'picked' | 'search';
		ports: PortKey[];
		devices: number[];
		query: string;
	}
</script>

<script lang="ts">
	import type { DeviceRow } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import { live } from '#lib/state/live.svelte.ts';
	import Choice from '#lib/ui/Choice.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import QueryInput from '#lib/ui/QueryInput.svelte';

	let {
		target = $bindable(),
		names,
		units,
		count = $bindable(0)
	}: {
		target: Target;
		names: Map<number, DeviceRow>;
		/** Whether ports, whole switches, or either make sense. */
		units: Target['unit'][];
		/** How much it covers right now. */
		count?: number;
	} = $props();

	const fields = live('query.fields', () => null);
	const searching = $derived(target.by === 'search');
	const ports = live(
		'ports.list',
		() =>
			searching && target.unit === 'ports'
				? { query: target.query, descending: false, offset: 0, limit: 8 }
				: undefined,
		'estate',
		'policy'
	);
	const devices = live(
		'devices.list',
		() =>
			searching && target.unit === 'switches'
				? { query: target.query, descending: false, offset: 0, limit: 8 }
				: undefined,
		'estate',
		'policy'
	);
	const page = $derived(target.unit === 'ports' ? ports : devices);
	const picked = $derived(target.unit === 'ports' ? target.ports.length : target.devices.length);
	$effect(() => {
		count = searching ? (page.data?.total ?? 0) : picked;
	});

	const many = $derived(target.unit === 'ports' ? f.ports : f.switches);
	const groups = $derived.by(() => {
		const all = new Map<number, string[]>();
		for (const p of target.ports) all.set(p.deviceId, [...(all.get(p.deviceId) ?? []), p.port]);
		return [...all].map(([id, list]) => ({ id, name: names.get(id)?.hostname ?? `Switch ${id}`, list }));
	});
</script>

<div class="stack">
	{#if units.length > 1 || picked}
		<div class="row wrap">
			{#if units.length > 1}
				<Choice
					value={target.unit}
					label="Ports or switches"
					onchange={(unit) =>
						(target = {
							...target,
							unit,
							by: (unit === 'ports' ? target.ports : target.devices).length ? 'picked' : 'search'
						})}
					options={[
						{ value: 'ports', label: 'Ports' },
						{ value: 'switches', label: 'Whole switches' }
					]}
				/>
			{/if}
			{#if picked}
				<Choice
					value={target.by}
					label="How to choose"
					onchange={(by) => (target = { ...target, by })}
					options={[
						{ value: 'picked', label: `The ${many(picked)} I picked` },
						{ value: 'search', label: 'By search' }
					]}
				/>
			{/if}
		</div>
	{/if}

	{#if searching}
		<QueryInput
			value={target.query}
			onsearch={(query) => (target = { ...target, query })}
			fields={(target.unit === 'ports' ? fields.data?.ports : fields.data?.devices) ?? []}
			facets={page.data?.facets}
			error={page.error}
			placeholder={target.unit === 'ports'
				? 'Which ports, for example reclaim:ready site:HQ'
				: 'Which switches, for example site:HQ role:access'}
		/>
		{#if page.data}
			<p class="muted small">
				{#if page.data.total}
					<span class="num">{many(page.data.total)}</span>:
					{#if target.unit === 'ports'}
						{(ports.data?.rows ?? []).map((r) => `${r.device} ${r.port}`).join(', ')}
					{:else}
						{(devices.data?.rows ?? []).map((r) => r.hostname).join(', ')}
					{/if}{page.data.total > 8 ? ' and more' : ''}
				{:else}
					Nothing matches.
				{/if}
			</p>
		{/if}
	{:else if target.unit === 'ports'}
		<ul class="picked">
			{#each groups as g (g.id)}
				<li><span class="mono">{g.name}</span> <span class="muted mono">{g.list.join(' ')}</span></li>
			{/each}
		</ul>
	{:else}
		<p class="mono">{target.devices.map((id) => names.get(id)?.hostname ?? `Switch ${id}`).join(', ')}</p>
	{/if}
	{#if fields.error}<Problem error={fields.error} compact />{/if}
</div>

<style>
	.picked {
		display: grid;
		gap: 3px;
		max-height: 180px;
		padding: 8px 12px;
		overflow-y: auto;
		border-radius: var(--r);
		background: var(--well);
		font-size: 13px;
	}
</style>
