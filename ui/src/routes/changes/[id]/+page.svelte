<script lang="ts">
	import Ellipsis from '@lucide/svelte/icons/ellipsis';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { call, saveExport } from '#lib/api/client.ts';
	import type { PlanDevice, Trial } from '#lib/api/types.ts';
	import Approve from '#lib/change/Approve.svelte';
	import DeviceSteps from '#lib/change/DeviceSteps.svelte';
	import { KIND } from '#lib/change/kinds.ts';
	import Lifecycle from '#lib/change/Lifecycle.svelte';
	import * as f from '#lib/format.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { action, live } from '#lib/state/live.svelte.ts';
	import Choice from '#lib/ui/Choice.svelte';
	import Code from '#lib/ui/Code.svelte';
	import Confirm from '#lib/ui/Confirm.svelte';
	import Diff from '#lib/ui/Diff.svelte';
	import Head from '#lib/ui/Head.svelte';
	import Menu from '#lib/ui/Menu.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import State from '#lib/ui/State.svelte';

	const id = $derived(Number(page.params.id));
	const answer = live('plans.get', () => ({ id }), 'plans');
	const plan = $derived(answer.data);
	const job = $derived(app.jobs.find((j) => j.state === 'running' && j.plan === id));

	let approving = $state(false);
	let running = $state(false);
	let undoing = $state(false);
	let withdrawing = $state(false);

	// ── The switch that is shown in detail ────────────────────────────────
	let chosen = $state(0);
	/** Until somebody chooses: whatever went wrong, or is happening right now. */
	const telling = $derived(
		['stranded', 'unknown', 'rolled-back', 'unchanged', 'running']
			.map((state) => plan?.runs.find((r) => r.state === state)?.deviceId)
			.find((x) => x !== undefined)
	);
	const device = $derived(plan?.devices.find((d) => d.deviceId === (chosen || telling)) ?? plan?.devices[0]);
	const run = $derived(plan?.runs.find((r) => r.deviceId === device?.deviceId));
	const trial = $derived(plan?.rehearsal?.devices.find((r) => r.deviceId === device?.deviceId));
	type Part = 'diff' | 'commands' | 'rollback' | 'steps';
	let part = $state<Part>();
	const shown = $derived<Part>(
		run
			? (part ?? (run.state === 'waiting' ? 'diff' : 'steps'))
			: part === 'steps'
				? 'diff'
				: (part ?? 'diff')
	);

	const waves = $derived.by(() => {
		const all = new Map<number, PlanDevice[]>();
		for (const d of plan?.devices ?? []) all.set(d.wave, [...(all.get(d.wave) ?? []), d]);
		return [...all];
	});
	const TRIAL: Record<Trial, [f.Tone, string]> = {
		passed: ['good', 'Rehearsed there and back'],
		failed: ['critical', 'Rehearsal failed'],
		inconclusive: ['warn', 'Rehearsal says nothing']
	};
	const ports = $derived(plan?.devices.reduce((s, d) => s + d.plan.ports.length, 0) ?? 0);
	const commands = $derived(plan?.devices.reduce((s, d) => s + d.plan.commands.length, 0) ?? 0);
	const blockers = $derived(
		plan?.devices.flatMap((d) => d.plan.blockers.map((b) => ({ host: d.hostname, text: b }))) ?? []
	);
	const needs = $derived([...new Set(plan?.devices.flatMap((d) => d.plan.needs) ?? [])]);
	const stuck = $derived(blockers.length > 0 || needs.length > 0);
	const effects = $derived.by(() => {
		const all = new Map<string, { title: string; fixed: number; broken: number }>();
		for (const e of plan?.devices.flatMap((d) => d.plan.effects) ?? []) {
			const old = all.get(e.rule) ?? { title: e.title, fixed: 0, broken: 0 };
			all.set(e.rule, { title: e.title, fixed: old.fixed + e.fixed, broken: old.broken + e.broken });
		}
		return [...all].sort((a, b) => b[1].broken - a[1].broken || b[1].fixed - a[1].fixed);
	});
	const left = $derived([
		...(plan?.excluded.map((s) => ({ ...s, host: '' })) ?? []),
		...(plan?.devices.flatMap((d) => d.plan.skipped.map((s) => ({ ...s, host: d.hostname }))) ?? [])
	]);
	const reverted = $derived(
		plan?.runs.filter((r) => ['verified', 'stranded', 'unknown'].includes(r.state)).length ?? 0
	);

	// ── Things to do ──────────────────────────────────────────────────────
	const rehearse = action(async () => {
		try {
			await call('plans.rehearse', { id });
		} catch (e) {
			app.fail(e);
		}
	});
	const again = action(async () => {
		try {
			const next = await call('plans.renew', { id });
			await goto(`/changes/${next.id}`);
		} catch (e) {
			app.fail(e);
		}
	});
	async function evidence() {
		try {
			const name = await saveExport({ kind: 'evidence', format: 'json', query: '', id });
			if (name) app.toast({ tone: 'good', title: `Saved ${name}` });
		} catch (e) {
			app.fail(e);
		}
	}
