<script lang="ts">
	import RefreshCw from '@lucide/svelte/icons/refresh-cw';
	import { call } from '#lib/api/client.ts';
	import * as f from '#lib/format.ts';
	import { devicesWith, portsWith } from '#lib/links.ts';
	import Welcome from '#lib/shell/Welcome.svelte';
	import { app } from '#lib/state/app.svelte.ts';
	import { action, live } from '#lib/state/live.svelte.ts';
	import Spark from '#lib/charts/Spark.svelte';
	import Figure from '#lib/ui/Figure.svelte';
	import Meter from '#lib/ui/Meter.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import State from '#lib/ui/State.svelte';
	import { scrolls } from '#lib/ui/scrolls.ts';
	import Wall from '#lib/wall/Wall.svelte';

	const has = $derived((app.status?.devices ?? 0) > 0);
	const overview = live(
		'estate.overview',
		() => (has ? null : undefined),
		'estate',
		'policy',
		'settings',
		'sources'
	);
	const wall = live('estate.wall', () => (has ? { query: '' } : undefined), 'estate', 'policy', 'settings');
	const changes = live('configs.changes', () => (has ? { limit: 7 } : undefined), 'estate');
	let lens = $state('status');

	const o = $derived(overview.data);
	const trend = $derived(o?.trends.find((t) => t.name === 'used')?.points.map((p) => p.value) ?? []);
	const checked = $derived(
		(o?.identity.compliant ?? 0) + (o?.identity.partial ?? 0) + (o?.identity['non-compliant'] ?? 0)
	);
	const collect = action(() => call('devices.collect', {}));

	function follow(page: string, query: string) {
		if (page === 'compliance') return `/compliance?rule=${encodeURIComponent(query)}`;
		if (page === 'devices') return devicesWith(query);
		if (page === 'ports') return portsWith(query);
		return `/${page}`;
	}
</script>

<svelte:head><title>Overview · PRISM</title></svelte:head>

