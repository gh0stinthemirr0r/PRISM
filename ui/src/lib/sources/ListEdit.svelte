<script lang="ts">
	import { call } from '#lib/api/client.ts';
	import type { Source } from '#lib/api/types.ts';
	import { action } from '#lib/state/live.svelte.ts';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import CredentialPick from './CredentialPick.svelte';

	/** The name of a list of switches, and the login they share. */
	let { open = $bindable(), source }: { open: boolean; source?: Source } = $props();
	let name = $state('');
	let pick = $state<ReturnType<typeof CredentialPick>>();
	$effect(() => {
		if (!open) return;
		save.clear();
		name = source?.name ?? '';
	});
	const save = action(async () => {
		if (!source) return;
		const cliCredential = await pick!.settle(name);
		await call('sources.save', {
			id: source.id,
			name,
			kind: 'manual',
			url: '',
			tls: { kind: 'system' },
			apiCredential: null,
			cliCredential
		});
		open = false;
	});
</script>

<Dialog bind:open title="Change {source?.name}">
	<form
		class="stack wide"
		autocomplete="off"
		onsubmit={(e) => {
			e.preventDefault();
			void save.run();
		}}
	>
		<Field label="Name">
			{#snippet children({ id })}<input
					{id}
					class="input"
					maxlength="80"
					required
					bind:value={name}
				/>{/snippet}
		</Field>
		<CredentialPick bind:this={pick} stored={source?.cliCredential} label="Login for these switches" enable />
		<Problem error={save.error} compact />
		<div><button class="btn primary" type="submit" aria-busy={save.busy}>Save</button></div>
	</form>
</Dialog>
