<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { call } from '#lib/api/client.ts';
	import type { Intent, PlanInput } from '#lib/api/types.ts';
	import { planner, type Draft, type Kind } from '#lib/change/draft.svelte.ts';
	import { KINDS } from '#lib/change/kinds.ts';
	import PortForm from '#lib/change/PortForm.svelte';
	import RestoreForm from '#lib/change/RestoreForm.svelte';
	import RuleForm from '#lib/change/RuleForm.svelte';
	import Where, { type Target } from '#lib/change/Where.svelte';
	import * as f from '#lib/format.ts';
	import { setParams } from '#lib/links.ts';
	import { selection } from '#lib/state/selection.svelte.ts';
	import { action, live } from '#lib/state/live.svelte.ts';
	import Check from '#lib/ui/Check.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Head from '#lib/ui/Head.svelte';
	import Problem from '#lib/ui/Problem.svelte';

	const START: Partial<Record<Kind, string>> = {
		park: 'reclaim:ready',
		enable: 'reclaim:parked',
		configure: 'role:access'
	};
	const known = (k: string | null): Kind => KINDS.find((x) => x.id === k)?.id ?? 'park';

	function begin(d: Draft, kind: Kind) {
		const target: Target = {
			unit: d.devices.length && !d.ports.length ? 'switches' : 'ports',
			by: d.ports.length || d.devices.length ? 'picked' : 'search',
			ports: d.ports,
			devices: d.devices,
			query: d.query || START[kind] || ''
		};
		return {
			kind,
			target,
			rules: d.rules,
			settings: d.settings,
			device: d.devices[0] ?? 0,
			version: d.version,
			sections: d.sections,
			commands: '',
			vlan: '',
			note: '',
			title: d.title,
			reason: '',
			ticket: '',
			includeReview: false,
			includeInfrastructure: false,
			timed: false,
			from: f.forInput(new Date(Date.now() + 3_600_000)),
			until: f.forInput(new Date(Date.now() + 3 * 3_600_000)),
			automatic: false
		};
	}
	let form = $state(begin(planner.draft, known(page.url.searchParams.get('kind'))));
	let seen = planner.draft;
	$effect.pre(() => {
		// Another change was started from somewhere while this page was open.
		if (planner.draft === seen) return;
		seen = planner.draft;
		form = begin(planner.draft, planner.draft.kind);
	});

	const devices = live(
		'devices.list',
		() => ({ query: '', sort: 'device', descending: false, offset: 0, limit: 5000 }),
		'estate'
	);
	const names = $derived(new Map((devices.data?.rows ?? []).map((d) => [d.id, d])));
	const settings = live('settings.get', () => null, 'settings');
	let count = $state(0);

	const units = $derived<Target['unit'][]>(
		form.kind === 'remediate' || form.kind === 'custom' ? ['ports', 'switches'] : ['ports']
	);
	const lines = $derived(
		form.commands
			.split('\n')
			.map((l) => l.trimEnd())
			.filter((l) => l.trim())
	);

	function pick(kind: Kind) {
		form.kind = kind;
		if (form.target.by === 'search') form.target.query = START[kind] ?? '';
		if (kind !== 'remediate' && kind !== 'custom') form.target.unit = 'ports';
		void setParams({ kind });
	}

	/** What to call it when nobody has said. */
	const title = $derived.by(() => {
		const what = form.target.unit === 'ports' ? f.ports(count) : f.switches(count);
		switch (form.kind) {
			case 'park':
				return `Take back ${what}`;
			case 'enable':
				return `Turn on ${what}`;
			case 'configure':
				return `Configure ${what}`;
			case 'remediate':
				return `Fix ${f.plural(form.rules.length, 'rule')}${count ? ` on ${what}` : ''}`;
			case 'custom':
				return `Run ${f.plural(lines.length, 'command')} on ${what}`;
			case 'restore':
				return `Restore ${names.get(form.device)?.hostname ?? 'a configuration'}`;
		}
	});

	const missing = $derived.by(() => {
		if (form.kind === 'restore') return form.device && form.version ? '' : 'Choose a switch and a version.';
		if (form.kind === 'remediate' && !form.rules.length) return 'Choose at least one rule.';
		if (form.kind === 'configure' && !Object.keys(form.settings).length) return 'Tick at least one setting.';
		if (form.kind === 'custom' && !lines.length) return 'Enter at least one command.';
		return count ? '' : 'Choose at least one port or switch.';
	});

	function intent(): Intent {
		switch (form.kind) {
			case 'park':
				return { kind: 'park', vlan: Number(form.vlan) || null, note: form.note };
			case 'enable':
				return { kind: 'enable' };
			case 'configure':
				return { kind: 'configure', settings: $state.snapshot(form.settings) };
			case 'remediate':
				return { kind: 'remediate', rules: [...form.rules] };
			case 'custom':
				return { kind: 'custom', commands: lines, perPort: form.target.unit === 'ports' };
			case 'restore':
				return { kind: 'restore', version: form.version, sections: [...form.sections] };
		}
	}

	const make = action(async () => {
		const { target } = form;
		const input: PlanInput = {
			title: form.title.trim() || title,
			reason: form.reason,
			ticket: form.ticket,
			intent: intent(),
			options: { includeReview: form.includeReview, includeInfrastructure: form.includeInfrastructure },
			ports: [],
			devices: [],
			query: null,
			window: form.timed
				? {
						from: new Date(form.from).toISOString(),
						until: new Date(form.until).toISOString(),
						automatic: form.automatic
					}
				: null
		};
		if (form.kind === 'restore') input.devices = [form.device];
		else if (target.unit === 'ports') {
			if (target.by === 'search') input.query = target.query;
			else input.ports = $state.snapshot(target.ports);
		} else if (target.by === 'search') {
			const page = await call('devices.list', {
				query: target.query,
				descending: false,
				offset: 0,
				limit: 5000
			});
			input.devices = page.rows.map((r) => r.id);
		} else input.devices = [...target.devices];
		const plan = await call('plans.create', input);
		selection.clear();
		planner.reset();
		await goto(`/changes/${plan.id}`, { replace: true });
	});
