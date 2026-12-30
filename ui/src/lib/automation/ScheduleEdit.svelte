<script lang="ts">
	import { untrack } from 'svelte';
	import { call } from '#lib/api/client.ts';
	import type { Format, ReportKind, ScheduleInput, Task } from '#lib/api/types.ts';
	import { action, live } from '#lib/state/live.svelte.ts';
	import Check from '#lib/ui/Check.svelte';
	import Choice from '#lib/ui/Choice.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import { HOURS, read, RHYTHMS, time, WEEKDAYS, write, type Rhythm } from './timing.ts';

	/** One schedule: what it does and when. */
	let { open = $bindable(), schedule }: { open: boolean; schedule?: ScheduleInput } = $props();

	const here = Intl.DateTimeFormat().resolvedOptions().timeZone;
	const ZONES = Intl.supportedValuesOf('timeZone');
	const REPORTS: { value: ReportKind; label: string }[] = [
		{ value: 'reclaim', label: 'Ports to take back' },
		{ value: 'compliance', label: 'Compliance' },
		{ value: 'devices', label: 'Devices' },
		{ value: 'ports', label: 'Ports' },
		{ value: 'audit', label: 'Audit log' }
	];
	const FORMATS: { value: Format; label: string }[] = [
		{ value: 'xlsx', label: 'Excel workbook' },
		{ value: 'csv', label: 'CSV' },
		{ value: 'html', label: 'Page to print' },
		{ value: 'json', label: 'JSON' }
	];

	const sources = live('sources.list', () => (open ? null : undefined), 'sources');
	const catalysts = $derived(sources.data?.filter((s) => s.kind === 'catalyst') ?? []);

	let name = $state('');
	let kind = $state<Task['kind']>('collect');
	let query = $state('');
	let source = $state(0);
	let report = $state<ReportKind>('reclaim');
	let format = $state<Format>('xlsx');
	let timing = $state(read('0 6 * * *'));
	let timezone = $state(here);
	let catchUp = $state(true);
	let enabled = $state(true);

	// Every opening starts from what is stored, not from what was typed last time.
	$effect(() => {
		if (!open) return;
		untrack(() => {
			save.clear();
			const s = schedule;
			const task = s?.task;
			name = s?.name ?? '';
			kind = task?.kind ?? 'collect';
			query = task && task.kind !== 'sync' ? task.query : '';
			source = task?.kind === 'sync' ? task.source : 0;
			report = task?.kind === 'report' ? task.report : 'reclaim';
			format = task?.kind === 'report' ? task.format : 'xlsx';
			timing = read(s?.cron ?? '0 6 * * *', s?.everyOtherWeek);
			timezone = s?.timezone ?? here;
			catchUp = s?.catchUp ?? true;
			enabled = s?.enabled ?? true;
		});
	});

	const task = $derived<Task>(
		kind === 'collect'
			? { kind, query }
			: kind === 'sync'
				? { kind, source: source || (catalysts[0]?.id ?? 0) }
				: { kind, report, format, query }
	);
	const input = $derived<ScheduleInput>({
		id: schedule?.id ?? null,
		name,
		task,
		...write(timing),
		timezone,
		catchUp,
		enabled
	});
	const next = live('schedules.preview', () => (open ? input : undefined));

	const suggested = $derived(
		kind === 'collect'
			? 'Read every switch'
			: kind === 'sync'
				? `Synchronize ${catalysts.find((c) => c.id === source)?.name ?? catalysts[0]?.name ?? 'Catalyst Center'}`
				: `Report: ${REPORTS.find((r) => r.value === report)?.label}`
	);
	const save = action(async () => {
		await call('schedules.save', { ...$state.snapshot(input), name: name.trim() || suggested });
		open = false;
	});
	const when = (iso: string) =>
		new Date(iso).toLocaleString(undefined, {
			weekday: 'short',
			month: 'short',
			day: 'numeric',
			hour: '2-digit',
			minute: '2-digit',
			timeZone: timezone
		});
</script>

