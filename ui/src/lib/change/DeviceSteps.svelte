<script lang="ts">
	import type { DeviceRun, StepKind } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import Problem from '#lib/ui/Problem.svelte';
	import State from '#lib/ui/State.svelte';

	/** What happened on one switch, second by second. */
	let { run }: { run: DeviceRun } = $props();
	const KIND: Record<StepKind, string> = {
		connect: 'Connect',
		check: 'Check that nothing moved',
		configure: 'Send commands',
		verify: 'Read back and compare',
		save: 'Save to startup',
		'roll-back': 'Put back'
	};
	const time = (ms: number) => (ms < 1000 ? `${ms} ms` : `${(ms / 1000).toFixed(1)} s`);
</script>

<div class="stack wide">
	{#if run.error}<Problem error={run.error} unfolded />{/if}
	{#if run.steps.length}
		<table class="plain">
			<thead><tr><th>Step</th><th>Result</th><th class="num">Took</th><th class="num">At</th></tr></thead>
			<tbody>
				{#each run.steps as s, i (i)}
					<tr>
						<td class="nowrap"><State tone={s.ok ? 'good' : 'critical'} label={KIND[s.kind]} /></td>
						<td class="muted">{s.detail}</td>
						<td class="num nowrap">{time(s.millis)}</td>
						<td class="num nowrap muted">{f.clock(s.at)}</td>
					</tr>
				{/each}
			</tbody>
		</table>
	{:else}
		<p class="muted">{run.state === 'waiting' ? 'It has not been its turn.' : 'Nothing has happened yet.'}</p>
	{/if}
	{#each run.notes as n, i (i)}<p>{n}</p>{/each}
	{#if run.after}
		<p class="muted small">
			<a href="/devices/{run.deviceId}?tab=config&version={run.after}">
				Compare the configuration before and after
			</a>
		</p>
	{/if}
</div>