</script>

<div class="page">
	<Head
		title="Plan a change"
		note="Nothing is sent to any switch yet. You see every command, and the way back, before anybody approves."
	/>
	<form
		onsubmit={(e) => {
			e.preventDefault();
			void make.run();
		}}
	>
		<fieldset class="kinds">
			<legend class="sr">What to do</legend>
			{#each KINDS as k (k.id)}
				{const Icon = $derived(k.icon)}
				<label class={{ on: form.kind === k.id }}>
					<input
						class="sr"
						type="radio"
						name="kind"
						value={k.id}
						checked={form.kind === k.id}
						onchange={() => pick(k.id)}
					/>
					<Icon size={18} strokeWidth={1.75} aria-hidden="true" />
					<span><strong>{k.label}</strong><span class="muted small">{k.about}</span></span>
				</label>
			{/each}
		</fieldset>

		<section>
			{#if form.kind === 'restore'}
				<h2>Which configuration</h2>
				<RestoreForm
					bind:device={form.device}
					bind:version={form.version}
					bind:sections={form.sections}
					{names}
				/>
			{:else}
				{#if form.kind === 'remediate'}
					<h2>Which rules</h2>
					<RuleForm bind:rules={form.rules} />
				{/if}
				<h2>Where</h2>
				<Where bind:target={form.target} bind:count {names} {units} />
				{#if form.kind === 'park'}
					<Check
						bind:checked={form.includeReview}
						label="Include ports that need a look"
						hint="PRISM found something on them that a person should judge. You have."
					/>
				{:else if form.target.unit === 'ports'}
					<Check
						bind:checked={form.includeInfrastructure}
						label="Include uplinks, trunks and other infrastructure ports"
						hint="They are left alone unless you ask for them."
					/>
				{/if}
			{/if}
		</section>

		{#if form.kind === 'park'}
			<section>
				<h2>How</h2>
				<p class="muted">
					Each port is shut down, and its description says since when and what it was used for.
				</p>
				<div class="two">
					<Field label="Note in the description" optional>
						{#snippet children({ id })}<input
								{id}
								class="input"
								maxlength="80"
								placeholder="Such as a ticket number"
								bind:value={form.note}
							/>{/snippet}
					</Field>
					<Field label="Move to VLAN" optional hint="A VLAN that leads nowhere, such as 666.">
						{#snippet children({ id, described })}
							<input
								{id}
								class="input"
								type="number"
								min="1"
								max="4094"
								aria-describedby={described}
								bind:value={form.vlan}
							/>
						{/snippet}
					</Field>
				</div>
			</section>
		{:else if form.kind === 'configure'}
			<section>
				<h2>What should change</h2>
				<PortForm bind:settings={form.settings} />
			</section>
		{:else if form.kind === 'custom'}
			<section>
				<h2>What should change</h2>
				<Field
					label={form.target.unit === 'ports' ? 'Commands for each port' : 'Commands for each switch'}
					hint="One per line, as you would type them {form.target.unit === 'ports'
						? 'inside the port'
						: 'after “configure terminal”'}. Short forms are fine: the plan writes them out and shows what they change and how to take it back. Commands that cannot be undone are refused."
				>
					{#snippet children({ id, described })}
						<textarea
							{id}
							class="input mono"
							rows="8"
							spellcheck="false"
							aria-describedby={described}
							bind:value={form.commands}></textarea>
					{/snippet}
				</Field>
			</section>
		{/if}

		<section>
			<h2>Why, and when</h2>
			<Field label="Reason" hint="Whoever approves this reads it, and it stays in the audit log.">
				{#snippet children({ id, described })}
					<textarea
						{id}
						class="input"
						rows="2"
						required
						maxlength="2000"
						aria-describedby={described}
						bind:value={form.reason}></textarea>
				{/snippet}
			</Field>
			<div class="two">
				<Field label="Title" optional>
					{#snippet children({ id })}<input
							{id}
							class="input"
							maxlength="120"
							placeholder={title}
							bind:value={form.title}
						/>{/snippet}
				</Field>
				<Field label="Ticket" optional={!settings.data?.changes.requireTicket}>
					{#snippet children({ id })}
						<input
							{id}
							class="input"
							maxlength="80"
							required={settings.data?.changes.requireTicket}
							bind:value={form.ticket}
						/>
					{/snippet}
				</Field>
			</div>
			<Check bind:checked={form.timed} label="Only during a change window" />
			{#if form.timed}
				<div class="two">
					<Field label="From">
						{#snippet children({ id })}<input
								{id}
								class="input"
								type="datetime-local"
								required
								bind:value={form.from}
							/>{/snippet}
					</Field>
					<Field label="Until">
						{#snippet children({ id })}<input
								{id}
								class="input"
								type="datetime-local"
								required
								bind:value={form.until}
							/>{/snippet}
					</Field>
				</div>
				<Check
					bind:checked={form.automatic}
					label="Start by itself when the window opens"
					hint="Only if it is approved by then and PRISM is running."
				/>
			{/if}
		</section>

		<footer>
			<Problem error={make.error} />
			<div class="row">
				<button class="btn primary" type="submit" aria-busy={make.busy} disabled={!!missing}>
					{make.busy ? 'Working it out' : 'Work out the change'}
				</button>
				{#if missing}<span class="muted small">{missing}</span>{/if}
			</div>
		</footer>
	</form>
</div>

<style>
	form {
		display: grid;
		gap: 26px;
		max-width: 860px;
	}
	section,
	footer {
		display: grid;
		gap: 12px;
	}
	.kinds {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(250px, 1fr));
		gap: 8px;
		padding: 0;
		border: 0;
	}
	.kinds label {
		display: flex;
		align-items: center;
		gap: 13px;
		padding: 10px 14px;
		border: 1px solid var(--line-strong);
		border-radius: var(--r-lg);
		cursor: pointer;
	}
	.kinds label:hover {
		background: var(--wash);
	}
	.kinds .on {
		border-color: var(--ink);
		background: var(--press);
	}
	.kinds label:focus-within {
		outline: 2px solid var(--focus);
		outline-offset: 2px;
	}
	.kinds span {
		display: grid;
	}
	strong {
		font-weight: 600;
	}
	.two {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 12px;
	}
</style>
