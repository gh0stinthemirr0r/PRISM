<script lang="ts">
	import { call } from '#lib/api/client.ts';
	import type { Source } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { action, live } from '#lib/state/live.svelte.ts';
	import Check from '#lib/ui/Check.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import { scrolls } from '#lib/ui/scrolls.ts';
	import CredentialPick from './CredentialPick.svelte';

	/** Switches from a list: typed, pasted or from a file. What it would add is shown first. */
	let { open = $bindable(), lists }: { open: boolean; lists: Source[] } = $props();
	let text = $state('');
	/** The text as it was a moment ago, so not every keystroke is a question. */
	let settled = $state('');
	let target = $state(0);
	let name = $state('');
	let read = $state(true);
	let dragging = $state(false);
	let pick = $state<ReturnType<typeof CredentialPick>>();

	$effect(() => {
		if (!open) return;
		save.clear();
		text = settled = name = '';
		read = true;
		target = 0;
	});
	$effect(() => {
		const now = text;
		const wait = setTimeout(() => (settled = now), 200);
		return () => clearTimeout(wait);
	});

	const list = $derived(lists.find((l) => l.id === target) ?? (target === -1 ? undefined : lists[0]));
	const preview = live('devices.readList', () =>
		open && settled.trim() ? { text: settled, sourceId: list?.id ?? null } : undefined
	);
	const added = $derived(preview.data?.added ?? 0);
	const updated = $derived(preview.data?.updated ?? 0);
	const verb = $derived(
		added && updated
			? `Add ${f.n(added)}, update ${f.n(updated)}`
			: updated
				? `Update ${f.switches(updated)}`
				: added
					? `Add ${f.switches(added)}`
					: 'Add'
	);

	const save = action(async () => {
		const title = list?.name ?? (name.trim() || 'My switches');
		const cliCredential = await pick!.settle(title);
		let sourceId = list?.id;
		if (!list || list.cliCredential !== cliCredential)
			sourceId = await call('sources.save', {
				id: list?.id ?? null,
				name: title,
				kind: 'manual',
				url: '',
				tls: { kind: 'system' },
				apiCredential: null,
				cliCredential
			});
		const report = await call('devices.import', { text, sourceId: sourceId ?? null });
		open = false;
		const what = [
			report.added && `added ${f.switches(report.added)}`,
			report.updated && `updated ${f.switches(report.updated)}`
		]
			.filter(Boolean)
			.join(' and ');
		if (read) {
			const job = await call('devices.collect', { query: `source:"${title}"` });
			app.toast({
				tone: 'good',
				title: `PRISM ${what} and reads them now`,
				action: { label: 'Follow it', href: `/activity?job=${job.id}` }
			});
		} else app.toast({ tone: 'good', title: `PRISM ${what}` });
	});
	async function take(file: File | undefined) {
		if (file) text = await file.text();
	}
</script>

<Dialog bind:open title="Add switches" width={640}>
	<form
		class="stack wide"
		autocomplete="off"
		onsubmit={(e) => {
			e.preventDefault();
			void save.run();
		}}
	>
		<Field
			label="Addresses"
			hint="One switch per line: an address, or a name and an address. A CSV file with headings can also have site, role, tags and port."
		>
			{#snippet children({ id, described })}
				<textarea
					{id}
					class={['input mono', { dragging }]}
					rows="6"
					required
					spellcheck="false"
					aria-describedby={described}
					placeholder={'10.20.0.11\nHQ-ASW01 10.20.0.12'}
					bind:value={text}
					ondragover={(e) => {
						e.preventDefault();
						dragging = true;
					}}
					ondragleave={() => (dragging = false)}
					ondrop={(e) => {
						e.preventDefault();
						dragging = false;
						void take(e.dataTransfer?.files[0]);
					}}></textarea>
			{/snippet}
		</Field>
		<div>
			<label class="btn small">
				Choose a file<input
					class="sr"
					type="file"
					accept=".csv,.txt,.tsv"
					onchange={(e) => take(e.currentTarget.files?.[0])}
				/>
			</label>
		</div>

		<Problem error={preview.error} compact />
		{#if preview.data}
			{const p = $derived(preview.data)}
			<div class="preview">
				<p>
					{p.added ? `${f.switches(p.added)} to add` : 'Nothing new'}{p.updated
						? `, ${f.n(p.updated)} known already and will be updated`
						: ''}{p.skipped.length ? `, ${f.plural(p.skipped.length, 'line')} skipped` : ''}{p.taken.length
						? `, ${f.n(p.taken.length)} left out`
						: ''}
				</p>
				{#if p.skipped.length}<pre class="small critical">{p.skipped.slice(0, 5).join('\n')}{p.skipped
							.length > 5
							? `\nand ${p.skipped.length - 5} more`
							: ''}</pre>{/if}
				{#if p.taken.length}<pre class="small muted">{p.taken.slice(0, 5).join('\n')}{p.taken.length > 5
							? `\nand ${p.taken.length - 5} more`
							: ''}</pre>{/if}
				{#if p.rows.length}
					<div class="scroll" {@attach scrolls}>
						<table class="plain small">
							<thead><tr><th>Name</th><th>Address</th><th>Site</th><th>Role</th></tr></thead>
							<tbody>
								{#each p.rows as r (`${r.address} ${r.port}`)}
									<tr>
										<td class="mono">
											{#if r.hostname === r.address}<span class="faint">
													learned when it is read
												</span>{:else}{r.hostname}{/if}
										</td>
										<td class="mono">{r.address}{r.port ? `:${r.port}` : ''}</td>
										<td>
											{#if r.site}{r.site}{:else}<span class="faint">from its name</span>{/if}
										</td>
										<td>{r.role}</td>
									</tr>
								{/each}
							</tbody>
						</table>
					</div>
				{/if}
			</div>
		{/if}

		{#if lists.length}
			<Field label="Add them to">
				{#snippet children({ id })}
					<select
						{id}
						class="input"
						bind:value={() => (target === -1 ? -1 : (list?.id ?? -1)), (v) => (target = v)}
					>
						{#each lists as l (l.id)}<option value={l.id}>{l.name}</option>{/each}
						<option value={-1}>New list</option>
					</select>
				{/snippet}
			</Field>
		{/if}
		{#if !list}
			<Field label="Name of the list" optional hint="Switches of one list share a login.">
				{#snippet children({ id, described })}<input
						{id}
						class="input"
						maxlength="80"
						aria-describedby={described}
						placeholder="My switches"
						bind:value={name}
					/>{/snippet}
			</Field>
		{/if}
		{#key list?.id}
			<CredentialPick bind:this={pick} stored={list?.cliCredential} label="Login for these switches" enable />
		{/key}
		<Check bind:checked={read} label="Read them right away" />
		<Problem error={save.error} compact />
	</form>
	{#snippet footer()}
		<button class="btn quiet" type="button" onclick={() => (open = false)}>Cancel</button>
		<button
			class="btn primary"
			type="button"
			aria-busy={save.busy}
			disabled={!added && !updated}
			onclick={(e) =>
				(e.currentTarget.closest('dialog')?.querySelector('form') as HTMLFormElement | null)?.requestSubmit()}
		>
			{verb}
		</button>
	{/snippet}
</Dialog>

<style>
	.dragging {
		border-color: var(--focus);
	}
	.preview {
		display: grid;
		gap: 6px;
	}
	.preview .scroll {
		max-height: 190px;
		overflow: auto;
		border: 1px solid var(--line);
		border-radius: var(--r);
	}
	pre {
		white-space: pre-wrap;
	}
</style>