</script>

<div class="page">
	{#if answer.error}
		<Problem error={answer.error}>
			<a class="btn small" style:margin-top="10px" href="/changes">All changes</a>
		</Problem>
	{:else if plan}
		<Head title={plan.input.title}>
			{#if job}
				<span class="muted num" aria-live="polite">
					{job.total ? `${job.done} of ${job.total}` : 'Starting'}
				</span>
				<button
					class="btn"
					type="button"
					onclick={() => call('jobs.cancel', { id: job.id }).catch((e) => app.fail(e))}
				>
					Stop
				</button>
			{:else if plan.state === 'draft' || plan.state === 'approved'}
				<button
					class={['btn', { primary: plan.state === 'draft' && !plan.rehearsal && !stuck }]}
					type="button"
					aria-busy={rehearse.busy}
					disabled={stuck}
					onclick={() => rehearse.run()}
				>
					{plan.rehearsal ? 'Rehearse again' : 'Rehearse'}
				</button>
				{#if plan.state === 'draft'}
					<button
						class={['btn', { primary: !!plan.rehearsal && !stuck }]}
						type="button"
						disabled={stuck}
						onclick={() => (approving = true)}
					>
						Approve
					</button>
				{:else}
					<button class="btn primary" type="button" onclick={() => (running = true)}>Carry out</button>
				{/if}
			{:else if plan.state !== 'running' && reverted && !plan.undoneBy}
				<button class="btn" type="button" onclick={() => (undoing = true)}>Undo</button>
			{/if}
			<Menu label="More" class="btn icon">
				{#snippet button()}<Ellipsis size={16} />{/snippet}
				<button type="button" onclick={evidence}>Save signed evidence</button>
				<button type="button" onclick={() => again.run()}>Plan it again from today’s state</button>
				{#if plan.state === 'draft' || plan.state === 'approved'}
					<hr />
					<button type="button" onclick={() => (withdrawing = true)}>Withdraw</button>
				{/if}
			</Menu>
		</Head>
		<p class="about muted">
			<span class="num">Plan {plan.id}</span>
			<span>{KIND[plan.input.intent.kind]}</span>
			<span class="num">{f.switches(plan.devices.length)}{ports ? `, ${f.ports(ports)}` : ''}</span>
			{#if plan.input.ticket}<span>{plan.input.ticket}</span>{/if}
			{#if plan.lab}<span>Simulated switches only</span>{/if}
			{#if plan.input.window}
				<span>
					{f.when(plan.input.window.from)} to {f.when(plan.input.window.until)}{plan.input.window.automatic
						? ', starts by itself'
						: ''}
				</span>
			{/if}
		</p>
		<div class="panel pad"><Lifecycle {plan} /></div>

		{#if blockers.length}
			<Problem error={{ message: 'This plan cannot be carried out.', hint: null, detail: null }}>
				<ul class="why">
					{#each blockers.slice(0, 12) as b, i (i)}<li><span class="mono">{b.host}</span> {b.text}</li>{/each}
				</ul>
			</Problem>
		{/if}
		{#if needs.length}
			<Problem
				error={{
					message: `${needs.length === 1 ? 'A value is' : 'Values are'} missing: ${f.and(needs.map(f.value))}.`,
					hint: `Enter ${needs.length === 1 ? 'it' : 'them'} once, then plan this change again.`,
					detail: null
				}}
			>
				<div class="row" style:margin-top="10px">
					<a class="btn small" href="/settings#values">Enter values</a>
					<button class="btn small" type="button" aria-busy={again.busy} onclick={() => again.run()}>
						Plan it again
					</button>
				</div>
			</Problem>
		{/if}
		{#if plan.state === 'cancelled'}
			<p class="muted">This plan was withdrawn{plan.finishedAt ? ` ${f.ago(plan.finishedAt)}` : ''}.</p>
		{:else if plan.message}
			<p><State tone={f.TONE.plan[plan.state]} label={plan.message} /></p>
		{/if}
		{#if plan.undoneBy}<p>Taken back by <a href="/changes/{plan.undoneBy}">plan {plan.undoneBy}</a>.</p>{/if}
		{#if plan.state === 'approved' && plan.approval}
			<p class="muted">
				Approved by {plan.approval.approver} until {f.when(plan.approval.expiresAt)}.
				{#if !plan.lab && !app.status?.live}Changes to real switches are still switched off. <a
						href="/settings#live"
					>
						Allow them for a while
					</a>.{/if}
			</p>
		{/if}

		<div class="split panel">
			<nav aria-label="Switches in this plan">
				{#each waves as [wave, list] (wave)}
					{#if waves.length > 1}<h3 class="muted small">
							{wave === 0 ? 'First, alone' : wave === waves.at(-1)?.[0] ? 'Then the rest' : 'Then a tenth'}
						</h3>{/if}
					<ul>
						{#each list as d (d.deviceId)}
							{const r = $derived(plan.runs.find((x) => x.deviceId === d.deviceId))}
							{const t = $derived(plan.rehearsal?.devices.find((x) => x.deviceId === d.deviceId))}
							<li>
								<button
									type="button"
									aria-current={d.deviceId === device?.deviceId ? 'true' : undefined}
									onclick={() => (chosen = d.deviceId)}
								>
									<span class="mono clip">{d.hostname}</span>
									<span class="small muted">
										{#if r}<State tone={f.TONE.run[r.state]} label={f.RUN[r.state]} />
										{:else if d.plan.blockers.length}<State tone="critical" label="Blocked" />
										{:else if t}<State tone={TRIAL[t.outcome][0]} label={TRIAL[t.outcome][1]} />
										{:else}{d.plan.ports.length
												? f.ports(d.plan.ports.length)
												: f.plural(d.plan.commands.length, 'command')}{/if}
									</span>
								</button>
							</li>
						{/each}
					</ul>
				{/each}
			</nav>
			{#if device}
				<div class="detail">
					<div class="row wrap">
						<h2><a class="mono" href="/devices/{device.deviceId}">{device.hostname}</a></h2>
						<span class="mono muted small" title="Where PRISM connects to">{device.endpoint}</span>
						<span class="muted small">{device.site}</span>
						<State tone={f.TONE.risk[device.plan.risk.level]} label="{f.RISK[device.plan.risk.level]} risk" />
						<span class="grow"></span>
						<Choice
							value={shown}
							label="What to show"
							onchange={(v) => (part = v)}
							options={[
								{ value: 'diff', label: 'Difference' },
								{ value: 'commands', label: 'Commands', count: f.n(device.plan.commands.length) },
								{ value: 'rollback', label: 'Way back', count: f.n(device.plan.rollback.length) },
								...(run ? [{ value: 'steps' as const, label: 'What happened' }] : [])
							]}
						/>
					</div>
					{#if trial && trial.outcome !== 'passed'}
						<p>
							<State tone={TRIAL[trial.outcome][0]} label={TRIAL[trial.outcome][1]} />:
							<span class="muted">{trial.detail}</span>
						</p>
					{/if}
					{#if shown !== 'steps' && !device.plan.commands.length && device.plan.needs.length}
						<p class="muted">There are no commands yet, because a value is missing.</p>
					{:else if shown === 'diff'}
						<Diff diff={device.plan.diff} height="52vh" />
					{:else if shown === 'commands'}
						<Code text={device.plan.commands.join('\n')} height="52vh" />
					{:else if shown === 'rollback'}
						<p class="muted small">Sent if the change cannot be verified, and offered as Undo afterwards.</p>
						<Code text={device.plan.rollback.join('\n')} height="48vh" />
					{:else if run}
						<DeviceSteps {run} />
					{/if}
				</div>
			{/if}
		</div>

		<div class="three">
			<section>
				<h2>Risk: {f.RISK[plan.risk.level].toLowerCase()}</h2>
				<table class="plain">
					<tbody>
						{#each plan.risk.reasons as r (r.text)}
							<tr>
								<td>{r.text}</td><td class="num muted" title="Points towards the risk score">{r.points}</td>
							</tr>
						{:else}
							<tr><td class="muted">Nothing about this change stands out.</td></tr>
						{/each}
					</tbody>
				</table>
			</section>
			<section>
				<h2>Effect on policy</h2>
				<table class="plain">
					<tbody>
						{#each effects as [rule, e] (rule)}
							<tr>
								<td><a href="/compliance?rule={rule}">{e.title}</a></td>
								<td class="num nowrap">
									{#if e.fixed}<span class="good">{f.n(e.fixed)} fixed</span>{/if}
									{#if e.broken}<span class="critical">{f.n(e.broken)} broken</span>{/if}
								</td>
							</tr>
						{:else}
							<tr><td class="muted">No rule comes out differently.</td></tr>
						{/each}
					</tbody>
				</table>
			</section>
			<section>
				<h2>About this plan</h2>
				<dl class="facts">
					<dt>Reason</dt>
					<dd class="pre">{plan.input.reason}</dd>
					<dt>Made by</dt>
					<dd>{plan.createdBy}, {f.when(plan.createdAt)}</dd>
					{#if plan.startedBy}<dt>Started by</dt>
						<dd>{plan.startedBy}, {f.when(plan.startedAt ?? plan.createdAt)}</dd>{/if}
					{#if plan.approval}
						<dt>Approved by</dt>
						<dd>
							{plan.approval.approver}, {f.when(plan.approval.at)}{plan.approval.signature ? ', signed' : ''}
						</dd>
					{/if}
					<dt>Fingerprint</dt>
					<dd class="mono" title={plan.hash}>{plan.hash.slice(0, 16)}</dd>
				</dl>
			</section>
		</div>

		{#if left.length}
			<details>
				<summary>Left alone: {f.n(left.length)}</summary>
				<table class="plain">
					<tbody>
						{#each left.slice(0, 500) as s, i (i)}
							<tr><td class="mono nowrap">{s.host} {s.target}</td><td class="muted">{s.reason}</td></tr>
						{/each}
					</tbody>
				</table>
			</details>
		{/if}

		<Approve bind:open={approving} {plan} />
		<Confirm
			bind:open={running}
			title="Carry out this change?"
			verb="Carry out"
			danger={!plan.lab}
			work={() => call('plans.run', { id })}
		>
			<p>
				PRISM sends {f.plural(commands, 'command')} to {f.switches(plan.devices.length)}{plan.lab
					? ', all simulated'
					: ''}. {plan.devices.length > 1
					? 'One switch goes first, and the others follow if it works. '
					: ''}Each one is checked before and after. If one cannot be verified, it is put back and nothing
				further starts.
			</p>
		</Confirm>
		<Confirm
			bind:open={undoing}
			title="Plan the way back?"
			verb="Plan the undo"
			danger={false}
			work={async () => {
				const next = await call('plans.undo', { id });
				await goto(`/changes/${next.id}`);
			}}
		>
			<p>
				This makes a new plan that restores {f.switches(reverted)}. It is approved and checked like any other
				change, so nothing happens yet.
			</p>
		</Confirm>
		<Confirm
			bind:open={withdrawing}
			title="Withdraw this plan?"
			verb="Withdraw"
			work={() => call('plans.cancel', { id })}
		>
			<p>It stays in the list and in the audit log, but can no longer be carried out.</p>
		</Confirm>
	{/if}
</div>

<style>
	.about {
		display: flex;
		flex-wrap: wrap;
		gap: 2px 18px;
		margin-top: -8px;
		font-size: 13px;
	}
	.why {
		display: grid;
		gap: 3px;
		margin-top: 6px;
	}
	.split {
		display: grid;
		grid-template-columns: 250px minmax(0, 1fr);
		min-height: 260px;
	}
	nav {
		max-height: 70vh;
		padding: 8px;
		overflow-y: auto;
		border-right: 1px solid var(--line);
	}
	nav h3 {
		padding: 8px 10px 3px;
		font-weight: 500;
	}
	nav button {
		display: grid;
		width: 100%;
		padding: 6px 10px;
		border-radius: var(--r);
	}
	nav button:hover {
		background: var(--wash);
	}
	nav [aria-current] {
		background: var(--press);
	}
	.detail {
		display: grid;
		align-content: start;
		gap: 12px;
		min-width: 0;
		padding: 12px 16px 16px;
	}
	.three {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(300px, 1fr));
		gap: 22px 28px;
		align-items: start;
	}
	.three section {
		display: grid;
		gap: 8px;
	}
	.three td {
		padding-inline: 0;
	}
	.three td + td {
		padding-left: 12px;
	}
	.pre {
		white-space: pre-wrap;
	}
	summary {
		cursor: pointer;
		font-weight: 600;
	}
	details table {
		margin-top: 8px;
	}
	@media (max-width: 1000px) {
		.split {
			grid-template-columns: 190px minmax(0, 1fr);
		}
	}
</style>
