<script lang="ts">
	import { call } from '#lib/api/client.ts';
	import * as f from '#lib/format.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { startLab } from '#lib/state/lab.ts';
	import { action } from '#lib/state/live.svelte.ts';
	import Confirm from '#lib/ui/Confirm.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import State from '#lib/ui/State.svelte';

	/** The invented network, for trying things out and for training. */
	const lab = $derived(app.status?.lab);
	let extra = $state(0);
	let removing = $state(false);

	const start = action(() => startLab(extra));
	const stop = action(async (remove: boolean) => {
		await call('lab.stop', { remove });
		await app.refresh();
	});
</script>

<div class="pad stack">
	{#if lab?.running}
		<p><State tone="good" label="Running with {f.switches(lab.devices)}" /></p>
		<p class="muted">
			They answer on this computer only, over real SSH. Whatever you change on them is gone when they stop.
		</p>
		<div class="row wrap">
			<button class="btn" type="button" aria-busy={stop.busy} onclick={() => stop.run(false)}>Stop</button>
			<button class="btn quiet" type="button" onclick={() => (removing = true)}>
				Stop and delete its data
			</button>
		</div>
	{:else}
		<p><State tone="quiet" label={lab?.present ? 'Stopped, its data is still here' : 'Not running'} /></p>
		<p class="muted">
			Two dozen invented Cisco switches with the problems real ones have: a wrong password, old cryptography,
			drift, idle ports. Changes to them need no second person.
		</p>
		<div class="row wrap end">
			<Field label="More access switches" optional>
				{#snippet children({ id })}<input
						{id}
						class="input num"
						type="number"
						min="0"
						max="476"
						step="1"
						bind:value={extra}
					/>{/snippet}
			</Field>
			<button class="btn" type="button" aria-busy={start.busy} onclick={() => start.run()}>Start</button>
			{#if lab?.present}<button class="btn quiet" type="button" onclick={() => (removing = true)}>
					Delete its data
				</button>{/if}
		</div>
	{/if}
	<Problem error={start.error ?? stop.error} compact />
</div>

<Confirm
	bind:open={removing}
	title="Delete the simulated network?"
	verb="Delete"
	work={async () => {
		await call('lab.stop', { remove: true });
		await app.refresh();
	}}
>
	<p>
		Its switches, their configurations and their history disappear from PRISM. Your own switches are not
		touched, and the audit log stays.
	</p>
</Confirm>

<style>
	.end {
		align-items: flex-end;
	}
	input {
		width: 170px;
	}
</style>
