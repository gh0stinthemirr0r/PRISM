<script lang="ts">
	import Ellipsis from '@lucide/svelte/icons/ellipsis';
	import SquareTerminal from '@lucide/svelte/icons/square-terminal';
	import X from '@lucide/svelte/icons/x';
	import type { Age, Guard } from '#lib/api/types.ts';
	import { call, writeClipboard } from '#lib/api/client.ts';
	import { planner, type Kind } from '#lib/change/draft.svelte.ts';
	import * as f from '#lib/format.ts';
	import { closePort } from '#lib/links.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { live } from '#lib/state/live.svelte.ts';
	import { selection } from '#lib/state/selection.svelte.ts';
	import { terminals } from '#lib/terminal/terminals.svelte.ts';
	import Menu from '#lib/ui/Menu.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import State from '#lib/ui/State.svelte';
	import Evidence from './Evidence.svelte';
	import Protect from './Protect.svelte';

	/** Everything known about one port, with the reasons for every verdict. */
	let { at }: { at: string } = $props();

	const key = $derived.by(() => {
		const split = at.indexOf(':');
		return { deviceId: Number(at.slice(0, split)), port: at.slice(split + 1) };
	});
	const detail = live('ports.get', () => key, 'estate', 'policy', 'settings');
	const d = $derived(detail.data);
	const p = $derived(d?.facts);

	let protecting = $state(false);
	let accepting = $state<{ rule: string; title: string }>();
	let acceptOpen = $state(false);

	const failing = $derived(d?.rules.filter((r) => r.explanation.outcome === 'fail') ?? []);
	const others = $derived(d?.rules.filter((r) => r.explanation.outcome !== 'fail') ?? []);
	const fixes = $derived(failing.filter((r) => r.fixable && !r.waived).map((r) => r.explanation.rule));
	const kept = $derived(d?.exceptions.find((e) => e.rule === 'keep-port' && e.port));
	const chosen = $derived(d ? selection.has(d.deviceId, d.port) : false);
	const lines = $derived(p?.config ?? []);

	const age = (a: Age | null) => (!a ? 'Unknown' : a.kind === 'never' ? 'Never' : `${f.span(a.secs)} ago`);
	const start = (kind: Kind, rules: string[] = []) => planner.start(kind, { ports: [key], rules });
	const GUARD: Record<Guard['level'], f.Tone> = { note: 'quiet', review: 'warn', block: 'serious' };
	const OUTCOME = {
		pass: ['good', 'Passes'],
		fail: ['critical', 'Fails'],
		'not-applicable': ['quiet', 'Does not apply'],
		unknown: ['quiet', 'Unknown']
	} as const;
	const RECLAIM_TONE: Record<string, f.Tone> = {
		ready: 'live',
		review: 'warn',
		waiting: 'quiet',
		blocked: 'quiet',
		parked: 'quiet'
	};
</script>

