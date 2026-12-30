<script lang="ts">
	import { tick, untrack } from 'svelte';
	import { on } from 'svelte/events';
	import { page } from '$app/state';
	import { call } from '#lib/api/client.ts';
	import type { Settings } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import Amount from '#lib/settings/Amount.svelte';
	import Approvers from '#lib/settings/Approvers.svelte';
	import LabControl from '#lib/settings/LabControl.svelte';
	import { readVlans, readWords, sayVlans, siteOf } from '#lib/settings/lists.ts';
	import LiveAccess from '#lib/settings/LiveAccess.svelte';
	import Row from '#lib/settings/Row.svelte';
	import ThisComputer from '#lib/settings/ThisComputer.svelte';
	import { app } from '#lib/state/app.svelte.ts';
	import { action, live } from '#lib/state/live.svelte.ts';
	import Head from '#lib/ui/Head.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import Unsaved from '#lib/ui/Unsaved.svelte';

	const SECTIONS = [
		['guard', 'Protected ports'],
		['values', 'Values for fixes'],
		['reading', 'Reading switches'],
		['changes', 'Changes'],
		['terminal', 'Terminal'],
		['approvers', 'Approvers'],
		['live', 'Real switches'],
		['lab', 'Simulated network'],
		['computer', 'This computer']
	] as const;

	const settings = live('settings.get', () => null, 'settings');
	const parameters = live('policy.parameters', () => null, 'policy', 'settings');
	const names = live(
		'devices.list',
		() => ({ query: '', sort: 'device', descending: false, offset: 0, limit: 200 }),
		'estate'
	);

	/** The settings as they stand in the form: lists are text there. */
	const toForm = (s: Settings) => ({
		...structuredClone(s),
		vlans: sayVlans(s.guard.protectedVlans),
		words: s.guard.protectedKeywords.join(', ')
	});
	type Form = ReturnType<typeof toForm>;
	function toSettings({ vlans, words, ...s }: Form): Settings {
		const filled = Object.entries(s.parameters).filter(([, v]) => v?.trim());
		return {
			...s,
			guard: {
				...s.guard,
				protectedVlans: readVlans(vlans) ?? s.guard.protectedVlans,
				protectedKeywords: readWords(words)
			},
			parameters: Object.fromEntries(
				filled.map(([k, v]): [string, string] => [k, v!.trim()]).sort(([a], [b]) => a.localeCompare(b))
			)
		};
	}
	/** What the form is about. Theme and lock act at once further down, so they never count as unsaved. */
	const text = (form: Form) =>
		JSON.stringify([{ ...toSettings(form), theme: null, lockAfterMinutes: null }, form.vlans]);

	let form = $state<Form>();
	const dirty = $derived(!!form && !!settings.data && text(form) !== text(toForm(settings.data)));

	$effect(() => {
		const s = settings.data;
		if (!s) return;
		untrack(() => {
			const first = !form;
			// Somebody is in the middle of something, so what is on screen stays.
			if (!dirty || first) form = toForm(s);
			if (first && page.url.hash)
				void tick().then(() => document.getElementById(page.url.hash.slice(1))?.scrollIntoView());
		});
	});

	const save = action(async () => {
		if (!form) return;
		const now = await call('settings.get');
		const next = { ...toSettings(form), theme: now.theme, lockAfterMinutes: now.lockAfterMinutes };
		await call('settings.save', next);
		form = toForm(next);
		settings.reload();
	});
	const badVlans = $derived(form && !readVlans(form.vlans));

	const EXAMPLES: Record<string, string> = {
		banner_text: 'Authorized access only',
		clock_timezone: 'CET 1 0',
		identity_policy: 'PMAP_DefaultWiredDot1xClosedAuth_1X_MAB',
		ntp_server: '10.0.0.50',
		snmp_contact: 'Network operations',
		syslog_host: '10.0.0.60'
	};

	/** What the pattern makes of real names, one example per site. */
	const examples = $derived.by(() => {
		const pattern = form?.sitePattern ?? '';
		const found = new Map<string, string>();
		let without = 0;
		for (const d of names.data?.rows ?? []) {
			const site = siteOf(pattern, d.hostname);
			if (!site) without++;
			else if (!found.has(site)) found.set(site, d.hostname);
		}
		const some = [...found].slice(0, 3).map(([site, host]) => `${host} is in ${site}`);
		if (without) some.push(`${f.switches(without)} without a site`);
		return some.join(', ');
	});

	let current = $state<string>(SECTIONS[0][0]);
	/** Marks the section that is being read. The last ones never reach the top, so there the address decides. */
	function follow(node: HTMLElement) {
		const scroller = node.closest('main')!;
		const sections = [...node.querySelectorAll<HTMLElement>('section[id]')];
		function mark() {
			const { top, height } = scroller.getBoundingClientRect();
			const at = sections.findLastIndex((s) => s.getBoundingClientRect().top <= top + height * 0.15);
			const named = sections.findIndex((s) => `#${s.id}` === page.url.hash);
			const end = scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 48;
			current = sections[end && named > at ? named : Math.max(at, 0)]!.id;
		}
		// Also called once at the start, and when something in the page grows after that.
		const size = new ResizeObserver(mark);
		size.observe(node);
		const off = on(scroller, 'scroll', mark, { passive: true });
		return () => {
			size.disconnect();
			off();
		};
	}
