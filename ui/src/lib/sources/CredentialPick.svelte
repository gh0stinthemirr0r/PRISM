<script lang="ts">
	import { untrack } from 'svelte';
	import { call } from '#lib/api/client.ts';
	import { live } from '#lib/state/live.svelte.ts';
	import Field from '#lib/ui/Field.svelte';

	/** A stored login, or a new one that is entered right here. */
	let {
		stored,
		label,
		hint,
		none,
		enable = false
	}: {
		/** What is chosen when the form opens. */
		stored?: number | null;
		label: string;
		hint?: string;
		/** What it means to choose nothing. Without it, something has to be chosen. */
		none?: string;
		/** Switches may need a second password. */
		enable?: boolean;
	} = $props();

	const credentials = live('credentials.list', () => null, 'credentials');
	let chosen = $state(untrack(() => (stored ? String(stored) : '')));
	let username = $state('');
	let password = $state('');
	let secret = $state('');
	// With nothing stored yet there is nothing to choose from.
	const value = $derived(
		chosen || (none ? '' : credentials.data?.length === 0 ? 'new' : String(credentials.data?.[0]?.id ?? ''))
	);

	/** The credential's number. A new one is stored first. */
	export async function settle(name: string): Promise<number | null> {
		if (value !== 'new') return value ? Number(value) : null;
		const id = await call('credentials.save', {
			id: null,
			name,
			username,
			password,
			enable: secret || null,
			privateKey: null
		});
		chosen = String(id);
		username = password = secret = '';
		return id;
	}
</script>

<Field {label} {hint}>
	{#snippet children({ id, described })}
		<select {id} class="input" aria-describedby={described} bind:value={() => value, (v) => (chosen = v)}>
			{#if none}<option value="">{none}</option>{/if}
			{#each credentials.data ?? [] as c (c.id)}<option value={String(c.id)}>
					{c.name} ({c.username})
				</option>{/each}
			<option value="new">New login</option>
		</select>
	{/snippet}
</Field>
{#if value === 'new'}
	<div class="new">
		<Field label="User name">
			{#snippet children({ id })}<input
					{id}
					class="input"
					required
					autocomplete="off"
					spellcheck="false"
					bind:value={username}
				/>{/snippet}
		</Field>
		<Field label="Password">
			{#snippet children({ id })}<input
					{id}
					class="input"
					type="password"
					required
					autocomplete="new-password"
					bind:value={password}
				/>{/snippet}
		</Field>
		{#if enable}
			<Field label="Enable secret" optional>
				{#snippet children({ id })}<input
						{id}
						class="input"
						type="password"
						autocomplete="new-password"
						bind:value={secret}
					/>{/snippet}
			</Field>
		{/if}
	</div>
{/if}

<style>
	.new {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
		gap: 12px;
		padding-left: 12px;
		border-left: 2px solid var(--line-strong);
	}
</style>
