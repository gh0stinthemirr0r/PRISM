<script lang="ts">
	import { page } from '$app/state';
	import type { Job } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import JobView from '#lib/jobs/JobView.svelte';
	import { setParams } from '#lib/links.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { live } from '#lib/state/live.svelte.ts';
	import Choice from '#lib/ui/Choice.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Head from '#lib/ui/Head.svelte';
	import Meter from '#lib/ui/Meter.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import State from '#lib/ui/State.svelte';
	import { scrolls } from '#lib/ui/scrolls.ts';

	const KINDS: Record<string, string> = {
		collect: 'Reading',
		sync: 'Inventory',
		change: 'Changes',
		rehearsal: 'Rehearsals',
		report: 'Reports'
	};
	const stored = live('jobs.list', () => ({ limit: 500 }), 'jobs');
	/** What was stored, with what has happened since. */
	const all = $derived.by(() => {
		const byId = new Map<number, Job>();
		for (const j of [...(stored.data ?? []), ...app.jobs]) byId.set(j.id, j);
		return [...byId.values()].sort((a, b) => b.id - a.id);
	});

	const kind = $derived(page.url.searchParams.get('kind') ?? '');
	const troubled = (j: Job) => j.failures.length > 0 || j.state === 'failed' || j.state === 'interrupted';
	const matches = (j: Job, k: string) => !k || (k === 'failed' ? troubled(j) : j.kind === k);
	const rows = $derived(all.filter((j) => matches(j, kind)));
	const options = $derived(
		[['', 'All'] as const, ...Object.entries(KINDS), ['failed', 'With failures'] as const]
			.map(([value, label]) => ({ value, label, count: f.n(all.filter((j) => matches(j, value)).length) }))
			.filter((o) => o.value === '' || o.value === kind || o.count !== '0')
	);

	const id = $derived(Number(page.url.searchParams.get('job')) || undefined);
	const known = $derived(all.find((j) => j.id === id));
	// An older one that is no longer in the list may still be stored.
	const older = live('jobs.get', () => (id && stored.data && !known ? { id } : undefined));
	const job = $derived(known ?? older.data);
	const took = (j: Job) =>
		((j.finishedAt ? Date.parse(j.finishedAt) : f.now()) - Date.parse(j.startedAt)) / 1000;
	const LIMIT = 100;
	let more = $state(false);
</script>

<div class="page">
	<Head title="Activity" note="What PRISM does now, and what it did before. The last 500 jobs are kept." />
	<Problem error={stored.error} />
	{#if all.length}
		<Choice
			value={kind}
			label="Kind of job"
			{options}
			onchange={(k) => setParams({ kind: k || null, job: null })}
		/>
		<div class={['columns', { split: !!job || !!older.error }]}>
			<section class="panel" aria-label="Jobs">
				<div class="scroll" {@attach scrolls}>
					<table class="plain">
						<thead>
							<tr>
								<th class="what">Job</th><th>Result</th><th class="late">By</th><th>Started</th><th
									class="num late"
								>
									Took
								</th>
							</tr>
						</thead>
						<tbody>
							{#each more ? rows : rows.slice(0, LIMIT) as j (j.id)}
								<tr class={{ on: j.id === id }}>
									<td class="what">
										<a
											href="?{new URLSearchParams({ ...(kind ? { kind } : {}), job: String(j.id) })}"
											data-sveltekit-replacestate
											data-sveltekit-noscroll
											aria-current={j.id === id ? 'true' : undefined}
										>
											{j.title}
										</a>
									</td>
									<td class="nowrap">
										{#if j.state === 'running' && j.total}
											<span class="row">
												<Meter value={j.done} max={j.total} /><span class="num">
													{f.n(j.done)} of {f.n(j.total)}
												</span>
											</span>
										{:else}
											<State
												tone={f.TONE.job[j.state]}
												label={j.failures.length && j.state !== 'failed' && j.total
													? `${f.n(j.failures.length)} of ${f.n(j.total)} failed`
													: f.JOB[j.state]}
											/>
										{/if}
									</td>
									<td class="nowrap late">{j.actor}</td>
									<td class="nowrap" title={f.when(j.startedAt)}>{f.ago(j.startedAt)}</td>
									<td class="nowrap num late">{took(j) < 1 ? '< 1 s' : f.span(took(j))}</td>
								</tr>
							{:else}
								<tr><td colspan="5" class="muted">No such jobs.</td></tr>
							{/each}
						</tbody>
					</table>
				</div>
				{#if rows.length > LIMIT && !more}
					<div class="pad">
						<button class="btn small" type="button" onclick={() => (more = true)}>
							Show all {f.n(rows.length)}
						</button>
					</div>
				{/if}
			</section>
			{#if job}
				<div class="detail">
					{#key job.id}<JobView {job} onclose={() => setParams({ job: null })} />{/key}
				</div>
			{:else if older.error}
				<div class="detail"><Problem error={older.error} /></div>
			{/if}
		</div>
	{:else if stored.data}
		<Empty
			title="Nothing has run yet"
			detail="Reading switches, synchronizing, changes and scheduled work show up here."
		/>
	{/if}
</div>

<style>
	.columns {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		align-items: start;
		gap: 16px;
	}
	.split {
		grid-template-columns: minmax(0, 1fr) minmax(320px, 430px);
	}
	.what {
		width: 45%;
	}
	.what a {
		text-decoration: none;
	}
	.what a:hover {
		text-decoration: underline;
	}
	.on {
		background: var(--press);
	}
	.detail {
		position: sticky;
		top: 16px;
	}
	@media (max-width: 1150px) {
		.split .late {
			display: none;
		}
	}
	@media (max-width: 900px) {
		.split {
			grid-template-columns: minmax(0, 1fr);
		}
		.detail {
			position: static;
			grid-row: 1;
		}
	}
</style>
