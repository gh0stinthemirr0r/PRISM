<script lang="ts">
	import { page } from '$app/state';
	import type { RuleSummary } from '#lib/api/types.ts';
	import { planner } from '#lib/change/draft.svelte.ts';
	import * as f from '#lib/format.ts';
	import { portsWith, setParams, withParams } from '#lib/links.ts';
	import Exceptions from '#lib/policy/Exceptions.svelte';
	import Packs from '#lib/policy/Packs.svelte';
	import RuleView from '#lib/policy/RuleView.svelte';
	import { live } from '#lib/state/live.svelte.ts';
	import Choice from '#lib/ui/Choice.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import ExportMenu from '#lib/ui/ExportMenu.svelte';
	import Figure from '#lib/ui/Figure.svelte';
	import Head from '#lib/ui/Head.svelte';
	import Meter from '#lib/ui/Meter.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import State from '#lib/ui/State.svelte';

	type Tab = 'rules' | 'exceptions' | 'packs';
	const tab = $derived((page.url.searchParams.get('tab') as Tab) ?? 'rules');
	const chosen = $derived(page.url.searchParams.get('rule') ?? '');

	const rules = live('policy.rules', () => null, 'estate', 'policy', 'settings');
	const overview = live('estate.overview', () => null, 'estate', 'policy', 'settings');
	const exceptions = live('exceptions.list', () => null, 'policy');
	const active = $derived(exceptions.data?.filter((e) => Date.parse(e.expiresAt) > Date.now()) ?? []);

	const failing = $derived(rules.data?.filter((r) => r.fail > 0) ?? []);
	const fixable = $derived(failing.filter((r) => r.fixable));
	let only = $state<'failing' | 'all'>('failing');
	let filter = $state('');
	const shown = $derived(
		(only === 'all' ? (rules.data ?? []) : failing).filter((r) =>
			`${r.title} ${r.packName} ${r.rule} ${r.severity}`.toLowerCase().includes(filter.trim().toLowerCase())
		)
	);

	const o = $derived(overview.data);
	const checked = $derived(
		(o?.identity.compliant ?? 0) + (o?.identity.partial ?? 0) + (o?.identity['non-compliant'] ?? 0)
	);

	const IDENTITY = [
		['compliant', 'Complete', 'var(--good)'],
		['partial', 'Partial', 'var(--warn)'],
		['non-compliant', 'Missing', 'var(--critical)']
	] as const;

	/** How each pack is doing: the share of checks that pass. */
	const packs = $derived.by(() => {
		const all = new Map<
			string,
			{ name: string; pass: number; fail: number; rules: number; failing: number }
		>();
		for (const r of rules.data ?? []) {
			const p = all.get(r.pack) ?? { name: r.packName, pass: 0, fail: 0, rules: 0, failing: 0 };
			p.pass += r.pass;
			p.fail += r.fail;
			p.rules += 1;
			p.failing += r.fail > 0 ? 1 : 0;
			all.set(r.pack, p);
		}
		return [...all.values()];
	});
	const where = (r: RuleSummary) =>
		r.fail === 0
			? r.pass
				? 'Passes'
				: r.unknown
					? 'Unknown'
					: 'Does not apply'
			: r.scope === 'port'
				? `${f.ports(r.fail)} on ${f.switches(r.devices)}`
				: f.switches(r.devices);
</script>

