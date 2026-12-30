<script lang="ts">
	import X from '@lucide/svelte/icons/x';
	import { call } from '#lib/api/client.ts';
	import type { Job, JobFailure } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { action } from '#lib/state/live.svelte.ts';
	import Meter from '#lib/ui/Meter.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import State from '#lib/ui/State.svelte';

	/** One job: how far it is, or how it ended and what to do about what failed. */
	let { job, onclose }: { job: Job; onclose: () => void } = $props();

	/** Forty switches with the same wrong password are one problem, not forty. */
	const groups = $derived.by(() => {
		const out = new Map<string, { error: JobFailure['error']; items: JobFailure[] }>();
		for (const x of job.failures) {
			// The switch's own name in a message does not make it another problem.
			const key = `${x.error.code} ${x.error.message.replaceAll(x.label, '')} ${x.error.hint ?? ''}`;
			(out.get(key) ?? out.set(key, { error: x.error, items: [] }).get(key)!).items.push(x);
		}
		return [...out.values()].sort((a, b) => b.items.length - a.items.length);
	});
	const failed = $derived(job.failures.flatMap((x) => (x.deviceId === null ? [] : [x.deviceId])));
	const took = $derived(
		((job.finishedAt ? Date.parse(job.finishedAt) : f.now()) - Date.parse(job.startedAt)) / 1000
	);

	const again = action(async (ids: number[]) => {
		const next = await call('devices.collect', { ids });
		app.toast({
			tone: 'plain',
			title: `Reading ${f.switches(ids.length)} again`,
			action: { label: 'Follow it', href: `/activity?job=${next.id}` }
		});
	});
	const cancel = action(() => call('jobs.cancel', { id: job.id }));
	const SHOWN = 12;
	let all = $state.raw(new Set<string>());
</script>

<section class="panel" aria-label={job.title}>
	<header>
		<h2 class="grow">{job.title}</h2>
		<button class="btn quiet small icon" type="button" aria-label="Close" onclick={onclose}>
			<X size={16} />
		</button>
	</header>
	<div class="pad stack wide">
		<div class="stack">
			<p><State tone={f.TONE.job[job.state]} label={f.JOB[job.state]} /></p>
			<p class="muted small">
				{job.actor}, {f.when(job.startedAt)}, {job.state === 'running'
					? `for ${f.span(took)}`
					: `took ${took < 1 ? 'less than a second' : f.span(took)}`}
			</p>
		</div>
		{#if job.state === 'running'}
			<div class="stack" aria-live="off">
				{#if job.total}
					<Meter value={job.done} max={job.total} width={380} />
					<p class="num">
						{f.n(job.done)} of {f.n(job.total)}{job.failures.length
							? `, ${f.n(job.failures.length)} failed`
							: ''}
					</p>
				{/if}
				{#if job.current.length}
					<p class="muted small mono">
						{job.current.slice(0, 8).join(', ')}{job.current.length > 8
							? ` and ${job.current.length - 8} more`
							: ''}
					</p>
				{/if}
				<div>
					<button class="btn small" type="button" aria-busy={cancel.busy} onclick={() => cancel.run()}>
						Stop
					</button>
				</div>
				{#if job.kind === 'change'}<p class="muted small">
						Switches that are being changed are finished first. The ones that have not started stay as they
						are.
					</p>{/if}
				<Problem error={cancel.error} compact />
			</div>
		{:else if job.total}
			<p class="num">
				{f.n(job.done - job.failures.length)} of {f.n(job.total)} done{job.failures.length
					? `, ${f.n(job.failures.length)} failed`
					: ''}{job.done < job.total ? `, ${f.n(job.total - job.done)} not started` : ''}
			</p>
		{/if}
		{#if job.message}<p>{job.message}</p>{/if}
		{#if job.plan}<div><a class="btn small" href="/changes/{job.plan}">Open the change</a></div>{/if}

		{#each groups as g (g.items[0]!.label)}
			{const key = $derived(g.items[0]!.label)}
			{const shown = $derived(all.has(key) ? g.items : g.items.slice(0, SHOWN))}
			<div class="failure">
				<Problem error={g.error} compact>
					<ul class="who">
						{#each shown as x (x.label)}
							<li>
								{#if x.deviceId !== null}<a class="mono" href="/devices/{x.deviceId}">
										{x.label}
									</a>{:else}<span class="mono">{x.label}</span>{/if}
							</li>
						{/each}
						{#if g.items.length > shown.length}
							<li>
								<button class="link" type="button" onclick={() => (all = new Set([...all, key]))}>
									{f.n(g.items.length - shown.length)} more
								</button>
							</li>
						{/if}
					</ul>
				</Problem>
			</div>
		{/each}
		{#if job.kind === 'collect' && job.state !== 'running' && failed.length}
			<div class="row">
				<button class="btn" type="button" aria-busy={again.busy} onclick={() => again.run(failed)}>
					Read {failed.length === 1 ? 'it' : `these ${failed.length}`} again
				</button>
				<Problem error={again.error} compact />
			</div>
		{/if}
	</div>
</section>

<style>
	.who {
		display: flex;
		flex-wrap: wrap;
		gap: 2px 14px;
		margin-top: 6px;
	}
</style>
