<script lang="ts">
	import { page } from '$app/state';
	import type { Forecast, ModelRow, SiteSummary, TrendPoint } from '#lib/api/types.ts';
	import Spark from '#lib/charts/Spark.svelte';
	import Trend from '#lib/charts/Trend.svelte';
	import * as f from '#lib/format.ts';
	import { devicesWith, portsWith, setParams } from '#lib/links.ts';
	import { live } from '#lib/state/live.svelte.ts';
	import { tip } from '#lib/state/tip.svelte.ts';
	import Choice from '#lib/ui/Choice.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Figure from '#lib/ui/Figure.svelte';
	import Head from '#lib/ui/Head.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import { scrolls } from '#lib/ui/scrolls.ts';

	type Tab = 'sites' | 'models' | 'vlans';
	const tab = $derived((page.url.searchParams.get('tab') as Tab) ?? 'sites');
	const capacity = live('estate.capacity', () => null, 'estate');
	const c = $derived(capacity.data);

	const total = $derived.by(() => {
		const sum = { ports: 0, used: 0, reclaimable: 0, parked: 0, watts: 0 };
		for (const s of c?.sites ?? []) {
			sum.ports += s.ports;
			sum.used += s.used;
			sum.reclaimable += s.reclaimable;
			sum.parked += s.parked;
			sum.watts += s.poeWatts;
		}
		return sum;
	});
	const free = (s: { ports: number; used: number; reclaimable: number; parked: number }) =>
		Math.max(0, s.ports - s.used - s.reclaimable - s.parked);
	/** Site names are short enough to be the whole legend of a row, so the parts need one of their own. */
	const PARTS = [
		{ label: 'In use', tone: 'var(--c1)', of: (s: SiteSummary) => s.used },
		{ label: 'Can be taken back', tone: 'var(--c2)', of: (s: SiteSummary) => s.reclaimable },
		{ label: 'Parked', tone: 'var(--p-ring)', of: (s: SiteSummary) => s.parked },
		{ label: 'Other ports without a link', tone: 'var(--p-off)', of: free }
	];

	const trend = $derived(new Map((c?.trends ?? []).map((t) => [t.name, t.points])));
	/** The sites that fill up first come first. */
	const sites = $derived(
		[...(c?.sites ?? [])].sort(
			(a, b) =>
				(a.forecast?.daysTo90 ?? Infinity) - (b.forecast?.daysTo90 ?? Infinity) ||
				b.used / b.ports - a.used / a.ports
		)
	);
	const soon = $derived(sites.filter((s) => (s.forecast?.daysTo90 ?? Infinity) <= 365));

	const DAY = 86_400_000;
	function full(x: Forecast | null | undefined): string {
		if (!x) return 'Too little history';
		if (x.daysTo90 === null) return x.perMonth <= 0.05 ? 'Not growing' : 'Not in sight';
		if (x.daysTo90 <= 0) return 'Already there';
		if (x.daysTo90 > 5 * 365) return 'In more than 5 years';
		return new Date(Date.now() + x.daysTo90 * DAY).toLocaleDateString(undefined, {
			month: 'short',
			year: 'numeric'
		});
	}
	const growth = (x: Forecast | null | undefined) =>
		x ? `${x.perMonth >= 0 ? '+' : '−'}${f.decimal(Math.abs(x.perMonth))}` : '';
	/** What a forecast rests on, in words: how much of the ups and downs the straight line explains. */
	const trust = (x: Forecast) =>
		x.fit >= 0.7
			? 'The growth has been steady.'
			: x.fit >= 0.35
				? 'The growth has been uneven, so take the date as a rough one.'
				: 'The numbers go up and down, so there is no clear direction.';
	const madeUp = (points: TrendPoint[] | undefined) => points?.some((p) => p.simulated) ?? false;

	const open = $derived(page.url.searchParams.get('site') ?? '');
	const site = $derived(sites.find((s) => s.site === open));

	let sorted = $state<'ports' | 'versions'>('ports');
	const versions = (m: ModelRow) => Object.entries(m.versions).sort((a, b) => b[1] - a[1]);
	const models = $derived(
		[...(c?.models ?? [])].sort((a, b) =>
			sorted === 'ports'
				? b.ports - a.ports
				: versions(b).length - versions(a).length || b.devices - a.devices
		)
	);
	let vlans = $state<'all' | 'names' | 'empty'>('all');
	const rows = $derived(
		(c?.vlans ?? []).filter((v) =>
			vlans === 'all' ? true : vlans === 'names' ? v.names.length > 1 : v.ports === 0
		)
	);
	const VLANS = 200;
</script>

