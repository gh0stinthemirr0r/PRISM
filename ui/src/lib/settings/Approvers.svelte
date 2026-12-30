<script lang="ts">
	import Plus from '@lucide/svelte/icons/plus';
	import { call } from '#lib/api/client.ts';
	import type { Approver } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import { action, live } from '#lib/state/live.svelte.ts';
	import Choice from '#lib/ui/Choice.svelte';
	import Confirm from '#lib/ui/Confirm.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import { scrolls } from '#lib/ui/scrolls.ts';
	import NewPassphrase from './NewPassphrase.svelte';

	/** The people who may sign changes. Never the one who planned them. */
	const approvers = live('approvers.list', () => null, 'approvers');
	const active = $derived(approvers.data?.filter((a) => !a.revokedAt) ?? []);
	const former = $derived(approvers.data?.filter((a) => a.revokedAt) ?? []);

	let adding = $state(false);
	let how = $state<'here' | 'away'>('here');
	let name = $state('');
	let passphrase = $state('');
	let key = $state('');
	let revoking = $state(false);
	let who = $state.raw<Approver>();

	function start() {
		add.clear();
		name = passphrase = key = '';
		how = 'here';
		adding = true;
	}
	const add = action(async () => {
		await call(
			'approvers.add',
			how === 'here' ? { name, passphrase, publicKey: null } : { name, passphrase: null, publicKey: key }
		);
		passphrase = '';
		adding = false;
	});
</script>

<Problem error={approvers.error} compact />
{#if active.length}
	<div class="scroll" {@attach scrolls}>
		<table class="plain">
			<thead><tr><th>Name</th><th>Approves</th><th>Since</th><th></th></tr></thead>
			<tbody>
				{#each active as a (a.id)}
					<tr>
						<td><strong>{a.name}</strong></td>
						<td>{a.external ? 'On another computer, with a code' : 'On this computer, with a passphrase'}</td>
						<td class="nowrap" title={f.when(a.createdAt)}>{f.date(a.createdAt)}</td>
						<td class="num">
							<button
								class="btn quiet small"
								type="button"
								onclick={() => {
									who = a;
									revoking = true;
								}}
							>
								Revoke
							</button>
						</td>
					</tr>
				{/each}
			</tbody>
		</table>
	</div>
{:else if approvers.data}
	<p class="muted pad">
		{former.length ? 'Nobody at the moment.' : 'Nobody yet.'} Without an approver, nothing can be changed on real
		switches.
	</p>
{/if}
<div class="foot row wrap">
	<button class="btn small" type="button" onclick={start}><Plus size={14} />Add an approver</button>
	{#if former.length}
		<span class="muted small">
			No longer approvers: {f.and(former.map((a) => a.name))}. What they signed stays valid as evidence.
		</span>
	{/if}
</div>

<Dialog bind:open={adding} title="Add an approver">
	<form
		class="stack wide"
		autocomplete="off"
		onsubmit={(e) => {
			e.preventDefault();
			void add.run();
		}}
	>
		<Field label="Name" hint="Someone other than you: nobody approves their own changes.">
			{#snippet children({ id, described })}<input
					{id}
					class="input"
					required
					maxlength="80"
					aria-describedby={described}
					bind:value={name}
				/>{/snippet}
		</Field>
		<Choice
			bind:value={how}
			label="Where they approve"
			options={[
				{ value: 'here', label: 'On this computer' },
				{ value: 'away', label: 'On their own computer' }
			]}
		/>
		{#if how === 'here'}
			<p class="muted">
				They choose a passphrase now, unseen by you, and type it for each change they approve.
			</p>
			<div class="two">
				<NewPassphrase
					bind:value={passphrase}
					label="Their passphrase"
					hint={(min) => `At least ${min} characters`}
				/>
			</div>
		{:else}
			<p class="muted">
				Their private key never leaves their computer, so nobody here can approve in their name. They make it
				once with this command, and send you the public key it prints:
			</p>
			<pre class="cmd">prism key my-prism-key.json</pre>
			<Field label="Their public key">
				{#snippet children({ id })}<input
						{id}
						class="input mono"
						required
						spellcheck="false"
						bind:value={key}
					/>{/snippet}
			</Field>
		{/if}
		<Problem error={add.error} compact />
		<div><button class="btn primary" type="submit" aria-busy={add.busy}>Add</button></div>
	</form>
</Dialog>
<Confirm
	bind:open={revoking}
	title="Revoke {who?.name}?"
	verb="Revoke"
	work={() => call('approvers.revoke', { id: who!.id })}
>
	<p>
		{who?.name} can no longer approve changes. Plans they approved that have not started need a new approval.
	</p>
</Confirm>

<style>
	strong {
		font-weight: 600;
	}
	.foot {
		padding: 10px 16px;
	}
	.two {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 14px;
	}
	.cmd {
		padding: 8px 10px;
		background: var(--well);
		border-radius: var(--r);
		user-select: all;
	}
</style>
