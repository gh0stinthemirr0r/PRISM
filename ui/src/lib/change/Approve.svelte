<script lang="ts">
	import { call } from '#lib/api/client.ts';
	import type { Plan } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import { action, live } from '#lib/state/live.svelte.ts';
	import Choice from '#lib/ui/Choice.svelte';
	import Code from '#lib/ui/Code.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import Save from '#lib/ui/Save.svelte';

	/** Somebody else says yes, with something only they have. */
	let { open = $bindable(), plan }: { open: boolean; plan: Plan } = $props();
	const approvers = live('approvers.list', () => (open && !plan.lab ? null : undefined), 'approvers');
	const active = $derived(approvers.data?.filter((a) => !a.revokedAt) ?? []);
	const here = $derived(active.filter((a) => !a.external));
	let way = $state<'here' | 'code'>('here');
	let approver = $state(0);
	let passphrase = $state('');
	let code = $state('');

	$effect(() => {
		if (!approvers.data) return;
		if (!here.length) way = 'code';
		approver = here[0]?.id ?? 0;
	});

	const approve = action(async () => {
		if (plan.lab) await call('plans.approveLab', { id: plan.id });
		else if (way === 'here') await call('plans.approve', { id: plan.id, approverId: approver, passphrase });
		else await call('plans.approveCode', { id: plan.id, code: code.trim() });
		passphrase = '';
		code = '';
		open = false;
	});
	const size = $derived(plan.devices.reduce((s, d) => s + d.plan.ports.length, 0));
</script>

<Dialog bind:open title="Approve this change" width={560} onclose={() => (passphrase = '')}>
	<form
		class="stack wide"
		onsubmit={(e) => {
			e.preventDefault();
			void approve.run();
		}}
	>
		<p>
			<strong>{plan.input.title}</strong> on {f.switches(plan.devices.length)}{size
				? ` and ${f.ports(size)}`
				: ''}. Risk:
			{f.RISK[plan.risk.level].toLowerCase()}. The approval covers exactly the commands in this plan and
			nothing else.
		</p>
		{#if plan.lab}
			<p class="muted">Every switch in this plan is simulated, so you may approve it yourself.</p>
		{:else if approvers.data && !active.length}
			<Problem
				error={{
					message: 'Nobody can approve changes yet.',
					hint: 'Real switches only change when somebody other than the author agrees. Add a colleague first.',
					detail: null
				}}
			>
				<a class="btn small" style:margin-top="10px" href="/settings#approvers">Add an approver</a>
			</Problem>
		{:else if approvers.data}
			{#if here.length}
				<Choice
					bind:value={way}
					label="How to approve"
					options={[
						{ value: 'here', label: 'On this computer' },
						{ value: 'code', label: 'On another computer' }
					]}
				/>
			{/if}
			{#if way === 'here'}
				<Field label="Approver">
					{#snippet children({ id })}
						<select {id} class="input" bind:value={approver}>
							{#each here as a (a.id)}<option value={a.id}>{a.name}</option>{/each}
						</select>
					{/snippet}
				</Field>
				<Field label="Approver’s passphrase" hint="The approver enters it, not the person who made the plan.">
					{#snippet children({ id, described })}
						<input
							{id}
							class="input"
							type="password"
							autocomplete="off"
							required
							aria-describedby={described}
							bind:value={passphrase}
						/>
					{/snippet}
				</Field>
			{:else}
				<ol class="steps">
					<li>
						<span>Send this file to the approver.</span>
						<Save kind="evidence" id={plan.id} format="json" label="Save the plan" class="btn small" />
					</li>
					<li>
						<span>They review and sign it with their key:</span>
						<Code text={`prism approve prism-plan-${plan.id}-evidence.json --key key.json`} />
					</li>
					<li>
						<Field label="Paste the code they send back">
							{#snippet children({ id })}
								<textarea {id} class="input mono" rows="3" required spellcheck="false" bind:value={code}
								></textarea>
							{/snippet}
						</Field>
					</li>
				</ol>
			{/if}
		{/if}
		<Problem error={approve.error ?? approvers.error} compact />
		{#if plan.lab || active.length}
			<div><button class="btn primary" type="submit" aria-busy={approve.busy}>Approve</button></div>
		{/if}
	</form>
</Dialog>

<style>
	strong {
		font-weight: 600;
	}
	.steps {
		display: grid;
		gap: 16px;
	}
	.steps li {
		display: grid;
		justify-items: start;
		gap: 7px;
	}
	.steps li > :global(.code),
	.steps li > :global(.field) {
		width: 100%;
	}
</style>
