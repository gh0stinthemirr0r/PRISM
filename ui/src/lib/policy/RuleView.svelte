<script lang="ts">
	import Ellipsis from '@lucide/svelte/icons/ellipsis';
	import { goto } from '$app/navigation';
	import { call } from '#lib/api/client.ts';
	import type { RuleDevice, Severity } from '#lib/api/types.ts';
	import { planner } from '#lib/change/draft.svelte.ts';
	import * as f from '#lib/format.ts';
	import { openPort, portsWith } from '#lib/links.ts';
	import Evidence from '#lib/port/Evidence.svelte';
	import Protect from '#lib/port/Protect.svelte';
	import { app } from '#lib/state/app.svelte.ts';
	import { live } from '#lib/state/live.svelte.ts';
	import Code from '#lib/ui/Code.svelte';
	import Menu from '#lib/ui/Menu.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import State from '#lib/ui/State.svelte';
	import { describe } from './check.ts';
	import CheckView from './CheckView.svelte';

	/** One rule: why it exists, what it looks for, where it fails and how to fix it. */
	let { id }: { id: string } = $props();
	const detail = live('policy.rule', () => ({ id }), 'estate', 'policy', 'settings');
	const d = $derived(detail.data);
	const rule = $derived(d?.rule);
	const failing = $derived(d?.devices.filter((x) => x.fail > 0) ?? []);
	const waived = $derived(d?.devices.reduce((n, x) => n + x.waived, 0) ?? 0);
	const passing = $derived(d?.devices.filter((x) => x.fail === 0 && x.pass > 0) ?? []);
	const unknown = $derived(d?.devices.filter((x) => x.fail === 0 && x.pass === 0 && x.unknown > 0) ?? []);

	const PORTS = 14;
	let asked = $state<{ deviceId: number; port?: string }>();
	const why = live('policy.explain', () => (asked ? { ...asked, rule: id } : undefined), 'estate', 'policy');
	let accepting = $state<RuleDevice>();
	let acceptOpen = $state(false);

	async function change(what: { enabled?: boolean; severity?: Severity }) {
		try {
			await call('policy.changeRule', { rule: id, ...what });
		} catch (e) {
			app.fail(e);
		}
	}
	function accept(on?: RuleDevice) {
		accepting = on;
		acceptOpen = true;
	}
	const fix = (devices?: number[]) =>
		planner.start('remediate', {
			rules: [id],
			devices: devices ?? failing.map((x) => x.deviceId),
			title: rule ? `Fix: ${rule.title}` : ''
		});
</script>

