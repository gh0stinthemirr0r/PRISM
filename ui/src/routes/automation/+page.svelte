<script lang="ts">
	import Ellipsis from '@lucide/svelte/icons/ellipsis';
	import Plus from '@lucide/svelte/icons/plus';
	import { call } from '#lib/api/client.ts';
	import type { ReportKind, Schedule } from '#lib/api/types.ts';
	import ScheduleEdit from '#lib/automation/ScheduleEdit.svelte';
	import { read, say } from '#lib/automation/timing.ts';
	import * as f from '#lib/format.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { live } from '#lib/state/live.svelte.ts';
	import Check from '#lib/ui/Check.svelte';
	import Confirm from '#lib/ui/Confirm.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Head from '#lib/ui/Head.svelte';
	import Menu from '#lib/ui/Menu.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import Save from '#lib/ui/Save.svelte';
	import State from '#lib/ui/State.svelte';
	import { scrolls } from '#lib/ui/scrolls.ts';

	const schedules = live('schedules.list', () => null, 'schedules', 'jobs');
	const reports = live('reports.list', () => null, 'jobs');
	const sources = live('sources.list', () => null, 'sources');

	let editing = $state(false);
	let edited = $state.raw<Schedule>();
	let removing = $state(false);
	let doomed = $state.raw<Schedule>();

	const REPORT: Partial<Record<ReportKind, string>> = {
		reclaim: 'ports to take back',
		compliance: 'compliance',
		devices: 'devices',
		ports: 'ports',
		audit: 'the audit log'
	};
	function what(s: Schedule): string {
		const t = s.task;
		if (t.kind === 'sync')
			return `Synchronizes ${sources.data?.find((x) => x.id === t.source)?.name ?? 'a source that is gone'}`;
		if (t.kind === 'collect') return t.query ? `Reads switches that match ${t.query}` : 'Reads every switch';
		return `Writes a report on ${REPORT[t.report] ?? t.report}, ${t.format.toUpperCase()}${t.query ? `, for ${t.query}` : ''}`;
	}
	function edit(s?: Schedule) {
		edited = s;
		editing = true;
	}
	async function run(s: Schedule) {
		try {
			const job = await call('schedules.run', { id: s.id! });
			app.toast({
				tone: 'plain',
				title: `${s.name} has started`,
				action: { label: 'Follow it', href: `/activity?job=${job.id}` }
			});
		} catch (e) {
			app.fail(e);
		}
	}
	async function enable(s: Schedule, enabled: boolean) {
		const { id, name, task, cron, timezone, everyOtherWeek, catchUp } = s;
		try {
			await call('schedules.save', { id, name, task, cron, timezone, everyOtherWeek, catchUp, enabled });
		} catch (e) {
			app.fail(e);
			schedules.reload();
		}
	}
	const local = Intl.DateTimeFormat().resolvedOptions().timeZone;
</script>

<div class="page">
	<Head
		title="Automation"
		note="Work that starts by itself. PRISM has to be open for it, in the background is enough."
	>
		<button class="btn primary" type="button" onclick={() => edit()}><Plus size={15} />New schedule</button>
	</Head>
	<Problem error={schedules.error} />

	{#if schedules.data?.length}
		<section class="panel">
			<div class="scroll" {@attach scrolls}>
				<table class="plain">
					<thead>
						<tr><th class="wide">Schedule</th><th>When</th><th>Next</th><th>Last</th><th></th><th></th></tr>
					</thead>
					<tbody>
						{#each schedules.data as s (s.id)}
							<tr class={{ off: !s.enabled }}>
								<td>
									<button class="link" type="button" onclick={() => edit(s)}>
										<strong>{s.name}</strong>
									</button>
									<span class="muted small line">{what(s)}</span>
								</td>
								<td>
									{say(read(s.cron, s.everyOtherWeek)) ?? s.timing}
									{#if s.timezone !== local}<span class="muted small line">
											{s.timezone.replaceAll('_', ' ')}
										</span>{/if}
								</td>
								<td class="nowrap">
									{#if s.nextRun}<span title={f.when(s.nextRun)}>{f.when(s.nextRun)}</span>{:else}<span
											class="faint"
										>
											Off
										</span>{/if}
								</td>
								<td class="nowrap">
									{#if s.lastRun}
										<a class="plain-link" href="/activity?job={s.lastJob}">
											{#if s.lastState}<State
													tone={f.TONE.job[s.lastState]}
													label={f.JOB[s.lastState]}
												/>{/if}
											<span class="muted small line">{f.ago(s.lastRun)}</span>
										</a>
									{:else}<span class="faint">Not yet</span>{/if}
								</td>
								<td class="nowrap">
									<Check checked={s.enabled} label="On" onchange={(on) => enable(s, on)} />
								</td>
								<td class="num">
									<Menu label="More for {s.name}" class="btn quiet small icon">
										{#snippet button()}<Ellipsis size={16} />{/snippet}
										<button type="button" onclick={() => run(s)}>Run now</button>
										<button type="button" onclick={() => edit(s)}>Change</button>
										<hr />
										<button
											type="button"
											onclick={() => {
												doomed = s;
												removing = true;
											}}
										>
											Delete
										</button>
									</Menu>
								</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
		</section>
	{:else if schedules.data}
		<Empty
			title="Nothing runs by itself yet"
			detail="Read every switch in the early morning, for example, and have a report ready when the day starts."
		>
			<button class="btn" type="button" onclick={() => edit()}>New schedule</button>
		</Empty>
	{/if}

	<section class="panel">
		<header>
			<h2 class="grow">Reports</h2>
			{#if reports.data?.length}<span class="muted small">
					Written by schedules. The newest 60 are kept.
				</span>{/if}
		</header>
		<Problem error={reports.error} compact />
		{#if reports.data?.length}
			<div class="scroll" {@attach scrolls}>
				<table class="plain">
					<thead><tr><th class="wide">File</th><th>Written</th><th class="num">Size</th><th></th></tr></thead>
					<tbody>
						{#each reports.data as r (r.name)}
							<tr>
								<td class="mono">{r.name}</td>
								<td class="nowrap" title={f.when(r.createdAt)}>{f.ago(r.createdAt)}</td>
								<td class="num nowrap">{f.bytes(r.bytes)}</td>
								<td class="num"><Save kind="report" format="json" query={r.name} class="btn small" /></td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
		{:else if reports.data}
			<p class="muted pad">Reports that schedules write appear here.</p>
		{/if}
	</section>
</div>

<ScheduleEdit bind:open={editing} schedule={edited} />
<Confirm
	bind:open={removing}
	title="Delete {doomed?.name}?"
	verb="Delete"
	work={() => call('schedules.remove', { id: doomed!.id! })}
>
	<p>Reports it has written stay.</p>
</Confirm>

<style>
	.wide {
		width: 38%;
	}
	.line {
		display: block;
	}
	strong {
		font-weight: 600;
	}
	.plain-link {
		text-decoration: none;
	}
	.off td:nth-child(-n + 4) {
		opacity: 0.6;
	}
</style>
