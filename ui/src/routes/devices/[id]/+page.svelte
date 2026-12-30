<script lang="ts">
	import Ellipsis from '@lucide/svelte/icons/ellipsis';
	import RefreshCw from '@lucide/svelte/icons/refresh-cw';
	import SquareTerminal from '@lucide/svelte/icons/square-terminal';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { call } from '#lib/api/client.ts';
	import type { Finding, Probe, ProbeState } from '#lib/api/types.ts';
	import { planner } from '#lib/change/draft.svelte.ts';
	import Access from '#lib/device/Access.svelte';
	import ConfigView from '#lib/device/ConfigView.svelte';
	import EditDevice from '#lib/device/EditDevice.svelte';
	import * as f from '#lib/format.ts';
	import { openPort, portsWith, setParams } from '#lib/links.ts';
	import Evidence from '#lib/port/Evidence.svelte';
	import Protect from '#lib/port/Protect.svelte';
	import { app } from '#lib/state/app.svelte.ts';
	import { action, live } from '#lib/state/live.svelte.ts';
	import { terminals } from '#lib/terminal/terminals.svelte.ts';
	import Choice from '#lib/ui/Choice.svelte';
	import Confirm from '#lib/ui/Confirm.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Figure from '#lib/ui/Figure.svelte';
	import Head from '#lib/ui/Head.svelte';
	import Menu from '#lib/ui/Menu.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import State from '#lib/ui/State.svelte';
	import Wall from '#lib/wall/Wall.svelte';

	const id = $derived(Number(page.params.id));
	const detail = live('devices.get', () => ({ id }), 'estate', 'policy', 'settings');
	const d = $derived(detail.data);
	const wall = live(
		'estate.wall',
		() => (d ? { query: `device:"${d.device.hostname}"` } : undefined),
		'estate',
		'policy',
		'settings'
	);
	const mine = $derived(wall.data?.filter((w) => w.id === id) ?? []);

	type Tab = 'ports' | 'policy' | 'config' | 'access' | 'data';
	const tab = $derived((page.url.searchParams.get('tab') as Tab) ?? 'ports');
	let lens = $state('status');
	let editing = $state(false);
	let removing = $state(false);

	const failing = $derived(d?.findings.filter((x) => x.fail > 0) ?? []);
	const passing = $derived(d?.findings.filter((x) => x.fail === 0) ?? []);
	const fixable = $derived(failing.filter((x) => x.fixable));
	let explained = $state('');
	const why = live(
		'policy.explain',
		() => (explained ? { deviceId: id, rule: explained } : undefined),
		'estate',
		'policy'
	);
	let accepting = $state.raw<Finding>();
	let acceptOpen = $state(false);

	const collect = action(async () => {
		try {
			await call('devices.collect', { ids: [id] });
		} catch (e) {
			app.fail(e);
		}
	});
	async function tamper() {
		try {
			await call('lab.tamper', { id });
			app.toast({
				tone: 'plain',
				title: 'Somebody just changed this switch',
				detail: 'Read it again to see what PRISM finds.'
			});
		} catch (e) {
			app.fail(e);
		}
	}

	const PROBES: Record<Probe, string> = {
		version: 'Software and hardware',
		'running-config': 'Configuration',
		interfaces: 'Interface counters',
		'interface-status': 'Interface status',
		'err-disabled': 'Reasons for err-disabled ports',
		switchport: 'Switchport modes',
		vlans: 'VLANs',
		'ether-channel': 'Port-channels',
		cdp: 'CDP neighbors',
		lldp: 'LLDP neighbors',
		'mac-table': 'MAC addresses',
		'power-inline': 'Power over Ethernet',
		'access-sessions': '802.1X sessions',
		'spanning-tree': 'Spanning tree',
		stack: 'Stack'
	};
	const PROBE: Record<ProbeState, [f.Tone, string]> = {
		observed: ['good', 'Read'],
		unsupported: ['quiet', 'Not on this switch'],
		failed: ['critical', 'Failed'],
		'not-collected': ['quiet', 'Not asked']
	};
</script>

