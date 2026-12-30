<script lang="ts">
	import { call } from '#lib/api/client.ts';
	import type { Credential } from '#lib/api/types.ts';
	import { action } from '#lib/state/live.svelte.ts';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Problem from '#lib/ui/Problem.svelte';

	/** A login. Its secrets go in and never come out again. */
	let { open = $bindable(), credential }: { open: boolean; credential?: Credential } = $props();
	let form = $state({ name: '', username: '', password: '', enable: '', key: '' });
	let dropEnable = $state(false);

	$effect(() => {
		if (!open) return;
		save.clear();
		dropEnable = false;
		form = {
			name: credential?.name ?? '',
			username: credential?.username ?? '',
			password: '',
			enable: '',
			key: ''
		};
	});

	const save = action(async () => {
		await call('credentials.save', {
			id: credential?.id ?? null,
			name: form.name.trim() || form.username,
			username: form.username,
			// Left empty, a secret stays what it is.
			password: form.password || null,
			enable: dropEnable ? '' : form.enable || null,
			privateKey: form.key.trim() ? form.key : null
		});
		open = false;
	});
	async function file(e: Event & { currentTarget: HTMLInputElement }) {
		const chosen = e.currentTarget.files?.[0];
		if (chosen) form.key = await chosen.text();
	}
	const kept = $derived(credential ? 'Unchanged' : undefined);
</script>

<Dialog bind:open title={credential ? `Change ${credential.name}` : 'New credential'}>
	<form
		class="stack wide"
		autocomplete="off"
		onsubmit={(e) => {
			e.preventDefault();
			void save.run();
		}}
	>
		<div class="two">
			<Field label="User name">
				{#snippet children({ id })}<input
						{id}
						class="input"
						required
						spellcheck="false"
						autocomplete="off"
						bind:value={form.username}
					/>{/snippet}
			</Field>
			<Field label="Name" optional hint="What you call it in PRISM">
				{#snippet children({ id, described })}
					<input
						{id}
						class="input"
						maxlength="80"
						aria-describedby={described}
						placeholder={form.username}
						bind:value={form.name}
					/>
				{/snippet}
			</Field>
			<Field
				label={credential?.usesKey || form.key ? 'Passphrase of the key' : 'Password'}
				optional={credential?.usesKey || !!form.key}
			>
				{#snippet children({ id })}
					<input
						{id}
						class="input"
						type="password"
						autocomplete="new-password"
						placeholder={kept}
						bind:value={form.password}
					/>
				{/snippet}
			</Field>
			<Field label="Enable secret" optional>
				{#snippet children({ id })}
					<input
						{id}
						class="input"
						type="password"
						autocomplete="new-password"
						disabled={dropEnable}
						placeholder={credential?.hasEnable ? 'Unchanged' : undefined}
						bind:value={form.enable}
					/>
				{/snippet}
			</Field>
		</div>
		{#if credential?.hasEnable}
			<label class="row small">
				<input type="checkbox" bind:checked={dropEnable} />Remove the stored enable secret
			</label>
		{/if}
		<details open={!!form.key}>
			<summary class="muted">
				{credential?.usesKey ? 'Replace the private key' : 'Log in with a private key'}
			</summary>
			<div class="stack">
				<Field label="Private key" hint="OpenSSH or PEM. It is encrypted before it is stored.">
					{#snippet children({ id, described })}
						<textarea
							{id}
							class="input mono"
							rows="4"
							spellcheck="false"
							aria-describedby={described}
							placeholder="-----BEGIN OPENSSH PRIVATE KEY-----"
							bind:value={form.key}></textarea>
					{/snippet}
				</Field>
				<label class="btn small file">Choose a file<input class="sr" type="file" onchange={file} /></label>
			</div>
		</details>
		<Problem error={save.error} compact />
		<div><button class="btn primary" type="submit" aria-busy={save.busy}>Save</button></div>
	</form>
</Dialog>

<style>
	.two {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 14px;
	}
	summary {
		margin-bottom: 8px;
		cursor: pointer;
	}
	.file {
		justify-self: start;
	}
</style>
