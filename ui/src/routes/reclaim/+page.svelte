<script lang="ts">
	import Recycle from '@lucide/svelte/icons/recycle';
	import { call } from '#lib/api/client.ts';
	import type { Exception, ReclaimSite } from '#lib/api/types.ts';
	import { planner } from '#lib/change/draft.svelte.ts';
	import * as f from '#lib/format.ts';
	import { openPort, portsWith } from '#lib/links.ts';
	import { live } from '#lib/state/live.svelte.ts';
	import Confirm from '#lib/ui/Confirm.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import ExportMenu from '#lib/ui/ExportMenu.svelte';
	import Figure from '#lib/ui/Figure.svelte';
	import Head from '#lib/ui/Head.svelte';
	import Problem from '#lib/ui/Problem.svelte';

	const sums = live('estate.reclaim', () => null, 'estate', 'policy', 'settings');
	const exceptions = live('exceptions.list', () => null, 'policy');
	const kept = $derived(exceptions.data?.filter((e) => e.rule === 'keep-port') ?? []);
	const devices = live('devices.list', () =>
		kept.length ? { query: '', descending: false, offset: 0, limit: 5000 } : undefined
	);
	const host = $derived(new Map(devices.data?.rows.map((d) => [d.id, d.hostname])));

	const total = (what: Exclude<keyof ReclaimSite, 'site'>) =>
		sums.data?.sites.reduce((n, s) => n + s[what], 0) ?? 0;
	const min = $derived(sums.data?.minIdleDays ?? 90);
	const quoted = (site: string) => `site:"${site}"`;
	const planned = (site?: string) =>
		planner.start('park', { query: `reclaim:ready${site ? ` ${quoted(site)}` : ''}` });

	/** The parts of an idle port's life, and the search that finds each. */
	const AGES = [
		['Under 30 days', 'idle<30'],
		['30 to 60 days', 'idle>=30 idle<60'],
		['60 to 90 days', 'idle>=60 idle<90'],
		['90 days to 6 months', 'idle>=90 idle<180'],
		['6 months to a year', 'idle>=180 idle<365'],
		['Over a year', 'idle>=365'],
		['Nobody knows', 'idle:unknown']
	] as const;
	const LEFT = 'reclaim:ready,review,waiting,blocked';
	const most = $derived(Math.max(1, ...(sums.data?.idle ?? [])));

	const WHY: Record<string, string> = {
		neighbor: 'Something announces itself on it',
		poe: 'It powers something',
		session: 'Somebody is signed in on it',
		'stp-root': 'It leads to the spanning-tree root',
		exception: 'Somebody protected it',
		keyword: 'The description names something important',
		vlan: 'It is in a protected VLAN',
		'recent-mac': 'An endpoint was there recently',
		'no-evidence': 'Nothing shows when it was last used',
		coverage: 'Not everything could be checked'
	};
	/** The same colors as on the port wall. What stays as it is has none. */
	const PARTS = [
		{ label: 'Ready', tone: 'var(--c1)', query: 'reclaim:ready', of: (s: ReclaimSite) => s.ready },
		{ label: 'Needs a look', tone: 'var(--c2)', query: 'reclaim:review', of: (s: ReclaimSite) => s.review },
		{
			label: 'Left alone',
			tone: 'var(--p-quiet)',
			query: 'reclaim:waiting,blocked',
			of: (s: ReclaimSite) => s.waiting + s.blocked
		}
	];
	const PARKED = { label: 'Parked', query: 'reclaim:parked', of: (s: ReclaimSite) => s.parked };
	const widest = $derived(
		Math.max(1, ...(sums.data?.sites.map((s) => PARTS.reduce((n, p) => n + p.of(s), 0)) ?? []))
	);

	let ending = $state<Exception>();
	let asking = $state(false);
</script>

