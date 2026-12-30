<script lang="ts">
	import { call } from '#lib/api/client.ts';
	import type { Settings, Theme } from '#lib/api/types.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { action } from '#lib/state/live.svelte.ts';
	import Choice from '#lib/ui/Choice.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import Backup from './Backup.svelte';
	import NewPassphrase from './NewPassphrase.svelte';
	import Row from './Row.svelte';

	/** How PRISM looks and how it is locked. All of it acts at once. */
	const status = $derived(app.status);
	let dialog = $state<'passphrase' | 'remove' | 'start-over' | null>(null);
	let current = $state('');
	let next = $state('');
	let confirm = $state('');

	const set = action(async (part: Partial<Settings>) => {
		await call('settings.save', { ...(await call('settings.get')), ...part });
		await app.refresh();
	});
	const passphrase = action(async () => {
		await call('app.passphrase', { current: current || null, new: dialog === 'remove' ? null : next });
		app.toast({
			tone: 'good',
			title: dialog === 'remove' ? 'PRISM opens without a passphrase' : 'The passphrase is set'
		});
		open(null);
		await app.refresh();
	});
	const reset = action(async () => {
		await call('app.startOver', { confirm });
		open(null);
		await app.refresh();
	});
	function open(what: typeof dialog) {
		current = next = confirm = '';
		passphrase.clear();
		reset.clear();
		dialog = what;
	}
	const minutes = $derived(
		[0, 5, 10, 15, 30, 60, 240, 480]
			.concat(status?.lockAfterMinutes ?? 0)
			.filter((m, i, all) => all.indexOf(m) === i)
			.sort((a, b) => a - b)
	);
	const say = (m: number) =>
		m === 0
			? 'Never'
			: m < 60
				? `After ${m} minutes`
				: m % 60
					? `After ${m} minutes`
					: `After ${m / 60} ${m === 60 ? 'hour' : 'hours'}`;
</script>

<Row plain label="Theme">
	<Choice
		value={status?.theme ?? 'dark'}
		label="Theme"
		options={[
			{ value: 'dark', label: 'Dark' },
			{ value: 'light', label: 'Light' },
			{ value: 'system', label: 'As the system' }
		]}
		onchange={(theme: Theme) => set.run({ theme })}
	/>
</Row>
<Row
	plain
	label="Passphrase"
	hint={status?.hasPassphrase
		? 'PRISM asks for it when it starts and after it has been locked. Nobody can recover it.'
		: 'What PRISM stores is encrypted with a key that only your account on this computer can use. A passphrase protects it from others who use your account.'}
>
	<button class="btn small" type="button" onclick={() => open('passphrase')}>
		{status?.hasPassphrase ? 'Change' : 'Set a passphrase'}
	</button>
	{#if status?.hasPassphrase}
		<button class="btn quiet small" type="button" onclick={() => open('remove')}>Remove</button>
	{/if}
</Row>
<Row
	label="Lock when nobody uses it"
	hint={status?.hasPassphrase ? 'Jobs that are running continue.' : 'Set a passphrase first.'}
>
	{#snippet children({ id, described })}
		<select
			{id}
			class="input"
			aria-describedby={described}
			disabled={!status?.hasPassphrase}
			value={status?.lockAfterMinutes ?? 0}
			onchange={(e) => set.run({ lockAfterMinutes: Number(e.currentTarget.value) })}
		>
			{#each minutes as m (m)}<option value={m}>{say(m)}</option>{/each}
		</select>
	{/snippet}
</Row>
<Backup />
<Row
	plain
	label="Data folder"
	hint="Copying it to another computer is not enough: its key stays in this account. Use a backup."
>
	<span class="mono small folder">{status?.dataFolder}</span>
</Row>
<Row
	plain
	label="Start over"
	hint="Deletes everything encrypted: credentials, stored configurations, plans and recordings."
>
	<button class="btn small" type="button" onclick={() => open('start-over')}>Start over</button>
</Row>
{#if set.error}<div class="pad"><Problem error={set.error} compact /></div>{/if}

<Dialog
	bind:open={
		() => dialog === 'passphrase' || dialog === 'remove',
		(v) => {
			if (!v) open(null);
		}
	}
	title={dialog === 'remove'
		? 'Remove the passphrase'
		: status?.hasPassphrase
			? 'Change the passphrase'
			: 'Set a passphrase'}
	width={440}
>
	<form
		class="stack wide"
		autocomplete="off"
		onsubmit={(e) => {
			e.preventDefault();
			void passphrase.run();
		}}
	>
		{#if status?.hasPassphrase}
			<Field label="Current passphrase">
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
		{#if dialog === 'remove'}
			<p class="muted">
				Whoever uses your account on this computer can then open PRISM and use the credentials in it.
			</p>
		{:else}
			<NewPassphrase
				bind:value={next}
				label="New passphrase"
				hint={(min) => `At least ${min} characters. If it is lost, everything encrypted is lost with it.`}
			/>
		{/if}
		<Problem error={passphrase.error} compact />
		<div>
			<button
				class={['btn', dialog === 'remove' ? 'danger' : 'primary']}
				type="submit"
				aria-busy={passphrase.busy}
			>
				{dialog === 'remove' ? 'Remove' : status?.hasPassphrase ? 'Change' : 'Set'}
			</button>
		</div>
	</form>
</Dialog>

<Dialog
	bind:open={
		() => dialog === 'start-over',
		(v) => {
			if (!v) open(null);
		}
	}
	title="Start over?"
	width={480}
>
	<form
		class="stack wide"
		onsubmit={(e) => {
			e.preventDefault();
			void reset.run();
		}}
	>
		<p>
			This deletes the credentials, the stored configurations, all plans and the recordings, and makes a new
			key. Open terminals are closed. It cannot be undone. Switches, their ports, policies, exceptions and the
			audit log stay.
		</p>
		<Field label="Type “start over” to confirm">
			{#snippet children({ id })}<input
					{id}
					class="input"
					autocomplete="off"
					bind:value={confirm}
				/>{/snippet}
		</Field>
		<Problem error={reset.error} compact />
		<div>
			<button
				class="btn danger"
				type="submit"
				aria-busy={reset.busy}
				disabled={confirm.trim().toLowerCase() !== 'start over'}
			>
				Delete and start over
			</button>
		</div>
	</form>
</Dialog>

<style>
	.folder {
		overflow-wrap: anywhere;
		user-select: all;
	}
</style>