<Problem error={detail.error} />
{#if d && rule}
	<article class="stack wide">
		<header class="stack">
			<div class="row top">
				<h2 class="grow">{rule.title}</h2>
				{#if rule.fix.length && failing.length}
					<button class="btn primary" type="button" disabled={d.missing.length > 0} onclick={() => fix()}>
						Fix on {f.switches(failing.length)}
					</button>
				{/if}
				<Menu label="More" class="btn icon">
					{#snippet button()}<Ellipsis size={16} />{/snippet}
					<p class="muted small label">Severity</p>
					{#each f.SEVERITIES as s (s)}
						<button type="button" disabled={s === rule.severity} onclick={() => change({ severity: s })}>
							<State tone={f.TONE.severity[s]} label={f.SEVERITY[s]} />
						</button>
					{/each}
					<hr />
					<button type="button" onclick={() => accept()}>Accept everywhere for now</button>
					<button type="button" onclick={() => goto(`/compliance/packs/new?from=${encodeURIComponent(id)}`)}>
						Copy into a pack of your own
					</button>
					<button type="button" onclick={() => change({ enabled: !rule.enabled })}>
						{rule.enabled ? 'Turn this rule off' : 'Turn this rule on'}
					</button>
				</Menu>
			</div>
			<div class="row wrap facts-line muted small">
				<State tone={f.TONE.severity[rule.severity]} label={f.SEVERITY[rule.severity]} />
				<span>{d.packName}</span>
				<span>
					Checked on {rule.scope === 'device'
						? 'every switch'
						: rule.roles.length
							? 'ports'
							: 'every edge port'}
				</span>
				{#if rule.os.length}<span>{f.and(rule.os.map((o) => f.OS[o]))} only</span>{/if}
				{#if !rule.enabled}<span class="tag">Off</span>{/if}
			</div>
			<p>{rule.rationale}</p>
		</header>

		<div class="how">
			<section>
				<h3>What it looks for</h3>
				<CheckView statement={describe(rule.check)} />
				{#if rule.when}
					<p class="muted small">Only where this holds:</p>
					<CheckView statement={describe(rule.when)} />
				{/if}
				{#if rule.roles.length}
					<p class="muted small">
						Only on ports of this kind: {rule.roles.map((r) => f.ROLE[r]).join(', ')}.
					</p>
				{/if}
			</section>
			<section>
				<h3>How PRISM fixes it</h3>
				{#if rule.fix.length}
					<Code text={rule.fix.join('\n')} height="180px" />
					{#if d.missing.length}
						<p class="small warn">
							Needs a value for {f.and(d.missing)}. <a href="/settings#values">Enter it</a>
						</p>
					{/if}
				{:else}
					<p class="muted">There is no fix that is right everywhere, so a person has to decide.</p>
				{/if}
			</section>
		</div>

		<section class="panel">
			<header>
				<h3 class="grow">
					{failing.length
						? `Fails on ${f.switches(failing.length)}`
						: rule.enabled
							? 'Fails nowhere'
							: 'Not checked while it is off'}
				</h3>
				{#if waived}<span class="muted small">{f.plural(waived, 'accepted deviation')}</span>{/if}
			</header>
			{#if failing.length}
				<table class="plain">
					<thead>
						<tr>
							<th>Switch</th>{#if rule.scope === 'port'}<th class="where">Ports</th>{/if}<th>Since</th><th
							></th>
						</tr>
					</thead>
					<tbody>
						{#each failing as x (x.deviceId)}
							<tr>
								<td class="nowrap">
									<a class="mono" href="/devices/{x.deviceId}?tab=policy"><strong>{x.hostname}</strong></a>
									<span class="muted small line">{x.site}</span>
								</td>
								{#if rule.scope === 'port'}
									<td>
										<span class="ports">
											{#each x.ports.slice(0, PORTS) as p (p)}
												<button class="mono small" type="button" onclick={() => openPort(x.deviceId, p)}>
													{p}
												</button>
											{/each}
											{#if x.fail > PORTS}
												<a class="small muted" href={portsWith(`device:"${x.hostname}" rule:${id}`)}>
													and {f.n(x.fail - PORTS)} more
												</a>
											{/if}
										</span>
									</td>
								{/if}
								<td class="muted nowrap">{x.since ? f.ago(x.since) : ''}</td>
								<td class="actions">
									{#if rule.scope === 'device'}
										<button
											class="btn quiet small"
											type="button"
											aria-expanded={asked?.deviceId === x.deviceId}
											onclick={() =>
												(asked = asked?.deviceId === x.deviceId ? undefined : { deviceId: x.deviceId })}
										>
											Why
										</button>
									{/if}
									<button class="btn quiet small" type="button" onclick={() => accept(x)}>Accept</button>
									{#if rule.fix.length}
										<button
											class="btn small"
											type="button"
											disabled={d.missing.length > 0}
											onclick={() => fix([x.deviceId])}
										>
											Fix
										</button>
									{/if}
								</td>
							</tr>
							{#if asked?.deviceId === x.deviceId}
								<tr class="why">
									<td colspan="4">
										<Problem error={why.error} compact />
										{#if why.data}<Evidence explanation={why.data} />{/if}
									</td>
								</tr>
							{/if}
						{/each}
					</tbody>
				</table>
			{/if}
		</section>
		<p class="muted small">
			{#if passing.length}Passes on {f.switches(passing.length)}{passing.length <= 12
					? `: ${passing.map((x) => x.hostname).join(', ')}`
					: ''}.{/if}
			{#if unknown.length}Unknown on {f.and(unknown.slice(0, 12).map((x) => x.hostname))}{unknown.length > 12
					? ` and ${unknown.length - 12} more`
					: ''}: the configuration was not read.{/if}
		</p>
		{#if rule.references.length}
			<p class="row wrap">
				{#each rule.references as r (r)}<span class="tag">{r}</span>{/each}
			</p>
		{/if}
	</article>
	<Protect
		bind:open={acceptOpen}
		rule={id}
		title={accepting ? `Accept on ${accepting.hostname}: ${rule.title}` : `Accept everywhere: ${rule.title}`}
		deviceId={accepting?.deviceId ?? null}
	/>
{/if}

<style>
	h2 {
		font-size: 18px;
	}
	.facts-line {
		gap: 4px 16px;
	}
	header p {
		max-width: 80ch;
	}
	.label {
		padding: 4px 10px 2px;
	}
	.how {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(300px, 1fr));
		gap: 20px;
	}
	.how section {
		display: grid;
		align-content: start;
		gap: 8px;
		min-width: 0;
	}
	.where {
		width: 50%;
	}
	.line {
		display: block;
	}
	strong {
		font-weight: 600;
	}
	.ports {
		display: flex;
		flex-wrap: wrap;
		gap: 3px 9px;
	}
	.ports button:hover {
		text-decoration: underline;
	}
	.actions {
		text-align: right;
		white-space: nowrap;
	}
	.panel td {
		vertical-align: top;
	}
	.why:hover {
		background: none !important;
	}
</style>
