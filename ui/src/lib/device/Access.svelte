<script lang="ts">
	import { call } from '#lib/api/client.ts';
	import type { AccessPath, Device } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import { action } from '#lib/state/live.svelte.ts';
	import Problem from '#lib/ui/Problem.svelte';
	import State from '#lib/ui/State.svelte';

	/** The ways into a switch, tried from this computer, and how safe each one is. */
	let { device }: { device: Device } = $props();
	let paths = $state.raw<AccessPath[]>();
	const check = action(async () => (paths = await call('devices.access', { id: device.id })));
	const trust = action(() => call('devices.trust', { id: device.id }));
	const REACH = { open: 'Open', closed: 'Closed', silent: 'No answer' };
	const VERDICT: Record<AccessPath['verdict'], [f.Tone, string]> = {
		good: ['good', 'Good'],
		weak: ['warn', 'Outdated'],
		risk: ['critical', 'Should be off'],
		none: ['quiet', '']
	};
</script>

<div class="stack wide">
	{#if device.lastError?.code === 'host-key-changed'}
		<Problem error={device.lastError}>
			<button
				class="btn small"
				type="button"
				style:margin-top="10px"
				aria-busy={trust.busy}
				onclick={() => trust.run()}
			>
				The switch was replaced, trust the new key
			</button>
		</Problem>
	{/if}
	{#if device.security}
		<dl class="facts">
			<dt>SSH protection</dt>
			<dd>
				<State tone={f.TONE.posture[device.security.posture]} label={f.POSTURE[device.security.posture]} />
			</dd>
			<dt>Key exchange</dt>
			<dd class="mono">{device.security.kex}</dd>
			<dt>Host key</dt>
			<dd class="mono">{device.security.hostKey}, {device.security.fingerprint}</dd>
			<dt>Encryption</dt>
			<dd class="mono">{device.security.cipher}, {device.security.mac}</dd>
		</dl>
	{/if}
	<div class="row">
		<button class="btn" type="button" aria-busy={check.busy} onclick={() => check.run()}>
			{check.busy ? 'Trying each service' : paths ? 'Check again' : 'Check which services are open'}
		</button>
		<span class="muted small">
			Connects to the management ports of this switch and closes again. Nothing is changed.
		</span>
	</div>
	<Problem error={check.error ?? trust.error} />
	{#if paths}
		<table class="plain">
			<thead>
				<tr>
					<th>Service</th><th class="num">Port</th><th>Reachable</th><th>Verdict</th><th>What was found</th>
				</tr>
			</thead>
			<tbody>
				{#each paths as p (p.service + p.port)}
					<tr>
						<td>{p.service}</td>
						<td class="num">{p.port}</td>
						<td>{REACH[p.reach]}</td>
						<td>
							{#if p.verdict !== 'none'}<State
									tone={VERDICT[p.verdict][0]}
									label={VERDICT[p.verdict][1]}
								/>{/if}
						</td>
						<td class="muted">{p.detail}</td>
					</tr>
				{/each}
			</tbody>
		</table>
	{/if}
</div>
