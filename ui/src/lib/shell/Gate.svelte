<script lang="ts">
	import { ApiError, call, isDesktop } from '#lib/api/client.ts';
	import type { Code } from '#lib/api/types.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import Restore from '#lib/settings/Restore.svelte';
	import { action } from '#lib/state/live.svelte.ts';
	import Field from '#lib/ui/Field.svelte';
	import Mark from '#lib/ui/Mark.svelte';
	import Problem from '#lib/ui/Problem.svelte';

	/** What stands between a person and their network: a passphrase, or a key that is gone. */
	let passphrase = $state('');
	let field = $state<HTMLInputElement>();
	let confirm = $state('');
	let forgot = $state(false);
	let restoring = $state(false);
	const broken = $derived(app.status?.broken ?? false);
	const titles: Partial<Record<Code, string>> = { denied: 'No access', busy: 'PRISM is open elsewhere' };

	const unlock = action(async () => {
		try {
			await call('app.unlock', { passphrase });
			await app.refresh();
		} finally {
			passphrase = '';
			field?.focus();
		}
	});
	const reset = action(async () => {
		await call('app.startOver', { confirm });
		await app.refresh();
	});
</script>

<main>
	<div class="card">
		<Mark size={46} />
		{#if app.failure}
			<h1>{titles[app.failure.code] ?? 'PRISM does not answer'}</h1>
			<Problem error={app.failure} />
			<button class="btn" type="button" onclick={() => app.refresh()}>Try again</button>
		{:else if broken || forgot}
			<h1>{broken ? 'The key to your data is missing' : 'Start over without the passphrase'}</h1>
			<p class="muted">
				{#if broken}
					PRISM keeps its key in the credential store of this operating system account, and it is not there.
					That happens when the data was copied from another computer or account.
				{:else}
					Nobody can recover the passphrase, not even PRISM.
				{/if}
			</p>
			{#if isDesktop}
				<button class="btn" type="button" onclick={() => (restoring = true)}>Restore a backup</button>
			{:else}
				<p class="muted">If you have a backup, close PRISM and run “prism restore”.</p>
			{/if}
			<p class="muted">
				Without a backup you can start over. That deletes everything encrypted: credentials, stored
				configurations, plans and recordings. Open terminals are closed. Devices, their ports, policies,
				exceptions and the audit log stay.
			</p>
			<form
				onsubmit={(e) => {
					e.preventDefault();
					void reset.run();
				}}
			>
				<Field label="Type “start over” to confirm">
					{#snippet children({ id })}<input
							{id}
							class="input"
							bind:value={confirm}
							autocomplete="off"
						/>{/snippet}
				</Field>
				<Problem error={reset.error} compact />
				<div class="row">
					<button
						class="btn danger"
						type="submit"
						aria-busy={reset.busy}
						disabled={confirm.trim().toLowerCase() !== 'start over'}
					>
						Delete and start over
					</button>
					{#if !broken}<button class="btn quiet" type="button" onclick={() => (forgot = false)}>
							Go back
						</button>{/if}
				</div>
			</form>
		{:else}
			<h1>PRISM is locked</h1>
			<form
				onsubmit={(e) => {
					e.preventDefault();
					void unlock.run();
				}}
			>
				<Field label="Passphrase" error={unlock.error ? ApiError.from(unlock.error).message : undefined}>
					{#snippet children({ id, described })}
						<!-- svelte-ignore a11y_autofocus -->
						<input
							{id}
							class="input"
							type="password"
							autocomplete="current-password"
							autofocus
							aria-describedby={described}
							aria-invalid={!!unlock.error}
							bind:this={field}
							bind:value={passphrase}
						/>
					{/snippet}
				</Field>
				<div class="row">
					<button class="btn primary" type="submit" aria-busy={unlock.busy} disabled={!passphrase}>
						{unlock.busy ? 'Opening' : 'Unlock'}
					</button>
					<button class="btn quiet" type="button" onclick={() => (forgot = true)}>I forgot it</button>
				</div>
			</form>
		{/if}
	</div>
</main>
<Restore bind:open={restoring} />

<style>
	main {
		display: grid;
		place-items: center;
		height: 100%;
		padding: 24px;
		overflow: auto;
	}
	.card {
		display: grid;
		justify-items: start;
		gap: 16px;
		width: min(400px, 100%);
	}
	form {
		display: grid;
		gap: 14px;
		width: 100%;
	}
</style>