{#if !has}
	<Welcome />
{:else}
	<div class="page">
		<h1 class="sr">Overview</h1>
		<Problem error={overview.error ?? collect.error} />
		{#if o}
			<div class="figures">
				<Figure
					label="Edge ports in use"
					value={o.edgePorts ? f.percent(o.edgeUsed, o.edgePorts) : '–'}
					detail="{f.n(o.edgeUsed)} of {f.n(o.edgePorts)}"
					href="/capacity"
				>
					{#snippet extra()}{#if o.edgePorts}<Spark values={trend} />{/if}{/snippet}
				</Figure>
				<Figure
					label="Ready to take back"
					value={f.n(o.reclaim.ready ?? 0)}
					detail="{f.n(o.reclaim.review ?? 0)} more need a look"
					href="/reclaim"
				/>
				<Figure
					label="Policy score"
					value={o.score === null ? '–' : f.round(o.score)}
					detail={o.score === null ? 'Nothing read yet' : 'of 100, all switches'}
					href="/compliance"
				/>
				<Figure
					label="Edge ports with full 802.1X"
					value={checked ? f.percent(o.identity.compliant ?? 0, checked) : '–'}
					detail={checked
						? `${f.n((o.identity.partial ?? 0) + (o.identity['non-compliant'] ?? 0))} are not`
						: 'Nothing read yet'}
					href={portsWith('identity:partial,non-compliant')}
				/>
				<Figure
					label="Power over Ethernet"
					value="{f.decimal(o.poeWatts / 1000)} kW"
					detail="drawn right now"
					href={portsWith('watts>0')}
				/>
				<div class="grow"></div>
				<div class="data">
					<span class="small muted">
						{f.n(o.data.current ?? 0)} of {f.switches(o.devices)} up to date
					</span>
					<button class="btn small" type="button" aria-busy={collect.busy} onclick={() => collect.run()}>
						<RefreshCw size={14} />Read all now
					</button>
				</div>
			</div>

			<div class="columns">
				<section class="panel wall" aria-label="Every port">
					{#if wall.data}<Wall devices={wall.data} bind:lens />{:else}<Problem error={wall.error} />{/if}
				</section>
				<div class="stack wide">
					<section class="panel">
						<header><h2>Needs attention</h2></header>
						<ul class="attention">
							{#each o.attention as a (a.id)}
								<li>
									<a href={follow(a.page, a.query)}>
										<State tone={f.TONE.severity[a.severity]} label={a.title} />
										<span class="muted small">{a.detail}</span>
									</a>
								</li>
							{:else}
								<li class="pad muted">Nothing does.</li>
							{/each}
						</ul>
					</section>
					<section class="panel">
						<header>
							<h2 class="grow">Configuration changes</h2>
							<a class="small muted" href="/configs">All</a>
						</header>
						<ul class="changes">
							{#each changes.data ?? [] as c (c.id)}
								<li>
									<a href="/devices/{c.deviceId}?tab=config&version={c.id}">
										<span class="mono clip">{c.hostname}</span>
										<span class="small num">
											<span class="good">+{c.added}</span> <span class="critical">−{c.removed}</span>
										</span>
										<span class="small muted">{f.ago(c.firstSeen)}</span>
									</a>
								</li>
							{:else}
								<li class="pad muted small">None since the first time PRISM read these switches.</li>
							{/each}
						</ul>
					</section>
				</div>
			</div>

			<section class="panel">
				<header><h2>Sites</h2></header>
				<div class="scroll" {@attach scrolls}>
					<table class="plain">
						<thead>
							<tr>
								<th>Site</th><th class="num">Switches</th><th>Edge ports in use</th><th class="num">
									Ready to take back
								</th><th class="num">Policy score</th><th class="num">PoE</th><th>90% full</th>
							</tr>
						</thead>
						<tbody>
							{#each o.sites as s (s.site)}
								<tr>
									<td><a href={devicesWith(`site:"${s.site}"`)}>{s.site || 'No site'}</a></td>
									<td class="num">{s.devices}</td>
									<td>
										<span class="row">
											<Meter value={s.used} max={s.ports} /><span class="num">
												{f.percent(s.used, s.ports)}
											</span><span class="muted small">{f.n(s.used)} of {f.n(s.ports)}</span>
										</span>
									</td>
									<td class="num">{f.n(s.reclaimable)}</td>
									<td class="num">{s.score === null ? '–' : f.round(s.score)}</td>
									<td class="num">{f.n(Math.round(s.poeWatts))} W</td>
									<td>
										{#if !s.forecast}<span class="muted">Too little history</span>
										{:else if s.forecast.daysTo90 === null}<span class="muted">Not in sight</span>
										{:else if s.forecast.daysTo90 <= 0}Already
										{:else}In {f.days(s.forecast.daysTo90)}{/if}
									</td>
								</tr>
							{/each}
						</tbody>
					</table>
				</div>
			</section>
		{/if}
	</div>
{/if}

<style>
	.figures {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 4px 10px;
		margin-left: -14px;
	}
	.data {
		display: grid;
		justify-items: end;
		gap: 6px;
	}
	.columns {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 320px;
		align-items: start;
		gap: 16px;
	}
	.attention a {
		display: grid;
		gap: 1px;
		padding: 9px 16px;
		text-decoration: none;
	}
	.attention :global(.state) {
		white-space: normal;
		align-items: baseline;
	}
	.attention .muted {
		padding-left: 16px;
	}
	.attention li + li {
		border-top: 1px solid var(--line);
	}
	:is(.attention, .changes) a:hover {
		background: var(--wash);
	}
	.changes {
		padding: 6px 0;
	}
	.changes a {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto 82px;
		gap: 10px;
		align-items: baseline;
		padding: 4px 16px;
		font-size: 13px;
		text-decoration: none;
	}
	.changes a > :last-child {
		text-align: right;
	}
	.scroll {
		overflow-x: auto;
	}
	@media (max-width: 1100px) {
		.columns {
			grid-template-columns: minmax(0, 1fr);
		}
	}
</style>
