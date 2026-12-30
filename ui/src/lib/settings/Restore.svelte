<script lang="ts">
	import { restoreBackup } from '#lib/api/client.ts';
	import { app, RESTORED } from '#lib/state/app.svelte.ts';
	import { action } from '#lib/state/live.svelte.ts';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Problem from '#lib/ui/Problem.svelte';

	/** Put a backup in place of everything here. Only the desktop app can: it closes the data first. */
	let { open = $bindable() }: { open: boolean } = $props();
	let passphrase = $state('');

	const restore = action(async () => {
		const madeAt = await restoreBackup(passphrase);
		if (!madeAt) return;
		// Whatever this page knows is about the data from before.
		sessionStorage.setItem(RESTORED, madeAt);
		location.assign('/');
	});
	$effect(() => {
		if (open) return;
		passphrase = '';
		restore.clear();
	});
</script>

<Dialog bind:open title="Restore a backup" width={460}>
	<form
		class="stack wide"
		autocomplete="off"
		onsubmit={(e) => {
			e.preventDefault();
			void restore.run();
		}}
	>
		<p class="muted">
			PRISM becomes what it was when the backup was made.
			{#if app.status?.devices}
				What is in it now is kept as another file in the data folder. Open terminals are closed.
			{/if}
		</p>
		<Field label="Passphrase of the backup">
			{#snippet children({ id })}<input
					{id}
					class="input"
					type="password"
					required
					autocomplete="off"
					bind:value={passphrase}
				/>{/snippet}
		</Field>
		<Problem error={restore.error} compact />
		<div>
			<button class="btn primary" type="submit" aria-busy={restore.busy}>Choose the file</button>
		</div>
	</form>
</Dialog>