<aside aria-label="Port {key.port}">
	<header>
		<div class="grow">
			<h2>{key.port}</h2>
			{#if d}<a class="mono small" href="/devices/{d.deviceId}">{d.hostname}</a>{/if}
		</div>
		<button
			class="btn quiet small icon"
			type="button"
			aria-label="Close"
			title="Close (Esc)"
			onclick={() => closePort()}
		>
			<X size={16} />
		</button>
	</header>

	<div class="body">
		{#if detail.error}
			<Problem error={detail.error} />
		{:else if d && p}
			{#if p.description}<p class="description">{p.description}</p>{/if}
			<div class="row wrap states">
				<State
					tone={f.TONE.status[p.status]}
					label={f.STATUS[p.status] + (p.errReason ? `: ${p.errReason}` : '')}
				/>
				<span title={d.roleReasons.join('\n')}>{f.ROLE[d.role]}</span>
				{#if d.identity !== 'not-applicable'}<State
						tone={f.TONE.identity[d.identity]}
						label="802.1X {f.IDENTITY[d.identity].toLowerCase()}"
					/>{/if}
			</div>
			<div class="row wrap">
				{#if d.reclaim === 'ready' || d.reclaim === 'review'}
					<button class="btn primary small" type="button" onclick={() => start('park')}>Take back</button>
				{/if}
				{#if p.status === 'admin-down'}<button
						class="btn small"
						type="button"
						onclick={() => start('enable')}
					>
						Turn on
					</button>{/if}
				<button class="btn small" type="button" onclick={() => start('configure')}>Configure</button>
				<button class="btn small" type="button" onclick={() => terminals.openDevice(d.deviceId, d.hostname)}>
					<SquareTerminal size={14} />Terminal
				</button>
				<Menu label="More" class="btn small icon">
					{#snippet button()}<Ellipsis size={15} />{/snippet}
					<button type="button" onclick={() => selection.toggle(d.deviceId, d.port, d.hostname)}>
						{chosen ? 'Remove from selection' : 'Add to selection'}
					</button>
					{#if kept}
						<button
							type="button"
							onclick={() => call('exceptions.remove', { id: kept.id }).catch((e) => app.fail(e))}
						>
							Stop protecting this port
						</button>
					{:else}
						<button type="button" onclick={() => (protecting = true)}>Never take this port back</button>
					{/if}
					<button type="button" onclick={() => writeClipboard(`${d.hostname} ${p.name}`)}>Copy name</button>
				</Menu>
			</div>

			<dl class="facts">
				{#if p.status === 'connected'}
					<dt>Speed</dt>
					<dd>{f.speed(p.speedMbps) || 'Unknown'}{p.duplex ? `, ${p.duplex} duplex` : ''}</dd>
				{:else}
					<dt>Idle for</dt>
					<dd>
						{#if d.idle.days === null}An unknown time{:else}{d.idle.bound === 'at-least'
								? 'At least '
								: ''}{f.days(d.idle.days)}{/if}
					</dd>
				{/if}
				{#if p.mode === 'trunk'}
					<dt>Trunk</dt>
					<dd>Native VLAN {p.nativeVlan ?? 1}, carries {p.trunkVlans || 'all'}</dd>
				{:else if p.accessVlan}
					<dt>VLAN</dt>
					<dd>{p.accessVlan}{p.voiceVlan ? `, voice ${p.voiceVlan}` : ''}</dd>
				{/if}
				{#if p.channel}
					<dt>Port-channel</dt>
					<dd>{p.channel}</dd>
				{/if}
				{#each p.neighbors as n (n.protocol + n.name + n.port)}
					<dt>Neighbor</dt>
					<dd>
						{n.name}{n.port ? `, ${n.port}` : ''}
						<span class="muted small">
							{[n.platform, n.address, n.protocol.toUpperCase()].filter(Boolean).join(', ')}
						</span>
					</dd>
				{/each}
				{#if p.poe && (p.poe.watts > 0 || p.poe.state !== 'off')}
					<dt>Power</dt>
					<dd>
						{p.poe.state === 'delivering' ? `${f.decimal(p.poe.watts)} W` : p.poe.state}{p.poe.maxWatts
							? ` of ${f.round(p.poe.maxWatts)} W`
							: ''}
						<span class="muted small">
							{[p.poe.device, p.poe.class && `class ${p.poe.class}`].filter(Boolean).join(', ')}
						</span>
					</dd>
				{/if}
				{#if p.macs.length}
					<dt>Seen</dt>
					<dd class="mono small">
						{p.macs
							.slice(0, 6)
							.map((m) => m.mac + (m.vlan ? ` (${m.vlan})` : ''))
							.join(', ')}{p.macs.length > 6 ? ` and ${p.macs.length - 6} more` : ''}
					</dd>
				{/if}
				{#each p.sessions as s (s.mac + s.domain)}
					<dt>Session</dt>
					<dd>
						{s.authorized ? 'Authorized' : 'Not authorized'} by {s.method}, {s.domain.toLowerCase()}
						<span class="mono small muted">{s.mac}</span>
					</dd>
				{/each}
				<dt>Last traffic</dt>
				<dd>In {age(p.lastInput).toLowerCase()}, out {age(p.lastOutput).toLowerCase()}</dd>
				{#if p.counters}
					<dt>Load</dt>
					<dd>In {f.rate(p.counters.inBps)}, out {f.rate(p.counters.outBps)}</dd>
					<dt>Errors</dt>
					<dd>
						{f.n(p.counters.inErrors)} in ({f.n(p.counters.crc)} CRC), {f.n(p.counters.outErrors)} out, {f.n(
							p.counters.outDrops
						)} dropped
					</dd>
				{/if}
			</dl>

			{#if d.issues.length}
				<section>
					<h3>Problems</h3>
					<ul class="stack">
						{#each d.issues as i (i.id)}
							<li>
								<State tone={f.TONE.severity[i.severity]} label={i.title} />
								<p class="muted small">{i.detail}</p>
							</li>
						{/each}
					</ul>
				</section>
			{/if}

			{#if d.reclaim !== 'not-applicable' && p.status !== 'connected'}
				<section>
					<h3>Can it be taken back?</h3>
					<State tone={RECLAIM_TONE[d.reclaim] ?? 'quiet'} label={f.RECLAIM[d.reclaim]} />
					<ul class="reasons small">
						{#each d.guards as g (g.id + g.reason)}<li>
								<State tone={GUARD[g.level]} label={g.reason} />
							</li>{/each}
						{#each d.idle.evidence as e (e)}<li class="muted">{e}</li>{/each}
					</ul>
				</section>
			{/if}

			{#if d.rules.length}
				<section>
					<div class="row">
						<h3 class="grow">Policy</h3>
						{#if fixes.length > 1}<button
								class="btn small"
								type="button"
								onclick={() => start('remediate', fixes)}
							>
								Fix all {fixes.length}
							</button>{/if}
					</div>
					{#each failing as r (r.explanation.rule)}
						<details open={failing.length === 1}>
							<summary>
								<State tone={r.waived ? 'quiet' : f.TONE.severity[r.severity]} label={r.title} />
								<span class="muted small">{r.waived ? 'Accepted' : f.SEVERITY[r.severity]}</span>
							</summary>
							<Evidence explanation={r.explanation} />
							{#if !r.waived}
								<div class="row">
									{#if r.fixable}<button
											class="btn small"
											type="button"
											onclick={() => start('remediate', [r.explanation.rule])}
										>
											Fix
										</button>{/if}
									<button
										class="btn quiet small"
										type="button"
										onclick={() => {
											accepting = { rule: r.explanation.rule, title: r.title };
											acceptOpen = true;
										}}
									>
										Accept for now
									</button>
								</div>
							{/if}
						</details>
					{:else}
						<State tone="good" label="No rule fails" />
					{/each}
					{#if others.length}
						<details>
							<summary class="muted small">{f.plural(others.length, 'other rule')}</summary>
							<ul class="stack">
								{#each others as r (r.explanation.rule)}
									<li>
										<details>
											<summary><State tone={OUTCOME[r.explanation.outcome][0]} label={r.title} /></summary>
											<Evidence explanation={r.explanation} />
										</details>
									</li>
								{/each}
							</ul>
						</details>
					{/if}
				</section>
			{/if}

			<section>
				<h3>Configuration</h3>
				{#if lines.length}
					<pre class="config">{#each lines as l, i (i)}<span
								class={{ from: l.template }}
								title={l.template ? `From template ${l.template}` : undefined}
								>{l.text}
</span>{/each}</pre>
					{#if lines.some((l) => l.template)}<p class="small muted">
							Dimmed lines come from a template.
						</p>{/if}
				{:else}
					<p class="muted">Nothing is configured, or the configuration has not been read.</p>
				{/if}
			</section>
			<p class="small faint">Read {f.ago(d.collectedAt)}</p>

			<Protect
				bind:open={protecting}
				rule="keep-port"
				title="Never take {d.port} back"
				deviceId={d.deviceId}
				port={d.port}
			/>
			{#if accepting}
				<Protect
					bind:open={acceptOpen}
					rule={accepting.rule}
					title="Accept: {accepting.title}"
					deviceId={d.deviceId}
					port={d.port}
				/>
			{/if}
		{/if}
	</div>
</aside>

<style>
	aside {
		display: flex;
		flex-direction: column;
		flex: none;
		width: 430px;
		border-left: 1px solid var(--line);
		background: var(--panel);
	}
	header {
		display: flex;
		align-items: flex-start;
		gap: 8px;
		padding: 14px 12px 10px 18px;
	}
	h2 {
		font-size: 18px;
	}
	.body {
		display: flex;
		flex-direction: column;
		gap: 14px;
		flex: 1;
		min-height: 0;
		padding: 0 18px 24px;
		overflow-y: auto;
	}
	.description {
		overflow-wrap: anywhere;
	}
	.states {
		gap: 4px 16px;
	}
	.facts {
		font-size: 13px;
	}
	section {
		display: grid;
		gap: 8px;
		padding-top: 14px;
		border-top: 1px solid var(--line);
	}
	.reasons {
		display: grid;
		gap: 3px;
	}
	.reasons :global(.state) {
		white-space: normal;
	}
	details > :global(*:not(summary)) {
		margin-top: 8px;
	}
	summary {
		cursor: pointer;
	}
	summary:has(:global(.state)) {
		display: flex;
		justify-content: space-between;
		gap: 10px;
	}
	summary :global(.state) {
		white-space: normal;
	}
	.config {
		padding: 10px 12px;
		border-radius: var(--r);
		background: var(--well);
		font-size: 12.5px;
		line-height: 1.55;
	}
	.config .from {
		color: var(--faint);
	}
	@media (max-width: 1180px) {
		aside {
			position: absolute;
			inset: 0 0 0 auto;
			z-index: 20;
			box-shadow: var(--shadow);
		}
	}
</style>
