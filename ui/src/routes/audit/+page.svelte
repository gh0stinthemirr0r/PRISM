<script lang="ts">
	import ShieldCheck from '@lucide/svelte/icons/shield-check';
	import { page } from '$app/state';
	import { ApiError, call } from '#lib/api/client.ts';
	import type { Entry } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import { setParams } from '#lib/links.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { action } from '#lib/state/live.svelte.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import ExportMenu from '#lib/ui/ExportMenu.svelte';
	import Head from '#lib/ui/Head.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import State from '#lib/ui/State.svelte';
	import { scrolls } from '#lib/ui/scrolls.ts';

	const PAGE = 100;
	const text = $derived(page.url.searchParams.get('q') ?? '');
	let entries = $state.raw<Entry[]>([]);
	let more = $state(false);
	let ready = $state(false);
	let error = $state.raw<ApiError>();
	let opened = $state(0);
	let asked = 0;

	/** Anything can be worth an entry, so all of these are watched. */
	const TOPICS = [
		'estate',
		'plans',
		'jobs',
		'policy',
		'settings',
		'credentials',
		'sources',
		'schedules',
		'approvers',
		'live',
		'lab',
		'terminals',
		'sessions',
		'vault'
	];
	$effect(() => {
		for (const t of TOPICS) app.tick(t);
		const mine = ++asked;
		call('audit.list', { text, limit: PAGE }).then(
			(list) => {
				if (mine !== asked) return;
				// Keep what was loaded further down while new entries arrive at the top.
				const last = list.at(-1)?.seq ?? 0;
				entries = [...list, ...(ready && list.length === PAGE ? entries.filter((e) => e.seq < last) : [])];
				more = ready ? more || list.length === PAGE : list.length === PAGE;
				ready = true;
				error = undefined;
			},
			(e: unknown) => {
				if (mine === asked) error = ApiError.from(e);
			}
		);
	});
	const older = action(async () => {
		const mine = asked;
		const list = await call('audit.list', { text, before: entries.at(-1)?.seq ?? null, limit: PAGE });
		if (mine !== asked) return;
		entries = [...entries, ...list];
		more = list.length === PAGE;
	});
	const verify = action(() => call('audit.verify'));
	let proof = $state.raw<Awaited<ReturnType<typeof verify.run>>>();

	function search(q: string) {
		ready = false;
		void setParams({ q });
	}

	const WORDS: Record<string, string> = {
		'approver.add': 'Added an approver',
		'approver.revoke': 'Revoked an approver',
		'credential.create': 'Added a credential',
		'credential.delete': 'Deleted a credential',
		'credential.update': 'Changed a credential',
		'device.algorithms': 'Changed the allowed SSH algorithms',
		'device.collect': 'Read switches',
		'device.create': 'Added a switch',
		'device.delete': 'Deleted a switch',
		'device.import': 'Imported switches',
		'device.trust-host-key': 'Accepted a new SSH identity',
		'device.update': 'Changed the details of a switch',
		'exception.add': 'Accepted a deviation',
		'exception.remove': 'Ended an exception',
		export: 'Saved an export',
		'lab.start': 'Started the simulated network',
		'lab.stop': 'Stopped the simulated network',
		'lab.tamper': 'Changed a simulated switch',
		'live.allow': 'Allowed changes to real switches',
		'live.stop': 'Stopped changes to real switches',
		'plan.approve': 'Approved a change',
		'plan.approve-refused': 'An approval was refused',
		'plan.cancel': 'Withdrew a plan',
		'plan.create': 'Planned a change',
		'plan.device': 'Changed a switch',
		'plan.export': 'Exported the evidence of a change',
		'plan.finish': 'Finished a change',
		'plan.rehearse': 'Rehearsed a change',
		'plan.start': 'Carried out a change',
		'plan.start-refused': 'A change was not started',
		'policy.pack': 'Turned a policy pack on or off',
		'policy.remove': 'Deleted a policy pack',
		'policy.rule': 'Changed a policy rule',
		'policy.save': 'Saved a policy pack',
		'schedule.fail': 'A schedule failed',
		'schedule.remove': 'Deleted a schedule',
		'schedule.report': 'Wrote a report',
		'schedule.save': 'Saved a schedule',
		'schedule.skip': 'A schedule was skipped',
		'session.remove': 'Deleted a recording',
		'settings.save': 'Changed the settings',
		'source.create': 'Added a source',
		'source.delete': 'Deleted a source',
		'source.sync': 'Synchronized a source',
		'source.update': 'Changed a source',
		'terminal.close': 'Closed a terminal',
		'terminal.open': 'Opened a terminal',
		'vault.lock': 'Locked PRISM',
		'vault.passphrase-removed': 'Removed the passphrase',
		'vault.passphrase-set': 'Set the passphrase',
		'vault.reset': 'Started over',
		'vault.unlock': 'Unlocked PRISM',
		'vault.unlock-failed': 'Entered a wrong passphrase'
	};
	const AREAS = [
		['', 'Everything'],
		['plan.', 'Changes'],
		['device.', 'Switches'],
		['policy.', 'Policy'],
		['exception.', 'Exceptions'],
		['terminal.', 'Terminals'],
		['credential.', 'Credentials'],
		['settings.', 'Settings'],
		['vault.', 'Lock']
	] as const;
	const empty = (e: Entry) =>
		e.detail === null || (typeof e.detail === 'object' && !Object.keys(e.detail).length);
	const day = (e: Entry) => f.date(e.at);
