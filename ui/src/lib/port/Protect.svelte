<script lang="ts">
	import { call } from '#lib/api/client.ts';
	import { action } from '#lib/state/live.svelte.ts';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Problem from '#lib/ui/Problem.svelte';

	/** Accept a deviation, or keep a port from being taken back. Always with a reason and an end. */
	let {
		open = $bindable(),
		rule,
		title,
		deviceId = null,
		port = null
	}: {
		open: boolean;
		rule: string;
		title: string;
		deviceId?: number | null;
		port?: string | null;
	} = $props();
	let reason = $state('');
	let days = $state(90);
	const add = action(async () => {
		await call('exceptions.add', { rule, deviceId, port, reason, days });
		reason = '';
		open = false;
	});
</script>

<Dialog bind:open {title} width={440}>
	<form
		class="stack wide"
		onsubmit={(e) => {
			e.preventDefault();
			void add.run();
		}}
	>
		<Field label="Reason" hint="Reviewers and the audit log see this.">
			{#snippet children({ id, described })}
				<textarea {id} class="input" rows="3" required aria-describedby={described} bind:value={reason}
				></textarea>
			{/snippet}
		</Field>
		<Field label="For how long" hint="It ends by itself, so nothing is forgotten.">
			{#snippet children({ id, described })}
				<select {id} class="input" aria-describedby={described} bind:value={days}>
					<option value={30}>30 days</option>
					<option value={90}>90 days</option>
					<option value={180}>6 months</option>
					<option value={365}>1 year</option>
				</select>
			{/snippet}
		</Field>
		<Problem error={add.error} compact />
		<div>
			<button class="btn primary" type="submit" aria-busy={add.busy}>
				{rule === 'keep-port' ? 'Protect' : 'Accept'}
			</button>
		</div>
	</form>
</Dialog>