<Dialog bind:open title={schedule?.id ? 'Change schedule' : 'New schedule'} width={560}>
	<form
		id="schedule"
		class="stack wide"
		onsubmit={(e) => {
			e.preventDefault();
			void save.run();
		}}
	>
		<Choice
			bind:value={kind}
			label="What it does"
			options={[
				{ value: 'collect', label: 'Read switches' },
				{ value: 'sync', label: 'Synchronize a source' },
				{ value: 'report', label: 'Write a report' }
			]}
		/>
		{#if kind === 'sync'}
			{#if sources.data && !catalysts.length}
				<p class="muted">
					There is no Catalyst Center to synchronize. <a href="/sources?add=catalyst">Connect one</a>
				</p>
			{:else}
				<Field label="Source">
					{#snippet children({ id })}
						<select
							{id}
							class="input"
							bind:value={() => source || catalysts[0]?.id, (v) => (source = v ?? 0)}
						>
							{#each catalysts as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
						</select>
					{/snippet}
				</Field>
			{/if}
		{:else}
			{#if kind === 'report'}
				<div class="two">
					<Field label="Report">
						{#snippet children({ id })}
							<select {id} class="input" bind:value={report}>
								{#each REPORTS as r (r.value)}<option value={r.value}>{r.label}</option>{/each}
							</select>
						{/snippet}
					</Field>
					<Field label="Format">
						{#snippet children({ id })}
							<select {id} class="input" bind:value={format}>
								{#each FORMATS as x (x.value)}<option value={x.value}>{x.label}</option>{/each}
							</select>
						{/snippet}
					</Field>
				</div>
			{/if}
			<Field
				label={kind === 'collect' ? 'Which switches' : 'Only what matches'}
				optional
				hint={kind === 'collect'
					? 'A search as on the Devices page, such as site:HQ. Empty means every switch.'
					: 'A search as on the page with the same name. Empty means everything.'}
			>
				{#snippet children({ id, described })}
					<input {id} class="input mono" spellcheck="false" aria-describedby={described} bind:value={query} />
				{/snippet}
			</Field>
		{/if}

		<div class="when">
			<Field label="How often">
				{#snippet children({ id })}
					<select
						{id}
						class="input"
						value={timing.rhythm}
						onchange={(e) =>
							(timing = { ...timing, cron: write(timing).cron, rhythm: e.currentTarget.value as Rhythm })}
					>
						{#each RHYTHMS as r (r.value)}<option value={r.value}>{r.label}</option>{/each}
					</select>
				{/snippet}
			</Field>
			{#if timing.rhythm === 'custom'}
				<Field label="Minute, hour, day, month, weekday">
					{#snippet children({ id })}<input
							{id}
							class="input mono"
							spellcheck="false"
							bind:value={timing.cron}
						/>{/snippet}
				</Field>
			{:else}
				{#if timing.rhythm === 'weekly' || timing.rhythm === 'biweekly'}
					<Field label="On">
						{#snippet children({ id })}
							<select {id} class="input" bind:value={timing.weekday}>
								{#each WEEKDAYS as d, i (d)}<option value={i}>{d}</option>{/each}
							</select>
						{/snippet}
					</Field>
				{:else if timing.rhythm === 'monthly'}
					<Field label="On day">
						{#snippet children({ id })}
							<select {id} class="input" bind:value={timing.date}>
								{#each { length: 28 }, i}<option value={i + 1}>{i + 1}</option>{/each}
								<option value={0}>Last day</option>
							</select>
						{/snippet}
					</Field>
				{/if}
				{#if timing.rhythm === 'hours'}
					<Field label="Hours between">
						{#snippet children({ id })}
							<select {id} class="input" bind:value={timing.every}>
								{#each HOURS as h (h)}<option value={h}>{h}</option>{/each}
							</select>
						{/snippet}
					</Field>
					<Field label="Minutes past the hour">
						{#snippet children({ id })}<input
								{id}
								class="input"
								type="number"
								min="0"
								max="59"
								bind:value={timing.minute}
							/>{/snippet}
					</Field>
				{:else}
					<Field label="At">
						{#snippet children({ id })}
							<input
								{id}
								class="input"
								type="time"
								required
								value={time(timing)}
								onchange={(e) => {
									const [h, m] = e.currentTarget.value.split(':').map(Number);
									if (h !== undefined && m !== undefined) timing = { ...timing, hour: h, minute: m };
								}}
							/>
						{/snippet}
					</Field>
				{/if}
			{/if}
		</div>
		<Field label="Time zone">
			{#snippet children({ id })}
				<select {id} class="input" bind:value={timezone}>
					{#if !ZONES.includes(timezone)}<option value={timezone}>{timezone}</option>{/if}
					{#each ZONES as z (z)}<option value={z}>{z.replaceAll('_', ' ')}</option>{/each}
				</select>
			{/snippet}
		</Field>
		{#if next.error}
			<Problem error={next.error} compact />
		{:else if next.data}
			<p class="muted small">Next: {next.data.slice(0, 3).map(when).join('; ')}</p>
		{/if}

		<Check
			bind:checked={catchUp}
			label="Catch up after PRISM was closed"
			hint="A run that was missed starts when PRISM is opened again."
		/>
		<Check bind:checked={enabled} label="On" />
		<Field label="Name" optional>
			{#snippet children({ id })}<input
					{id}
					class="input"
					maxlength="80"
					placeholder={suggested}
					bind:value={name}
				/>{/snippet}
		</Field>
		<Problem error={save.error} compact />
	</form>
	{#snippet footer()}
		<button class="btn quiet" type="button" onclick={() => (open = false)}>Cancel</button>
		<button
			class="btn primary"
			type="submit"
			form="schedule"
			aria-busy={save.busy}
			disabled={!!next.error || (kind === 'sync' && !catalysts.length)}
		>
			Save
		</button>
	{/snippet}
</Dialog>

<style>
	.two {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
		gap: 14px;
	}
	.when {
		display: flex;
		flex-wrap: wrap;
		gap: 14px;
	}
	.when > :global(.field) {
		flex: 1 1 140px;
	}
</style>