</script>

<div class="page">
	<Head title="Settings" />
	<Problem error={settings.error} />
	{#if form}
		<div class="columns">
			<nav aria-label="Settings">
				<ul>
					{#each SECTIONS as [id, label] (id)}
						<li>
							<a
								href="#{id}"
								class={{ on: current === id }}
								aria-current={current === id ? 'true' : undefined}
								onclick={() => (current = id)}
							>
								{label}
							</a>
						</li>
					{/each}
				</ul>
			</nav>
			<div class="stack sections" {@attach follow}>
				<form
					id="settings"
					class="stack sections"
					onsubmit={(e) => {
						e.preventDefault();
						if (!badVlans) void save.run();
					}}
				>
					<section class="panel" id="guard">
						<header>
							<h2>Protected ports</h2>
							<p class="muted small">What keeps PRISM from offering a port, or from changing it</p>
						</header>
						<Amount
							label="A port counts as unused after"
							unit="days without use"
							min={1}
							max={3650}
							bind:value={form.guard.minIdleDays}
						/>
						<Amount
							label="A device on the port counts as use for"
							hint="Even if the port is down now, somebody may only be on holiday."
							unit="days"
							min={1}
							max={365}
							bind:value={form.guard.macRecencyDays}
						/>
						<Amount
							label="What PRISM knows is good for"
							hint="Older facts cannot justify a change. The switch has to be read again first."
							unit="hours"
							min={1}
							max={168}
							bind:value={form.guard.staleAfterHours}
						/>
						<Row
							label="Protected VLANs"
							hint="Ports in them need a person to look at them."
							error={badVlans ? 'Enter VLAN numbers and ranges, such as 10, 20-29.' : undefined}
						>
							{#snippet children({ id, described })}
								<input
									{id}
									class="input"
									spellcheck="false"
									aria-describedby={described}
									aria-invalid={badVlans ? 'true' : undefined}
									bind:value={form!.vlans}
								/>
							{/snippet}
						</Row>
						<Row
							tall
							label="Protected words"
							hint="Ports with one of these words in their description need a person to look at them. Only whole words count: AP finds AP07, but not LAPTOP."
						>
							{#snippet children({ id, described })}
								<textarea
									{id}
									class="input"
									rows="4"
									spellcheck="false"
									aria-describedby={described}
									bind:value={form!.words}></textarea>
							{/snippet}
						</Row>
					</section>

					<section class="panel" id="values">
						<header>
							<h2>Values for fixes</h2>
							<p class="muted small">
								What is particular to your network. A rule without its value is checked, but not fixed
							</p>
						</header>
						<Problem error={parameters.error} compact />
						{#each parameters.data ?? [] as p (p.name)}
							<Row label={f.value(p.name)} hint="For: {p.usedBy.join(', ')}">
								{#snippet children({ id, described })}
									<input
										{id}
										class="input"
										maxlength="200"
										spellcheck="false"
										aria-describedby={described}
										placeholder={EXAMPLES[p.name]}
										bind:value={() => form!.parameters[p.name] ?? '', (v) => (form!.parameters[p.name] = v)}
									/>
								{/snippet}
							</Row>
						{/each}
					</section>

					<section class="panel" id="reading">
						<header><h2>Reading switches</h2></header>
						<Amount
							label="Switches at the same time"
							min={1}
							max={128}
							bind:value={form.collection.concurrency}
						/>
						<Amount
							label="Wait for a connection"
							unit="seconds"
							min={2}
							max={120}
							bind:value={form.collection.connectTimeoutSecs}
						/>
						<Amount
							label="Wait for an answer"
							hint="Large switches can take a while to show their configuration."
							unit="seconds"
							min={5}
							max={600}
							bind:value={form.collection.commandTimeoutSecs}
						/>
						<Row
							label="SSH algorithms"
							hint="PRISM prefers post-quantum key exchange where a switch offers it. A single old switch is better allowed on its own page."
						>
							{#snippet children({ id, described })}
								<select {id} class="input" aria-describedby={described} bind:value={form!.algorithms}>
									<option value="modern">Modern only</option>
									<option value="compatible">Modern, then older ones</option>
									<option value="legacy">Allow outdated ones</option>
								</select>
							{/snippet}
						</Row>
						<Row
							label="Site in a hostname"
							hint={examples ||
								'A regular expression whose first group is the site. It is used when nothing else says where a switch is.'}
						>
							{#snippet children({ id, described })}
								<input
									{id}
									class="input mono"
									required
									spellcheck="false"
									aria-describedby={described}
									bind:value={form!.sitePattern}
								/>
							{/snippet}
						</Row>
						<Amount
							label="Versions of each configuration to keep"
							min={2}
							max={10000}
							bind:value={form.collection.keepVersions}
						/>
						<Amount
							label="History and trends to keep"
							unit="days"
							min={30}
							max={3650}
							bind:value={form.collection.keepDays}
						/>
					</section>

					<section class="panel" id="changes">
						<header><h2>Changes</h2></header>
						<Row label="Ask for a ticket number">
							{#snippet children({ id })}<input
									{id}
									type="checkbox"
									bind:checked={form!.changes.requireTicket}
								/>{/snippet}
						</Row>
						<Row
							label="Save the configuration on the switch"
							hint="After the change has been verified, so it survives a restart."
						>
							{#snippet children({ id, described })}<input
									{id}
									type="checkbox"
									aria-describedby={described}
									bind:checked={form!.changes.saveAfterVerify}
								/>{/snippet}
						</Row>
						<Amount
							label="An approval is good for"
							unit="hours"
							min={1}
							max={168}
							bind:value={form.changes.approvalHours}
						/>
						<Amount
							label="Switches in one change"
							hint="At most"
							min={1}
							max={5000}
							bind:value={form.changes.maxDevices}
						/>
						<Amount
							label="Switches at the same time"
							min={1}
							max={50}
							bind:value={form.changes.concurrency}
						/>
						<Amount
							label="Pause between waves"
							hint="Time to notice trouble and stop before the next switches start. The simulated network skips it."
							unit="seconds"
							min={0}
							max={3600}
							bind:value={form.changes.pauseBetweenWavesSecs}
						/>
					</section>

					<section class="panel" id="terminal">
						<header><h2>Terminal</h2></header>
						<Amount label="Text size" unit="pixels" min={8} max={32} bind:value={form.terminal.fontSize} />
						<Amount
							label="Lines to scroll back"
							min={100}
							max={200000}
							bind:value={form.terminal.scrollback}
						/>
						<Row label="Copy what is selected">
							{#snippet children({ id })}<input
									{id}
									type="checkbox"
									bind:checked={form!.terminal.copyOnSelect}
								/>{/snippet}
						</Row>
						<Row
							label="Paste with the right mouse button"
							hint="Several lines, or a dangerous one, are shown before they are sent."
						>
							{#snippet children({ id, described })}<input
									{id}
									type="checkbox"
									aria-describedby={described}
									bind:checked={form!.terminal.rightClickPaste}
								/>{/snippet}
						</Row>
						<Row
							label="Record sessions"
							hint="Everything that appears is kept encrypted. Passwords that you type are not shown by switches and so not recorded."
						>
							{#snippet children({ id, described })}<input
									{id}
									type="checkbox"
									aria-describedby={described}
									bind:checked={form!.terminal.record}
								/>{/snippet}
						</Row>
					</section>
				</form>

				<section class="panel" id="approvers">
					<header>
						<h2>Approvers</h2>
						<p class="muted small">A change to real switches needs the signature of one of them</p>
					</header>
					<Approvers />
				</section>
				<section class="panel" id="live">
					<header><h2>Changes to real switches</h2></header>
					<LiveAccess />
				</section>

				<section class="panel" id="lab">
					<header><h2>Simulated network</h2></header>
					<LabControl />
				</section>
				<section class="panel" id="computer">
					<header><h2>This computer</h2></header>
					<ThisComputer />
				</section>
				<p class="faint small">PRISM {app.status?.version}</p>
			</div>
		</div>
		{#if dirty}
			<div class="bar" role="region" aria-label="Unsaved changes" data-bottom-bar>
				<div class="grow">
					{#if save.error}<Problem error={save.error} compact />{:else}These changes are not saved yet.{/if}
				</div>
				<button
					class="btn quiet"
					type="button"
					onclick={() => {
						save.clear();
						if (settings.data) form = toForm(settings.data);
					}}
				>
					Discard
				</button>
				<button class="btn primary" type="submit" form="settings" aria-busy={save.busy}>Save</button>
			</div>
		{/if}
	{/if}
</div>
<Unsaved {dirty} discard={() => settings.data && (form = toForm(settings.data))}>
	<p>Your changes to the settings will be lost.</p>
</Unsaved>

<style>
	.columns {
		display: grid;
		grid-template-columns: 170px minmax(0, 780px);
		align-items: start;
		gap: 24px;
	}
	.sections {
		gap: 16px;
	}
	nav {
		position: sticky;
		top: 16px;
	}
	nav a {
		display: block;
		padding: 5px 10px;
		border-radius: var(--r);
		color: var(--muted);
		text-decoration: none;
	}
	nav a:hover {
		color: var(--ink);
		background: var(--wash);
	}
	nav .on {
		color: var(--ink);
		background: var(--press);
		font-weight: 500;
	}
	section {
		scroll-margin-top: 16px;
	}
	header p {
		width: 100%;
	}
	.bar {
		position: sticky;
		bottom: 16px;
		z-index: 5;
		display: flex;
		align-items: center;
		gap: 10px;
		width: min(974px, 100%);
		padding: 10px 14px;
		border-radius: var(--r-lg);
		background: var(--raised);
		box-shadow: var(--shadow);
	}
	@media (max-width: 900px) {
		.columns {
			grid-template-columns: minmax(0, 1fr);
		}
		nav {
			display: none;
		}
	}
</style>