</script>

<div class="page">
	<Head
		title="Audit"
		note="Everything done with PRISM. Each entry is signed and tied to the one before it, so nothing can be changed or removed unnoticed."
	>
		<ExportMenu kind="audit" query={text} />
		<button
			class="btn"
			type="button"
			aria-busy={verify.busy}
			onclick={async () => (proof = await verify.run())}
		>
			<ShieldCheck size={15} />Check the log
		</button>
	</Head>
	<Problem error={error ?? verify.error} />
	{#if proof}
		<section class="panel pad proof">
			{#if proof.intact}
				<State tone="good" label="The log is intact" />
				<p class="muted">
					All {f.plural(proof.entries, 'entry', 'entries')} are in order{proof.unsigned
						? `. ${f.plural(proof.unsigned, 'entry', 'entries')} carry no signature, because PRISM was locked at the time`
						: ' and signed'}. Key <code>{proof.publicKey}</code>
				</p>
			{:else}
				<State tone="critical" label="The log was changed" />
				<p>
					{proof.reason}{proof.brokenAt
						? ` The first entry that does not fit is number ${proof.brokenAt}.`
						: ''}
				</p>
			{/if}
		</section>
	{/if}
	<div class="row wrap">
		<input
			class="input search"
			type="search"
			placeholder="Search names, actions and details"
			aria-label="Search the log"
			value={text}
			onchange={(e) => search(e.currentTarget.value.trim())}
		/>
		<select
			class="input area"
			aria-label="What it is about"
			value={AREAS.some(([v]) => v === text) ? text : ''}
			onchange={(e) => search(e.currentTarget.value)}
		>
			{#each AREAS as [value, label] (value)}<option {value}>{label}</option>{/each}
		</select>
	</div>

	{#if entries.length}
		<section class="panel">
			<table class="plain">
				<thead><tr><th class="time">When</th><th>Who</th><th>What</th><th>About</th></tr></thead>
				<tbody>
					{#each entries as e, i (e.seq)}
						{#if i === 0 || day(e) !== day(entries[i - 1]!)}
							<tr class="day"><td colspan="4">{day(e)}</td></tr>
						{/if}
						<tr class={{ on: opened === e.seq }}>
							<td class="nowrap num-left">{f.clock(e.at)}</td>
							<td class="nowrap">{e.actor}</td>
							<td>
								<button
									class="link"
									type="button"
									aria-expanded={opened === e.seq}
									onclick={() => (opened = opened === e.seq ? 0 : e.seq)}
								>
									{WORDS[e.action] ?? e.action}
								</button>
							</td>
							<td>{e.subject}</td>
						</tr>
						{#if opened === e.seq}
							<tr class="open">
								<td colspan="4">
									{#if !empty(e)}<pre {@attach scrolls}>{JSON.stringify(e.detail, null, 2)}</pre>{/if}
									<dl class="facts small">
										<dt>Entry</dt>
										<dd class="mono">{e.seq}, {e.action}</dd>
										<dt>Time</dt>
										<dd class="mono">{e.at}</dd>
										<dt>Digest</dt>
										<dd class="mono">{e.hash}</dd>
										<dt>Before it</dt>
										<dd class="mono">{e.prev}</dd>
										<dt>Signature</dt>
										<dd class="mono">{e.signature ?? 'none, PRISM was locked'}</dd>
									</dl>
								</td>
							</tr>
						{/if}
					{/each}
				</tbody>
			</table>
		</section>
		{#if more}
			<div>
				<button class="btn" type="button" aria-busy={older.busy} onclick={() => older.run()}>
					Show older entries
				</button>
			</div>
		{/if}
		<Problem error={older.error} compact />
	{:else if ready}
		<Empty title={text ? 'No entry matches' : 'The log is empty'}>
			{#if text}<button class="btn" type="button" onclick={() => search('')}>Clear the search</button>{/if}
		</Empty>
	{/if}
</div>

<style>
	.proof {
		display: grid;
		gap: 4px;
	}
	.proof code {
		overflow-wrap: anywhere;
	}
	.search {
		max-width: 420px;
	}
	.area {
		width: 160px;
	}
	.time {
		width: 100px;
	}
	.num-left {
		font-variant-numeric: tabular-nums;
	}
	.day td {
		padding-top: 14px;
		font-weight: 600;
		font-size: 12px;
	}
	.day:hover,
	.open:hover {
		background: none !important;
	}
	.on td {
		border-bottom-color: transparent;
	}
	.open pre {
		max-height: 260px;
		margin-bottom: 10px;
		padding: 8px 10px;
		border-radius: var(--r);
		background: var(--well);
		overflow: auto;
	}
</style>