<div class={['page', { split: tab === 'rules' }]}>
	<Head title="Compliance">
		<ExportMenu kind="compliance" />
		<button class="btn" type="button" disabled={!fixable.length} onclick={() => planner.start('remediate')}>
			Plan fixes
		</button>
	</Head>
	<Choice
		value={tab}
		label="Part"
		onchange={(t) => setParams({ tab: t === 'rules' ? null : t, rule: null })}
		options={[
			{ value: 'rules', label: 'Rules', count: failing.length ? `${failing.length} failing` : undefined },
			{ value: 'exceptions', label: 'Exceptions', count: active.length ? f.n(active.length) : undefined },
			{ value: 'packs', label: 'Packs', count: f.n(packs.length) }
		]}
	/>
	<Problem error={rules.error} />

	{#if tab === 'exceptions'}
		<Exceptions rules={rules.data ?? []} />
	{:else if tab === 'packs'}
		<Packs />
	{:else if rules.data}
		<div class={['columns', { chosen }]}>
			<section class="panel list" aria-label="Rules">
				<div class="tools">
					<input
						class="input"
						type="search"
						placeholder="Filter rules"
						aria-label="Filter rules"
						bind:value={filter}
					/>
					<Choice
						bind:value={only}
						label="Which rules"
						options={[
							{ value: 'failing', label: 'Failing' },
							{ value: 'all', label: 'All' }
						]}
					/>
				</div>
				<ul>
					{#each shown as r (r.rule)}
						<li>
							<a
								href={withParams({ rule: r.rule })}
								aria-current={r.rule === chosen ? 'true' : undefined}
								data-sveltekit-reset="off"
							>
								<State
									tone={r.fail ? f.TONE.severity[r.severity] : r.pass ? 'good' : 'quiet'}
									label={r.title}
								/>
								<span class="muted small">{where(r)}</span>
							</a>
						</li>
					{:else}
						<li class="pad muted">{filter ? 'No rule matches.' : 'Every rule passes.'}</li>
					{/each}
				</ul>
			</section>

			<div class="detail">
				{#if chosen}
					<a class="back small" href={withParams({ rule: null })}>All rules</a>
					<RuleView id={chosen} />
				{:else if o && o.score === null}
					<Empty
						title="Nothing to judge yet"
						detail="Read the switches first. Every rule then shows where it passes and where it fails."
					>
						<a class="btn" href="/devices">Go to devices</a>
					</Empty>
				{:else if o}
					<div class="figures">
						<Figure label="Policy score" value={f.round(o.score ?? 0)} detail="of 100, all switches" />
						<Figure
							label="Rules failing"
							value={f.n(failing.length)}
							detail="of {f.n(rules.data.length)}, {fixable.length} with a fix"
						/>
						<Figure
							label="Accepted for now"
							value={f.n(active.length)}
							detail="exceptions with an end date"
							href="/compliance?tab=exceptions"
						/>
					</div>
					<section class="panel">
						<header><h2>802.1X on edge ports</h2></header>
						<ul class="shares">
							{#each IDENTITY as [key, label, tone] (key)}
								<li>
									<a href={portsWith(`identity:${key}`)}>
										<span><State tone={f.TONE.identity[key]} {label} /></span>
										<Meter value={o.identity[key] ?? 0} max={checked} {tone} width={220} />
										<span class="num">{f.ports(o.identity[key] ?? 0)}</span>
										<span class="num muted">{f.percent(o.identity[key] ?? 0, checked)}</span>
									</a>
								</li>
							{/each}
						</ul>
					</section>
					<section class="panel">
						<header><h2>By pack</h2></header>
						<table class="plain">
							<thead><tr><th>Pack</th><th>Checks that pass</th><th class="num">Rules failing</th></tr></thead>
							<tbody>
								{#each packs as p (p.name)}
									<tr>
										<td>{p.name}</td>
										<td>
											<span class="row">
												<Meter value={p.pass} max={p.pass + p.fail} width={160} /><span class="num">
													{f.percent(p.pass, p.pass + p.fail)}
												</span>
											</span>
										</td>
										<td class="num">{p.failing} of {p.rules}</td>
									</tr>
								{/each}
							</tbody>
						</table>
					</section>
					<p class="muted small">
						Choose a rule on the left to see why it exists, where it fails and how to fix it.
					</p>
				{/if}
			</div>
		</div>
	{/if}
</div>

<style>
	.page.split {
		display: flex;
		flex-direction: column;
		height: 100%;
		padding-bottom: 0;
	}
	.columns {
		flex: 1;
		display: grid;
		grid-template-columns: minmax(280px, 360px) minmax(0, 1fr);
		gap: 20px;
		min-height: 0;
	}
	.list {
		display: flex;
		flex-direction: column;
		min-height: 0;
		margin-bottom: 18px;
		overflow: hidden;
	}
	.tools {
		display: grid;
		gap: 8px;
		padding: 12px;
		border-bottom: 1px solid var(--line);
	}
	.list ul {
		overflow-y: auto;
	}
	.list a {
		display: grid;
		gap: 1px;
		padding: 8px 14px;
		text-decoration: none;
	}
	.list a :global(.state) {
		white-space: normal;
		align-items: baseline;
	}
	.list a .muted {
		padding-left: 16px;
	}
	.list a:hover {
		background: var(--wash);
	}
	.list a[aria-current] {
		background: var(--press);
	}
	.list li + li {
		border-top: 1px solid var(--line);
	}
	.detail {
		display: grid;
		align-content: start;
		gap: 16px;
		min-height: 0;
		padding: 2px 4px 80px 0;
		overflow-y: auto;
	}
	.back {
		display: none;
	}
	.figures {
		display: flex;
		flex-wrap: wrap;
		gap: 4px 10px;
		margin-left: -14px;
	}
	.shares {
		padding: 8px;
	}
	.shares a {
		display: grid;
		grid-template-columns: 110px 220px 90px 50px;
		align-items: center;
		gap: 12px;
		padding: 6px 8px;
		border-radius: var(--r);
		text-decoration: none;
	}
	.shares a:hover {
		background: var(--wash);
	}
	.shares .num {
		text-align: right;
	}
	@media (max-width: 1000px) {
		.columns {
			grid-template-columns: minmax(0, 1fr);
			overflow-y: auto;
		}
		.columns.chosen .list,
		.columns:not(.chosen) .detail {
			display: none;
		}
		.detail {
			overflow: visible;
		}
		.back {
			display: block;
		}
	}
</style>