<div class="page">
	<Head
		title="Reclaim"
		note="Edge ports that nothing uses. Taking one back shuts it down and notes in its description when, and what it was used for."
	>
		<ExportMenu kind="reclaim" />
		<button class="btn primary" type="button" disabled={!total('ready')} onclick={() => planned()}>
			<Recycle size={15} />Take back {f.ports(total('ready'))}
		</button>
	</Head>
	<Problem error={sums.error} />

	{#if sums.data && !sums.data.sites.length}
		<Empty
			title="Nothing to reclaim"
			detail="Every edge port that PRISM has read is in use, or no switch has been read yet."
		>
			<a class="btn" href="/devices">Go to devices</a>
		</Empty>
	{:else if sums.data}
		<div class="figures">
			<Figure
				label="Ready"
				value={f.n(total('ready'))}
				detail="Idle for {min} days or more, and nothing objects"
				href={portsWith('reclaim:ready')}
			/>
			<Figure
				label="Need a look"
				value={f.n(total('review'))}
				detail="Idle, but a person should decide"
				href={portsWith('reclaim:review')}
			/>
			<Figure
				label="Protected"
				value={f.n(total('blocked'))}
				detail="In use without a link, or kept on purpose"
				href={portsWith('reclaim:blocked')}
			/>
			<Figure
				label="Parked"
				value={f.n(total('parked'))}
				detail="Shut down already"
				href={portsWith('reclaim:parked')}
			/>
		</div>

		<section class="panel">
			<header>
				<h2 class="grow">Unused ports by site</h2>
				<ul class="legend small muted">
					{#each PARTS as p (p.label)}<li><i style:background={p.tone}></i>{p.label}</li>{/each}
				</ul>
			</header>
			<table class="plain">
				<thead>
					<tr>
						<th>Site</th><th class="wide">Without a link</th><th class="num">Ready</th><th class="num">
							Need a look
						</th>
						<th class="num">Left alone</th><th class="num">Parked</th><th></th>
					</tr>
				</thead>
				<tbody>
					{#each sums.data.sites as s (s.site)}
						<tr>
							<td class="nowrap"><strong>{s.site}</strong></td>
							<td>
								<!-- A picture of the numbers beside it. Those lead to the ports. -->
								<div class="bar" aria-hidden="true">
									{#each PARTS as p (p.label)}
										{#if p.of(s)}
											<span
												style:width="{(p.of(s) / widest) * 100}%"
												style:background={p.tone}
												title="{p.label}: {f.ports(p.of(s))}"
											></span>
										{/if}
									{/each}
								</div>
							</td>
							{#each [...PARTS, PARKED] as p (p.label)}
								<td class="num">
									{#if p.of(s)}
										<a href={portsWith(`${p.query} ${quoted(s.site)}`)}>{f.n(p.of(s))}</a>
									{:else}
										<span class="faint">0</span>
									{/if}
								</td>
							{/each}
							<td class="num">
								<button class="btn small" type="button" disabled={!s.ready} onclick={() => planned(s.site)}>
									Take back
								</button>
							</td>
						</tr>
					{/each}
				</tbody>
			</table>
		</section>

		<div class="two">
			<section class="panel">
				<header><h2>How long they have been idle</h2></header>
				<ul class="ages">
					{#each AGES as [label, query], i (label)}
						<li class={{ early: i < 6 && [30, 60, 90, 180, 365, Infinity][i]! <= min }}>
							<a href={portsWith(`${LEFT} ${query}`)}>
								<span>{label}</span>
								<span class="track"><span style:width="{(sums.data.idle[i]! / most) * 100}%"></span></span>
								<span class="num">{f.n(sums.data.idle[i]!)}</span>
							</a>
						</li>
					{/each}
				</ul>
				<p class="muted small foot">
					A port counts from the last link, traffic or address that a switch or an earlier reading shows.
					Ports under {min} days are left alone.
					<a href="/settings#guard">Change that</a>
				</p>
			</section>

			<section class="panel">
				<header><h2>What speaks against the others</h2></header>
				{#if sums.data.reasons.length}
					<table class="plain">
						<tbody>
							{#each sums.data.reasons as r (r.id)}
								<tr>
									<td>
										<a href={portsWith(`guard:${r.id} reclaim:review,blocked`)}>{WHY[r.id] ?? r.example}</a>
										{#if WHY[r.id] !== r.example}<span class="muted small line">{r.example}</span>{/if}
									</td>
									<td class="num nowrap">{f.ports(r.ports)}</td>
								</tr>
							{/each}
						</tbody>
					</table>
				{:else}
					<p class="muted pad">Nothing. Every idle port can be taken back.</p>
				{/if}
			</section>
		</div>

		<section class="panel">
			<header><h2>Ports to keep</h2></header>
			{#if kept.length}
				<table class="plain">
					<thead><tr><th>Port</th><th>Why</th><th>By</th><th>Until</th><th></th></tr></thead>
					<tbody>
						{#each kept as e (e.id)}
							<tr>
								<td class="mono nowrap">
									{#if e.deviceId && e.port}
										<button class="link" type="button" onclick={() => openPort(e.deviceId!, e.port!)}>
											{host.get(e.deviceId) ?? ''}
											{e.port}
										</button>
									{:else}
										{e.deviceId ? (host.get(e.deviceId) ?? '') : 'Everywhere'} {e.port ?? 'all ports'}
									{/if}
								</td>
								<td>{e.reason}</td>
								<td class="nowrap">{e.createdBy}</td>
								<td class="nowrap">{f.date(e.expiresAt)}</td>
								<td class="num">
									<button
										class="btn quiet small"
										type="button"
										onclick={() => {
											ending = e;
											asking = true;
										}}
									>
										Stop keeping
									</button>
								</td>
							</tr>
						{/each}
					</tbody>
				</table>
			{:else}
				<p class="muted pad">
					None. To keep a port that looks unused, open it from the <a href="/ports">port list</a> and choose Keep
					this port. It then stays out of every change until the date you set.
				</p>
			{/if}
		</section>
	{/if}
</div>

<Confirm
	bind:open={asking}
	title="Stop keeping this port?"
	verb="Stop keeping"
	danger={false}
	work={() => call('exceptions.remove', { id: ending!.id })}
>
	<p>
		{ending ? `${host.get(ending.deviceId ?? 0) ?? ''} ${ending.port ?? ''}` : ''} is judged like any other port
		again.
	</p>
</Confirm>

<style>
	.figures {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
		gap: 12px;
	}
	.legend {
		display: flex;
		flex-wrap: wrap;
		gap: 4px 14px;
	}
	.legend li {
		display: flex;
		align-items: center;
		gap: 6px;
	}
	.legend i {
		width: 10px;
		height: 10px;
		border-radius: 2px;
	}
	.wide {
		width: 42%;
	}
	.bar {
		display: flex;
		gap: 2px;
		height: 14px;
	}
	.bar span {
		min-width: 3px;
		border-radius: 2px;
	}
	.bar span:last-child {
		border-radius: 2px 4px 4px 2px;
	}
	.two {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(380px, 1fr));
		gap: 16px;
		align-items: start;
	}
	.ages {
		padding: 8px 8px 4px;
	}
	.ages a {
		display: grid;
		grid-template-columns: 150px minmax(0, 1fr) 52px;
		gap: 10px;
		align-items: center;
		padding: 5px 8px;
		border-radius: var(--r);
		text-decoration: none;
	}
	.ages a:hover {
		background: var(--wash);
	}
	.ages .num {
		text-align: right;
	}
	.track span {
		display: block;
		height: 12px;
		border-radius: 0 4px 4px 0;
		background: var(--c1);
	}
	.early .track span,
	.ages li:last-child .track span {
		background: var(--p-ring);
	}
	.foot {
		padding: 4px 16px 14px;
	}
	.line {
		display: block;
	}
	strong {
		font-weight: 600;
	}
</style>
