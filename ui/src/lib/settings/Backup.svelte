<script lang="ts">
	import { isDesktop, saveBackup } from '#lib/api/client.ts';
	import * as f from '#lib/format.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { action } from '#lib/state/live.svelte.ts';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import NewPassphrase from './NewPassphrase.svelte';
	import Restore from './Restore.svelte';
	import Row from './Row.svelte';

	/** One encrypted file with everything, because the data folder is no use on another computer. */
	let open = $state(false);
	let restoring = $state(false);
	let current = $state('');
	let next = $state('');
	const last = $derived(app.status?.lastBackup);

	const save = action(async () => {
		const name = await saveBackup(next, current || null);
		if (!name) return;
		open = false;
		app.toast({ tone: 'good', title: 'The backup is saved', detail: name });
		await app.refresh();
	});
	$effect(() => {
		if (open) return;
		current = next = '';
		save.clear();
	});
</script>

<Row
	plain
	label="Backup"
	hint={[
		'One encrypted file with everything in PRISM. It also moves PRISM to another computer.',
		last ? `The last one was made ${f.ago(last)}.` : 'There is none yet.',
		isDesktop ? '' : 'To restore one, close PRISM and run “prism restore”.'
	].join(' ')}
>
	<button class="btn small" type="button" onclick={() => (open = true)}>Back up</button>
	{#if isDesktop}
		<button class="btn quiet small" type="button" onclick={() => (restoring = true)}>Restore</button>
	{/if}
</Row>

<Dialog bind:open title="Back up PRISM" width={460}>
	<form
		class="stack wide"
		autocomplete="off"
		onsubmit={(e) => {
			e.preventDefault();
			void save.run();
		}}
	>
		<p class="muted">
			The file contains the credentials, configurations and plans, so it opens only with a passphrase of its
			own. Keep it on another disk.
		</p>
		{#if app.status?.hasPassphrase}
			<Field label="Passphrase of PRISM">
				{#snippet children({ id })}<input
						{id}
						class="input"
						type="password"
						required
						autocomplete="current-password"
						bind:value={current}
					/>{/snippet}
			</Field>
		{/if}
		<NewPassphrase
			bind:value={next}
			label="Passphrase for the backup"
			hint={(min) => `At least ${min} characters. Without it, nobody can open the backup.`}
		/>
		<Problem error={save.error} compact />
		<div>
			<button class="btn primary" type="submit" aria-busy={save.busy}>
				{save.busy ? 'Saving' : 'Back up'}
			</button>
		</div>
	</form>
</Dialog>
<Restore bind:open={restoring} />
