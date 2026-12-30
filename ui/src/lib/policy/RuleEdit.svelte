<script lang="ts">
	import type { OsFamily, PortRole, Rule } from '#lib/api/types.ts';
	import { call } from '#lib/api/client.ts';
	import * as f from '#lib/format.ts';
	import Evidence from '#lib/port/Evidence.svelte';
	import { action } from '#lib/state/live.svelte.ts';
	import Check from '#lib/ui/Check.svelte';
	import Choice from '#lib/ui/Choice.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import State from '#lib/ui/State.svelte';
	import { become } from './check.ts';
	import CheckEdit from './CheckEdit.svelte';

	/** One rule of a custom pack, and a trial run of it against everything that was read. */
	let { rule, onchange }: { rule: Rule; onchange: (r: Rule) => void } = $props();
	const set = (part: Partial<Rule>) => onchange({ ...rule, ...part });
	const toggle = <T,>(list: T[], v: T) => (list.includes(v) ? list.filter((x) => x !== v) : [...list, v]);
	const lines = (text: string) => text.split('\n').map((l) => l.trimEnd());

	const SYSTEMS: OsFamily[] = ['ios', 'ios-xe', 'nx-os'];
	const ROLES: PortRole[] = [
		'access',
		'access-voice',
		'access-point',
		'uplink',
		'trunk',
		'port-channel',
		'routed',
		'svi',
		'unconfigured'
	];

	const trial = action((r: Rule) =>
		call('policy.try', { ...r, id: r.id || 'trial', title: r.title || 'Trial' })
	);
	let result = $state.raw<Awaited<ReturnType<typeof trial.run>>>();
	/** The rule the result belongs to. */
	let tried = $state('');
	const signature = $derived(JSON.stringify([rule.check, rule.when, rule.scope, rule.os, rule.roles]));
	async function run() {
		const now = signature;
		result = await trial.run($state.snapshot(rule) as Rule);
		tried = now;
	}
</script>

<div class="stack wide">
	<div class="two">
		<Field label="Title">
			{#snippet children({ id })}
				<input
					{id}
					class="input"
					maxlength="120"
					placeholder="SSH version 2 only"
					value={rule.title}
					oninput={(e) => set({ title: e.currentTarget.value })}
				/>
			{/snippet}
		</Field>
		<Field label="Severity">
			{#snippet children({ id })}
				<select
					{id}
					class="input"
					value={rule.severity}
					onchange={(e) => set({ severity: e.currentTarget.value as Rule['severity'] })}
				>
					{#each f.SEVERITIES as s (s)}<option value={s}>{f.SEVERITY[s]}</option>{/each}
				</select>
			{/snippet}
		</Field>
	</div>
	<Field label="Why it matters" hint="Shown to whoever has to decide about a finding.">
		{#snippet children({ id, described })}
			<textarea
				{id}
				class="input"
				rows="2"
				aria-describedby={described}
				value={rule.rationale}
				oninput={(e) => set({ rationale: e.currentTarget.value })}></textarea>
		{/snippet}
	</Field>

	<section class="stack">
		<h3>Where to look</h3>
		<Choice
			value={rule.scope}
			label="Where to look"
			onchange={(scope) => set({ scope, roles: scope === 'port' ? rule.roles : [] })}
			options={[
				{ value: 'device', label: 'Global configuration', title: 'Once for every switch' },
				{
					value: 'port',
					label: 'Ports',
					title: 'In the configuration of each interface that is not shut down'
				}
			]}
		/>
		<div class="row wrap picks" role="group" aria-label="Operating systems">
			<span class="muted small">Only on</span>
			{#each SYSTEMS as s (s)}<Check
					checked={rule.os.includes(s)}
					label={f.OS[s]}
					onchange={() => set({ os: toggle(rule.os, s) })}
				/>{/each}
			{#if !rule.os.length}<span class="faint small">none chosen: all of them</span>{/if}
		</div>
		{#if rule.scope === 'port'}
			<div class="row wrap picks" role="group" aria-label="Port roles">
				<span class="muted small">Only ports used as</span>
				{#each ROLES as r (r)}<Check
						checked={rule.roles.includes(r)}
						label={f.ROLE[r]}
						onchange={() => set({ roles: toggle(rule.roles, r) })}
					/>{/each}
				{#if !rule.roles.length}<span class="faint small">none chosen: every edge port</span>{/if}
			</div>
		{/if}
	</section>

	<section class="stack">
		<h3>What must be true</h3>
		<CheckEdit check={rule.check} onchange={(check) => set({ check })} />
	</section>
	<section class="stack">
		<Check
			checked={rule.when !== null}
			label="Only where something else is true"
			hint="For example only on ports that have a voice VLAN."
			onchange={(on) => set({ when: on ? become('matches') : null })}
		/>
		{#if rule.when}<CheckEdit check={rule.when} onchange={(when) => set({ when })} />{/if}
	</section>

	<Field
		label="Commands that fix it"
		optional
		hint="One per line. {'{{name}}'} stands for a site value from the settings. Without commands PRISM reports the finding and leaves it to a person."
	>
		{#snippet children({ id, described })}
			<textarea
				{id}
				class="input mono"
				rows="3"
				spellcheck="false"
				aria-describedby={described}
				value={rule.fix.join('\n')}
				oninput={(e) => set({ fix: lines(e.currentTarget.value) })}></textarea>
		{/snippet}
	</Field>
	<Field label="References" optional hint="One per line, such as a control or an advisory.">
		{#snippet children({ id, described })}
			<textarea
				{id}
				class="input"
				rows="2"
				aria-describedby={described}
				value={rule.references.join('\n')}
				oninput={(e) => set({ references: lines(e.currentTarget.value) })}></textarea>
		{/snippet}
	</Field>

	<section class="trial stack">
		<div class="row">
			<button class="btn" type="button" aria-busy={trial.busy} onclick={run}>Try it</button>
			{#if result}
				<p class={{ faint: tried !== signature }}>
					Passes on {f.n(result.pass)}, fails on {f.n(result.fail)}{result.unknown
						? `, unknown on ${f.n(result.unknown)}`
						: ''}{result.notApplicable ? `, does not apply to ${f.n(result.notApplicable)}` : ''}
					{rule.scope === 'port' ? 'ports' : 'switches'}.{tried !== signature
						? ' The rule has changed since.'
						: ''}
				</p>
			{:else}
				<p class="muted small">
					Runs against the configurations PRISM has. Nothing is saved, and no switch is contacted.
				</p>
			{/if}
		</div>
		<Problem error={trial.error} compact />
		{#if result && tried === signature}
			{#each result.examples as e, i (i)}
				<details open={i === 0}>
					<summary>
						<State
							tone={e.explanation.outcome === 'pass'
								? 'good'
								: e.explanation.outcome === 'fail'
									? 'critical'
									: 'quiet'}
							label="{e.hostname}{e.port ? ` ${e.port}` : ''}"
						/>
					</summary>
					<Evidence explanation={e.explanation} />
				</details>
			{/each}
		{/if}
	</section>
</div>

<style>
	.two {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 160px;
		gap: 16px;
	}
	.picks {
		gap: 6px 16px;
	}
	.trial {
		padding-top: 14px;
		border-top: 1px solid var(--line);
	}
	summary {
		padding: 3px 0;
		cursor: pointer;
	}
	summary :global(.state) {
		font-family: var(--mono);
	}
	@media (max-width: 700px) {
		.two {
			grid-template-columns: minmax(0, 1fr);
		}
	}
</style>
