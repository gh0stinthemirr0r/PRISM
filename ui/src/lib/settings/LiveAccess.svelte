<script lang="ts">
	import { call } from '#lib/api/client.ts';
	import * as f from '#lib/format.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { action } from '#lib/state/live.svelte.ts';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import State from '#lib/ui/State.svelte';

	/** Whether PRISM may change real switches at all. Off, unless somebody allows it for a while. */
	const live = $derived(app.status?.live);
	let asking = $state(false);
	let reason = $state('');
	let hours = $state(4);

	const allow = action(async () => {
		await call('live.allow', { reason, hours });
		asking = false;
		await app.refresh();
	});
	const stop = action(async () => {
		await call('live.stop');
		await app.refresh();
	});
</script>

<div class="pad stack">
	{#if live}
		<p><State tone="warn" label="Allowed until {f.when(live.until)}" /></p>
		<p class="muted">{live.by} allowed it {f.ago(live.since)}: {live.reason}</p>
		<div class="row">
			<button class="btn" type="button" aria-busy={stop.busy} onclick={() => stop.run()}>
				Switch off now
			</button>
		</div>
		<Problem error={stop.error} compact />
	{:else}
		<p><State tone="quiet" label="Switched off" /></p>
		<p class="muted">
			Changes to real switches can be planned, rehearsed and approved, but not carried out. Allow them for the
			hours in which you need them, and they switch themselves off again. The simulated network is not
			affected.
		</p>
		<div class="row">
			<button
				class="btn"
				type="button"
				onclick={() => {
					allow.clear();
					reason = '';
					asking = true;
				}}
			>
				Allow for a while
			</button>
		</div>
	{/if}
</div>

<Dialog bind:open={asking} title="Allow changes to real switches">
	<form
		class="stack wide"
		onsubmit={(e) => {
			e.preventDefault();
			void allow.run();
		}}
	>
		<p class="muted">
			Each change still needs its own approval, from someone other than the person who planned it.
		</p>
		<Field label="Why" hint="It is written to the audit log.">
			{#snippet children({ id, described })}
				<input
					{id}
					class="input"
					required
					minlength="5"
					maxlength="300"
					aria-describedby={described}
					placeholder="Maintenance window Tuesday, CHG0012345"
					bind:value={reason}
				/>
			{/snippet}
		</Field>
		<Field label="For">
			{#snippet children({ id })}
				<select {id} class="input" bind:value={hours}>
					{#each [1, 2, 4, 8, 12, 24, 48, 72] as h (h)}<option value={h}>{f.plural(h, 'hour')}</option>{/each}
				</select>
			{/snippet}
		</Field>
		<Problem error={allow.error} compact />
		<div><button class="btn primary" type="submit" aria-busy={allow.busy}>Allow</button></div>
	</form>
</Dialog>
