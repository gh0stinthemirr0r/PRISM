<script lang="ts">
	import Plus from '@lucide/svelte/icons/plus';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import type { PlanSummary } from '#lib/api/types.ts';
	import { isOpen, KIND } from '#lib/change/kinds.ts';
	import { planner } from '#lib/change/draft.svelte.ts';
	import * as f from '#lib/format.ts';
	import { setParams } from '#lib/links.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { live } from '#lib/state/live.svelte.ts';
	import Choice from '#lib/ui/Choice.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Head from '#lib/ui/Head.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import State from '#lib/ui/State.svelte';

	const plans = live('plans.list', () => ({ limit: 500 }), 'plans');
	const show = $derived(page.url.searchParams.get('show') === 'open' ? 'open' : 'all');
	const open = $derived(plans.data?.filter((p) => isOpen(p.state)) ?? []);
	const rows = $derived(show === 'open' ? open : (plans.data ?? []));
	const real = $derived(
		(app.status?.devices ?? 0) >
			(app.status?.lab.running || app.status?.lab.present ? app.status.lab.devices : 0)
	);

	/** What is worth saying about a plan besides its state. */
	function note(p: PlanSummary) {
		if (p.message) return p.message;
		if (p.stuck && p.state === 'draft') return 'A value is missing, or something is in the way';
		if (p.window && isOpen(p.state))
			return `${p.window.automatic ? 'Starts by itself' : 'May run'} from ${f.when(p.window.from)}`;
		return '';
	}
	const start = () => {
		planner.reset();
		void goto('/changes/new');
	};
</script>

<div class="page">
	<Head title="Changes">
		<button class="btn primary" type="button" onclick={start}><Plus size={15} />Plan a change</button>
	</Head>
	<Problem error={plans.error} />
	{#if real && app.status && !app.status.live}
		<p class="muted">
			Changes to real switches are switched off. You can plan and rehearse, and <a href="/settings#live">
				allow them for a while
			</a> when it is time.
		</p>
	{/if}
	{#if plans.data?.length}
		<Choice
			value={show}
			label="Which plans"
			onchange={(v) => setParams({ show: v === 'open' ? 'open' : null })}
			options={[
				{ value: 'all', label: 'All', count: f.n(plans.data.length) },
				{ value: 'open', label: 'Open', count: f.n(open.length) }
			]}
		/>
		<div class="panel">
			<table class="plain">
				<thead>
					<tr>
						<th>Change</th><th>State</th><th>Risk</th><th class="num">Switches</th><th class="num">
							Ports
						</th><th>By</th>
					</tr>
				</thead>
				<tbody>
					{#each rows as p (p.id)}
						<tr>
							<td>
								<a href="/changes/{p.id}"><strong>{p.title}</strong></a>
								<span class="muted small">
									<span class="num">{p.id}</span> · {KIND[p.kind] ?? p.kind}{p.ticket
										? ` · ${p.ticket}`
										: ''}{p.lab ? ' · simulated' : ''}
								</span>
							</td>
							<td>
								{const [tone, label] = $derived(f.planState(p))}
								<State {tone} {label} />
								{#if note(p)}<span class="muted small line">{note(p)}</span>{/if}
							</td>
							<td><State tone={f.TONE.risk[p.risk]} label={f.RISK[p.risk]} /></td>
							<td class="num">{f.n(p.devices)}</td>
							<td class="num">{p.ports || ''}</td>
							<td class="nowrap">{p.createdBy}<span class="muted small line">{f.ago(p.createdAt)}</span></td>
						</tr>
					{:else}
						<tr><td colspan="6" class="muted">Nothing is waiting for anybody.</td></tr>
					{/each}
				</tbody>
			</table>
		</div>
	{:else if plans.data}
		<Empty
			title="No changes yet"
			detail="Every change is planned first, can be rehearsed on simulated copies, needs an approval, is checked after it ran, and can be undone."
		>
			<button class="btn" type="button" onclick={() => planner.start('park')}>Take back unused ports</button>
			<button class="btn" type="button" onclick={() => planner.start('remediate')}>
				Fix policy findings
			</button>
		</Empty>
	{/if}
</div>

<style>
	strong {
		font-weight: 600;
	}
	td:first-child a {
		display: block;
		text-decoration: none;
	}
	td:first-child a:hover {
		text-decoration: underline;
	}
	.line {
		display: block;
	}
	td {
		vertical-align: top;
	}
</style>
