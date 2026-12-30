<script lang="ts">
	import { call } from '#lib/api/client.ts';
	import type { AlgorithmChoice, Device, DeviceInput } from '#lib/api/types.ts';
	import { action, live } from '#lib/state/live.svelte.ts';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Problem from '#lib/ui/Problem.svelte';

	/** Add a switch by hand, or say things about it that nothing else knows. */
	let {
		open = $bindable(),
		device,
		onsaved
	}: { open: boolean; device?: Device; onsaved?: (id: number) => void } = $props();

	let form = $state({
		hostname: '',
		address: '',
		site: '',
		role: '',
		tags: '',
		notes: '',
		connect: '',
		credentialId: 0,
		algorithms: 'default' as AlgorithmChoice
	});
	const credentials = live('credentials.list', () => (open ? null : undefined), 'credentials');

	$effect(() => {
		if (!open) return;
		save.clear();
		form = {
			hostname: device?.hostname ?? '',
			address: device?.address ?? '',
			site: device?.site ?? '',
			role: device?.role ?? '',
			tags: device?.tags.join(', ') ?? '',
			notes: device?.notes ?? '',
			connect: device?.connectHost
				? `${device.connectHost}${device.connectPort ? `:${device.connectPort}` : ''}`
				: '',
			credentialId: device?.credentialId ?? 0,
			algorithms: device?.algorithms ?? 'default'
		};
	});

	const save = action(async () => {
		const input: DeviceInput = {
			id: device?.id ?? null,
			hostname: form.hostname,
			address: form.address,
			site: form.site,
			role: form.role,
			tags: form.tags
				.split(',')
				.map((t) => t.trim())
				.filter(Boolean),
			notes: form.notes,
			connect: form.connect,
			credentialId: form.credentialId,
			algorithms: form.algorithms
		};
		const id = await call('devices.save', input);
		open = false;
		onsaved?.(id);
	});
</script>

<Dialog bind:open title={device ? `Change ${device.hostname}` : 'Add a switch'} width={560}>
	<form
		class="stack wide"
		onsubmit={(e) => {
			e.preventDefault();
			void save.run();
		}}
	>
		<div class="two">
			<Field label="Address" hint="IP address or DNS name for SSH">
				{#snippet children({ id, described })}
					<input
						{id}
						class="input"
						required
						disabled={device?.lab}
						spellcheck="false"
						aria-describedby={described}
						bind:value={form.address}
					/>
				{/snippet}
			</Field>
			<Field label="Hostname" optional hint="Read from the switch if left empty">
				{#snippet children({ id, described })}
					<input
						{id}
						class="input"
						spellcheck="false"
						aria-describedby={described}
						bind:value={form.hostname}
					/>
				{/snippet}
			</Field>
			<Field label="Site" optional>
				{#snippet children({ id })}<input {id} class="input" bind:value={form.site} />{/snippet}
			</Field>
			<Field label="Role" optional>
				{#snippet children({ id })}<input {id} class="input" list="{id}-roles" bind:value={form.role} />
					<datalist id="{id}-roles">
						<option value="ACCESS"></option><option value="DISTRIBUTION"></option><option value="CORE"
						></option>
					</datalist>
				{/snippet}
			</Field>
		</div>
		<Field label="Credential" hint="Used to log in over SSH.">
			{#snippet children({ id, described })}
				<select {id} class="input" aria-describedby={described} bind:value={form.credentialId}>
					<option value={0}>The one of its source</option>
					{#each credentials.data ?? [] as c (c.id)}<option value={c.id}>
							{c.name} ({c.username})
						</option>{/each}
				</select>
			{/snippet}
		</Field>
		<details>
			<summary class="muted">More</summary>
			<div class="stack wide">
				<Field label="Tags" optional hint="Separated by commas. Searches find them with tag:name">
					{#snippet children({ id, described })}<input
							{id}
							class="input"
							aria-describedby={described}
							bind:value={form.tags}
						/>{/snippet}
				</Field>
				<Field label="Notes" optional>
					{#snippet children({ id })}<textarea {id} class="input" rows="3" bind:value={form.notes}
						></textarea>{/snippet}
				</Field>
				<Field
					label="Connect to another address"
					optional
					hint="For a jump host or a forwarded port, such as 10.0.0.5:2222"
				>
					{#snippet children({ id, described })}
						<input
							{id}
							class="input"
							disabled={device?.lab}
							spellcheck="false"
							aria-describedby={described}
							bind:value={form.connect}
						/>
					{/snippet}
				</Field>
				<Field label="SSH algorithms" hint="Old software may only offer outdated ones.">
					{#snippet children({ id, described })}
						<select {id} class="input" aria-describedby={described} bind:value={form.algorithms}>
							<option value="default">As in the settings</option>
							<option value="modern">Modern only</option>
							<option value="compatible">Modern, then older ones</option>
							<option value="legacy">Allow outdated ones</option>
						</select>
					{/snippet}
				</Field>
			</div>
		</details>
		<Problem error={save.error} compact />
		<div>
			<button class="btn primary" type="submit" aria-busy={save.busy}>{device ? 'Save' : 'Add'}</button>
		</div>
	</form>
</Dialog>

<style>
	.two {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 14px 12px;
	}
	details .stack {
		margin-top: 12px;
	}
	summary {
		cursor: pointer;
	}
</style>