<div class="page">
	{#if detail.error}
		<Problem error={detail.error}>
			<a class="btn small" style:margin-top="10px" href="/devices">All devices</a>
		</Problem>
	{:else if d}
		<Head title={d.device.hostname}>
			<button class="btn" type="button" onclick={() => terminals.openDevice(id, d.device.hostname)}>
				<SquareTerminal size={15} />Terminal
			</button>
			<button class="btn" type="button" aria-busy={collect.busy} onclick={() => collect.run()}>
				<RefreshCw size={15} />Read now
			</button>
			<Menu label="More" class="btn icon">
				{#snippet button()}<Ellipsis size={16} />{/snippet}
				<button type="button" onclick={() => (editing = true)}>Change details</button>
				<button type="button" onclick={() => planner.start('custom', { devices: [id] })}>
					Plan commands for this switch
				</button>
				{#if d.device.lab}
					<button type="button" onclick={tamper}>Pretend somebody changed it</button>
				{/if}
				<hr />
				<button type="button" onclick={() => (removing = true)}>Delete</button>
			</Menu>
		</Head>
		<p class="about muted">
			<span class="mono">{d.device.address}</span>
			{#if d.device.site}<span>{d.device.site}</span>{/if}
			{#if d.facts?.model}<span>
					{d.facts.model}{d.facts.members.length > 1 ? ` × ${d.facts.members.length}` : ''}
				</span>{/if}
			{#if d.facts?.version}<span>{f.OS[d.facts.os]} {d.facts.version}</span>{/if}
			{#if d.facts?.uptimeSecs}<span title={d.facts.reloadReason}>
					Up for {f.span(d.facts.uptimeSecs)}
				</span>{/if}
			{#if d.device.serial}<span class="mono">{d.device.serial}</span>{/if}
			<span>{d.device.source}</span>
			{#each d.device.tags as t (t)}<span class="tag">{t}</span>{/each}
		</p>
		{#if d.device.notes}<p class="notes">{d.device.notes}</p>{/if}
		{#if d.device.lastError && d.data !== 'current'}<Problem error={d.device.lastError} />{/if}

		<div class="figures">
			<Figure
				label="Data"
				value={d.collectedAt ? f.ago(d.collectedAt) : 'None'}
				detail={d.data === 'current' ? 'read over SSH' : f.DATA[d.data]}
			/>
			<Figure
				label="Edge ports in use"
				value={d.ports ? f.percent(d.used, d.ports) : '–'}
				detail="{d.used} of {d.ports}"
			/>
			<Figure
				label="Ready to take back"
				value={f.n(d.reclaimable)}
				detail="{f.n(d.parked)} parked already"
				href={portsWith(`device:"${d.device.hostname}" reclaim:ready`)}
			/>
			<Figure
				label="Policy score"
				value={d.score === null ? '–' : f.round(d.score)}
				detail="{f.plural(failing.length, 'rule')} failing"
			/>
			<Figure label="Power over Ethernet" value="{f.n(Math.round(d.poeWatts))} W" />
		</div>

		<Choice
			value={tab}
			label="Part"
			onchange={(t) => setParams({ tab: t === 'ports' ? null : t, version: null })}
			options={[
				{ value: 'ports', label: 'Ports' },
				{ value: 'policy', label: 'Policy', count: failing.length ? String(failing.length) : undefined },
				{
					value: 'config',
					label: 'Configuration',
					count: d.configVersions > 1 ? String(d.configVersions) : undefined
				},
				{ value: 'access', label: 'Access' },
				{ value: 'data', label: 'Evidence' }
			]}
		/>

		{#if tab === 'ports'}
			{#if mine[0]?.ports.length}
				<section class="panel"><Wall devices={mine} bind:lens single /></section>
				<div class="two">
					<section class="panel">
						<header><h2 class="grow">Problems on ports</h2></header>
						<table class="plain">
							<tbody>
								{#each d.issues.slice(0, 60) as i (i.port + i.issue.id)}
									<tr>
										<td class="nowrap">
											<button class="mono link" type="button" onclick={() => openPort(id, i.port)}>
												{i.port}
											</button>
										</td>
										<td><State tone={f.TONE.severity[i.issue.severity]} label={i.issue.title} /></td>
										<td class="muted small">{i.issue.detail}</td>
									</tr>
								{:else}
									<tr><td class="muted">None.</td></tr>
								{/each}
							</tbody>
						</table>
					</section>
					<div class="stack wide">
						{#if d.facts && d.facts.members.length > 1}
							<section class="panel">
								<header><h2>Stack</h2></header>
								<table class="plain">
									<thead>
										<tr>
											<th class="num">Member</th><th>Role</th><th>State</th><th>Model</th><th>Serial</th>
										</tr>
									</thead>
									<tbody>
										{#each d.facts.members as m (m.number)}
											<tr>
												<td class="num">{m.number}</td><td>{m.role}</td><td>{m.state}</td><td>
													{m.model ?? ''}
												</td><td class="mono">{m.serial ?? ''}</td>
											</tr>
										{/each}
									</tbody>
								</table>
							</section>
						{/if}
						{#if d.facts?.vlans.length}
							<section class="panel">
								<header><h2>VLANs</h2></header>
								<table class="plain">
									<tbody>
										{#each d.facts.vlans.filter((v) => v.id < 1002 || v.id > 1005) as v (v.id)}
											<tr>
												<td class="num" style:width="60px">
													<a href={portsWith(`device:"${d.device.hostname}" vlan:${v.id}`)}>{v.id}</a>
												</td>
												<td>{v.name}</td>
												<td class="muted">{v.active ? '' : 'not active'}</td>
											</tr>
										{/each}
									</tbody>
								</table>
							</section>
						{/if}
					</div>
				</div>
			{:else if wall.data}
				<Empty title="No ports yet" detail={d.device.lastError?.message ?? 'PRISM has not read this switch.'}>
					<button class="btn" type="button" onclick={() => collect.run()}>Read it now</button>
				</Empty>
			{:else}
				<Problem error={wall.error} />
			{/if}
		{:else if tab === 'policy'}
			<section class="panel">
				<header>
					<h2 class="grow">
						{failing.length ? `${f.plural(failing.length, 'rule')} failing` : 'Every rule passes'}
					</h2>
					{#if fixable.length}
						<button
							class="btn small"
							type="button"
							onclick={() =>
								planner.start('remediate', {
									devices: [id],
									rules: fixable.map((x) => x.rule),
									title: `Fix ${f.plural(fixable.length, 'rule')} on ${d.device.hostname}`
								})}
						>
							Fix {fixable.length === failing.length ? 'all' : f.n(fixable.length)}
						</button>
					{/if}
				</header>
				<table class="plain">
					<thead><tr><th>Rule</th><th>Pack</th><th>Fails on</th><th>Since</th><th></th></tr></thead>
					<tbody>
						{#each failing as x (x.rule)}
							<tr>
								<td>
									<button
										class="link"
										type="button"
										onclick={() => (explained = explained === x.rule ? '' : x.rule)}
									>
										<State tone={f.TONE.severity[x.severity]} label={x.title} />
									</button>
								</td>
								<td class="muted">{x.packName}</td>
								<td>
									{#if x.scope === 'port'}<a href={portsWith(`device:"${d.device.hostname}" rule:${x.rule}`)}>
											{f.ports(x.fail)}
										</a>{:else}The switch{/if}
									{#if x.waived}<span class="muted small">, {x.waived} accepted</span>{/if}
								</td>
								<td class="muted nowrap">{x.since ? f.ago(x.since) : ''}</td>
								<td class="actions">
									{#if x.fixable}<button
											class="btn small"
											type="button"
											onclick={() => planner.start('remediate', { devices: [id], rules: [x.rule] })}
										>
											Fix
										</button>{/if}
									<button
										class="btn quiet small"
										type="button"
										onclick={() => {
											accepting = x;
											acceptOpen = true;
										}}
									>
										Accept for now
									</button>
								</td>
							</tr>
							{#if explained === x.rule}
								<tr class="why">
									<td colspan="5">
										{#if x.scope === 'port'}<p class="muted small">
												Open one of the ports to see which lines are missing there.
											</p>
										{:else if why.data}<Evidence explanation={why.data} />{/if}
									</td>
								</tr>
							{/if}
						{/each}
						{#each passing as x (x.rule)}
							<tr>
								<td><State tone={x.unknown && !x.pass ? 'quiet' : 'good'} label={x.title} /></td>
								<td class="muted">{x.packName}</td>
								<td class="muted">
									{x.unknown && !x.pass ? 'Unknown' : x.waived ? `${x.waived} accepted` : 'Nothing'}
								</td>
								<td></td><td></td>
							</tr>
						{/each}
					</tbody>
				</table>
			</section>
		{:else if tab === 'config'}
			<ConfigView deviceId={id} />
		{:else if tab === 'access'}
			{#key id}<Access device={d.device} />{/key}
		{:else}
			<section class="panel">
				<header><h2 class="grow">What PRISM knows, and what it does not</h2></header>
				<table class="plain">
					<tbody>
						{#each Object.entries(PROBES) as [probe, name] (probe)}
							{const state = $derived(d.coverage[probe as Probe] ?? 'not-collected')}
							<tr><td>{name}</td><td><State tone={PROBE[state][0]} label={PROBE[state][1]} /></td></tr>
						{/each}
					</tbody>
				</table>
			</section>
			<p class="muted small">
				Verdicts only use what was read. Where something is missing, PRISM says “unknown” and does not guess.
			</p>
		{/if}

		<EditDevice bind:open={editing} device={d.device} />
		<Confirm
			bind:open={removing}
			title="Delete {d.device.hostname}?"
			verb="Delete"
			work={async () => {
				await call('devices.remove', { ids: [id] });
				await goto('/devices');
			}}
		>
			<p>Its ports, configurations and history go with it. Nothing changes on the switch itself.</p>
		</Confirm>
		{#if accepting}<Protect
				bind:open={acceptOpen}
				rule={accepting.rule}
				title="Accept: {accepting.title}"
				deviceId={id}
			/>{/if}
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
	.notes {
		max-width: 90ch;
		white-space: pre-wrap;
	}
	.figures {
		display: flex;
		flex-wrap: wrap;
		gap: 4px 10px;
		margin-left: -14px;
	}
	.two {
		display: grid;
		grid-template-columns: minmax(0, 3fr) minmax(0, 2fr);
		align-items: start;
		gap: 16px;
	}
	.actions {
		text-align: right;
		white-space: nowrap;
	}
	.why:hover {
		background: none !important;
	}
	@media (max-width: 1050px) {
		.two {
			grid-template-columns: minmax(0, 1fr);
		}
	}
</style>
