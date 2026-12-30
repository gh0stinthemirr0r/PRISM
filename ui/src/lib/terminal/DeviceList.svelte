<script lang="ts">
	import Star from '@lucide/svelte/icons/star';
	import { call } from '#lib/api/client.ts';
	import type { DeviceRow } from '#lib/api/types.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { live } from '#lib/state/live.svelte.ts';
	import Problem from '#lib/ui/Problem.svelte';
	import Groups from './Groups.svelte';
	import { terminals } from './terminals.svelte.ts';

	/** Every switch, by site. A click opens its terminal. */
	const TAG = 'favorite';
	const MANY = 60;
	const devices = live(
		'devices.list',
		() => ({ query: '', sort: 'device', descending: false, offset: 0, limit: 5000 }),
		'estate'
	);
	let filter = $state('');

	const groups = $derived.by(() => {
		const words = filter.toLowerCase().split(/\s+/).filter(Boolean);
		const out = new Map<string, DeviceRow[]>();
		const add = (group: string, d: DeviceRow) => (out.get(group) ?? out.set(group, []).get(group)!).push(d);
		const hits = (devices.data?.rows ?? []).filter((d) => {
			const text =
				`${d.hostname} ${d.address} ${d.site} ${d.role} ${d.model ?? ''} ${d.tags.join(' ')}`.toLowerCase();
			return words.every((w) => text.includes(w));
		});
		for (const d of hits) if (d.tags.includes(TAG)) add('Favorites', d);
		for (const d of hits.toSorted((a, b) => a.site.localeCompare(b.site))) add(d.site || 'Without a site', d);
		return [...out];
	});
	const total = $derived(groups.reduce((n, [, d]) => n + d.length, 0));
	// Few enough to see at once are all open, and so is whatever somebody searched for.
	const usual = (group: string) => total <= MANY || filter.trim() !== '' || group === 'Favorites';
	const sessions = $derived(
		new Set(
			terminals.tabs.flatMap((t) => (t.target?.kind === 'device' && !t.ended ? [t.target.deviceId] : []))
		)
	);

	async function favour(d: DeviceRow) {
		const tags = d.tags.includes(TAG) ? d.tags.filter((t) => t !== TAG) : [...d.tags, TAG];
		try {
			await call('devices.save', { id: d.id, tags });
		} catch (e) {
			app.fail(e);
		}
	}
	function enter(e: KeyboardEvent) {
		const first = groups[0]?.[1][0];
		if (e.key === 'Enter' && filter.trim() && first) void terminals.openDevice(first.id, first.hostname);
	}
</script>

<div class="head">
	<input
		class="input"
		type="search"
		data-filter
		placeholder="Filter switches"
		aria-label="Filter switches"
		bind:value={filter}
		onkeydown={enter}
	/>
</div>
<div class="list">
	<Problem error={devices.error} compact />
	<Groups {groups} {usual}>
		{#snippet row(d)}
			<button
				class="use"
				type="button"
				title="{d.hostname}, {d.address}{d.model ? `, ${d.model}` : ''}"
				onclick={() => terminals.openDevice(d.id, d.hostname)}
			>
				<span class="mono clip">{d.hostname}</span>
				{#if sessions.has(d.id)}<span class="small muted">open</span>
				{:else if d.data === 'failed' || d.data === 'failing'}<span class="small serious">failed</span>{/if}
			</button>
			<button
				class="btn quiet small icon"
				type="button"
				aria-label="Favorite {d.hostname}"
				aria-pressed={d.tags.includes(TAG)}
				onclick={() => favour(d)}
			>
				<Star size={13} fill={d.tags.includes(TAG) ? 'currentColor' : 'none'} />
			</button>
		{/snippet}
		{#snippet empty()}
			{#if devices.data?.total}No switch matches.{:else if devices.data}PRISM knows no switches yet. <a
					href="/sources"
				>
					Add some
				</a>, or connect to an address.{/if}
		{/snippet}
	</Groups>
</div>

<style>
	.head {
		padding: 10px;
	}
	.list {
		flex: 1;
		min-height: 0;
		padding: 0 6px 12px;
		overflow-y: auto;
	}
	.use {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
		flex: 1;
		min-width: 0;
		padding: 4px 6px 4px 22px;
	}
</style>