<div class="page">
	<Head title="Capacity" />
	<Choice
		value={tab}
		label="What to look at"
		onchange={(v) => setParams({ tab: v === 'sites' ? null : v, site: null })}
		options={[
			{ value: 'sites', label: 'Sites' },
			{ value: 'models', label: 'Models and software' },
			{ value: 'vlans', label: 'VLANs' }
		]}
	/>
	<Problem error={capacity.error} />
	{#if c && !c.sites.length}
		<Empty
			title="Nothing to measure yet"
			detail="Read some switches first. Forecasts need about two weeks of history."
		/>
	{:else if c && tab === 'sites'}
		<div class="figures">
			<Figure
				label="Ports in use"
				value={f.percent(total.used, total.ports)}
				detail="{f.n(total.used)} of {f.n(total.ports)}"
				href={portsWith('status:connected')}
			/>
			<Figure
				label="Can be taken back"
				value={f.n(total.reclaimable)}
				detail="idle, and nothing speaks against it"
				href="/reclaim"
			/>
			<Figure
				label="Parked"
				value={f.n(total.parked)}
				detail="shut down and ready to use"
				href={portsWith('reclaim:parked')}
			/>
			<Figure label="Power over Ethernet" value="{f.n(Math.round(total.watts))} W" detail="drawn right now" />
			<Figure
				label="90% full within a year"
				value={f.n(soon.length)}
				detail={soon.length ? f.and(soon.slice(0, 3).map((s) => s.site)) : 'no site'}
			/>
		</div>
		<section class="panel">
			<header>
				<h2 class="grow">Sites</h2>
				<div class="legend small muted">
					{#each PARTS as p (p.label)}<span><i style:background={p.tone}></i>{p.label}</span>{/each}
				</div>
			</header>
			<div class="scroll" {@attach scrolls}>
				<table class="plain">
					<thead>
						<tr>
							<th>Site</th><th class="num">Switches</th><th class="wide">Ports</th><th class="num">
								In use
							</th><th class="num">Points a month</th><th></th><th>90% full</th><th class="num">PoE</th>
						</tr>
					</thead>
					<tbody>
						{#each sites as s (s.site)}
							<tr class={{ on: s.site === open }}>
								<td class="nowrap">
									<button
										class="link"
										type="button"
										aria-expanded={s.site === open}
										onclick={() => setParams({ site: s.site === open ? null : s.site })}
									>
										{s.site}
									</button>
								</td>
								<td class="num">{f.n(s.devices)}</td>
								<td>
									<div
										class="bar"
										role="img"
										aria-label={PARTS.map((p) => `${p.label}: ${p.of(s)}`).join(', ')}
										onpointermove={(e) =>
											tip.show(
												e,
												s.site,
												PARTS.map((p) => `${p.label}: ${f.n(p.of(s))}`)
											)}
										onpointerleave={() => tip.hide()}
									>
										{#each PARTS as p (p.label)}{#if p.of(s)}<span
													style:flex-grow={p.of(s)}
													style:background={p.tone}
												></span>{/if}{/each}
									</div>
								</td>
								<td class="num">{f.percent(s.used, s.ports)}</td>
								<td class="num">{growth(s.forecast)}</td>
								<td><Spark values={(trend.get(s.site) ?? []).map((p) => p.value)} /></td>
								<td class={['nowrap', { muted: s.forecast?.daysTo90 == null }]}>{full(s.forecast)}</td>
								<td class="num nowrap">{s.poeWatts ? `${f.n(Math.round(s.poeWatts))} W` : ''}</td>
							</tr>
							{#if s.site === open && site}
								<tr class="detail">
									<td colspan="8">
										<div class="open">
											<div>
												<h3>Ports in use, in percent</h3>
												<Trend
													points={trend.get(site.site) ?? []}
													label="Ports in use at {site.site}"
													height={150}
													max={100}
												/>
											</div>
											<div class="stack">
												{#if site.forecast}
													<p>
														{#if site.forecast.daysTo90 !== null}
															At this pace, 90% of the ports are in use {site.forecast.daysTo90 <= 0
																? 'already'
																: f.days(site.forecast.daysTo90) + ' from now'}.
														{:else}
															At this pace, 90% is not reached in any useful time.
														{/if}
														{trust(site.forecast)}
													</p>
													<p class="muted small">
														A straight line through {f.plural(site.forecast.samples, 'daily value')} from the last
														{f.days(site.forecast.spanDays)}.
														{#if madeUp(trend.get(site.site))}Most of them were made up by the simulated
															network.{/if}
													</p>
												{:else}
													<p class="muted">A forecast needs at least two weeks of history.</p>
												{/if}
												<p class="row wrap">
													<a class="btn small" href={devicesWith(`site:"${site.site}"`)}>Switches</a>
													<a class="btn small" href={portsWith(`site:"${site.site}" reclaim:ready`)}>
														Ports to take back
													</a>
												</p>
											</div>
										</div>
									</td>
								</tr>
							{/if}
						{/each}
					</tbody>
				</table>
			</div>
		</section>
	{:else if c && tab === 'models'}
		<section class="panel">
			<header>
				<h2 class="grow">{f.plural(models.length, 'model')}</h2>
				<Choice
					bind:value={sorted}
					label="Order"
					options={[
						{ value: 'ports', label: 'Most ports first' },
						{ value: 'versions', label: 'Most software versions first' }
					]}
				/>
			</header>
			<div class="scroll" {@attach scrolls}>
				<table class="plain">
					<thead>
						<tr>
							<th>Model</th><th class="num">Switches</th><th class="num">Ports</th><th class="num">
								In use
							</th><th class="wide">Software</th>
						</tr>
					</thead>
					<tbody>
						{#each models as m (m.model)}
							<tr>
								<td class="nowrap"><a class="mono" href={devicesWith(`model:"${m.model}"`)}>{m.model}</a></td>
								<td class="num">{f.n(m.devices)}</td>
								<td class="num">{f.n(m.ports)}</td>
								<td class="num">{m.ports ? f.percent(m.used, m.ports) : ''}</td>
								<td>
									<span class="row wrap versions">
										{#each versions(m) as [v, count] (v)}
											<a class="tag mono" href={devicesWith(`model:"${m.model}" version:"${v}"`)}>
												{v}{#if versions(m).length > 1}<span class="muted">&nbsp;{count}</span>{/if}
											</a>
										{/each}
									</span>
								</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
		</section>
	{:else if c}
		<section class="panel">
			<header>
				<h2 class="grow">{f.plural(rows.length, 'VLAN')}</h2>
				<Choice
					bind:value={vlans}
					label="Which VLANs"
					options={[
						{ value: 'all', label: 'All' },
						{
							value: 'names',
							label: 'More than one name',
							count: f.n(c.vlans.filter((v) => v.names.length > 1).length)
						},
						{
							value: 'empty',
							label: 'Without ports',
							count: f.n(c.vlans.filter((v) => v.ports === 0).length)
						}
					]}
				/>
			</header>
			{#if rows.length}
				<div class="scroll" {@attach scrolls}>
					<table class="plain">
						<thead>
							<tr>
								<th class="num id">VLAN</th><th class="wide">Name</th><th class="num">Switches</th><th
									class="num"
								>
									Access and voice ports
								</th>
							</tr>
						</thead>
						<tbody>
							{#each rows.slice(0, VLANS) as v (v.id)}
								<tr>
									<td class="num id"><a href={devicesWith(`vlan:${v.id}`)}>{v.id}</a></td>
									<td>{v.names.join(', ')}</td>
									<td class="num">{f.n(v.devices)}</td>
									<td class="num">
										{#if v.ports}<a href={portsWith(`vlan:${v.id}`)}>{f.n(v.ports)}</a>{:else}<span
												class="faint"
											>
												0
											</span>{/if}
									</td>
								</tr>
							{/each}
						</tbody>
					</table>
				</div>
				{#if rows.length > VLANS}<p class="muted small pad">The first {VLANS} are shown.</p>{/if}
			{:else}
				<p class="muted pad">None.</p>
			{/if}
		</section>
	{/if}
</div>

<style>
	.figures {
		display: flex;
		flex-wrap: wrap;
		gap: 4px 12px;
		margin-left: -14px;
	}
	.wide {
		width: 40%;
	}
	.bar {
		display: flex;
		gap: 2px;
		min-width: 160px;
		height: 12px;
	}
	.bar span {
		min-width: 2px;
		border-radius: 2px;
	}
	.legend {
		display: flex;
		flex-wrap: wrap;
		gap: 4px 16px;
		font-weight: 400;
	}
	.legend span {
		display: inline-flex;
		align-items: center;
		gap: 6px;
	}
	.legend i {
		width: 10px;
		height: 10px;
		border-radius: 2px;
	}
	.on td {
		border-bottom-color: transparent;
	}
	.detail:hover {
		background: none !important;
	}
	.open {
		display: grid;
		grid-template-columns: minmax(0, 3fr) minmax(240px, 2fr);
		gap: 28px;
		padding: 6px 0 12px;
	}
	.versions {
		gap: 4px;
	}
	.tag {
		text-decoration: none;
	}
	.id {
		width: 90px;
	}
	@media (max-width: 1000px) {
		.open {
			grid-template-columns: minmax(0, 1fr);
		}
	}
</style>
