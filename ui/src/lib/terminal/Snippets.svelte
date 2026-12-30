<script lang="ts">
	import Pencil from '@lucide/svelte/icons/pencil';
	import Plus from '@lucide/svelte/icons/plus';
	import Star from '@lucide/svelte/icons/star';
	import TriangleAlert from '@lucide/svelte/icons/triangle-alert';
	import { call } from '#lib/api/client.ts';
	import type { Snippet, SnippetInput } from '#lib/api/types.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { action, live } from '#lib/state/live.svelte.ts';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import Groups from './Groups.svelte';
	import { terminals } from './terminals.svelte.ts';

	/** Commands worth keeping. A click types one, without running it. */
	const all = live('snippets.list', () => null, 'snippets');
	let filter = $state('');
	let edited = $state<SnippetInput>();
	let editing = $state(false);

	const groups = $derived.by(() => {
		const words = filter.toLowerCase().split(/\s+/).filter(Boolean);
		const hits = (all.data ?? []).filter((s) => {
			const text = `${s.name} ${s.command} ${s.description} ${s.category}`.toLowerCase();
			return words.every((w) => text.includes(w));
		});
		const out = new Map<string, Snippet[]>();
		const add = (group: string, s: Snippet) => (out.get(group) ?? out.set(group, []).get(group)!).push(s);
		for (const s of hits) if (s.favorite) add('Favorites', s);
		const sorted = hits.toSorted((a, b) => a.category.localeCompare(b.category));
		for (const s of sorted) if (!s.builtin) add(s.category, s);
		for (const s of sorted) if (s.builtin) add(s.category, s);
		return [...out];
	});
	const own = $derived(new Set(all.data?.filter((s) => !s.builtin).map((s) => s.category)));
	const usual = (group: string) => filter.trim() !== '' || group === 'Favorites' || own.has(group);

	const save = action(async (s: SnippetInput) => {
		await call('snippets.save', $state.snapshot(s));
		editing = false;
	});
	const remove = action(async (id: number) => {
		await call('snippets.remove', { id });
		editing = false;
	});

	function edit(s?: Snippet) {
		edited = s
			? {
					id: s.builtin ? null : s.id,
					name: s.name,
					category: s.category,
					command: s.command,
					description: s.description
				}
			: { id: null, name: '', category: 'My commands', command: '', description: '' };
		save.clear();
		editing = true;
	}
</script>

<div class="head row">
	<input
		class="input"
		type="search"
		placeholder="Filter commands"
		aria-label="Filter commands"
		bind:value={filter}
	/>
	<button class="btn icon" type="button" aria-label="New command" title="New command" onclick={() => edit()}>
		<Plus size={16} />
	</button>
</div>
<div class="list">
	<Problem error={all.error} compact />
	<Groups {groups} {usual}>
		{#snippet row(s)}
			<button
				type="button"
				class="use"
				title="{s.command}{s.warning ? `\n${s.warning}` : ''}"
				disabled={!terminals.current?.info || !!terminals.current.ended}
				onclick={() => terminals.offer(terminals.active, s.command)}
			>
				<span class="clip">
					{s.name}{#if s.warning}{' '}<TriangleAlert size={12} class="serious" aria-label={s.warning} />{/if}
				</span>
				<code class="clip muted">{s.command.split('\n')[0]}</code>
			</button>
			<button class="btn quiet small icon" type="button" aria-label="Edit {s.name}" onclick={() => edit(s)}>
				<Pencil size={13} />
			</button>
			<button
				class="btn quiet small icon"
				type="button"
				aria-label="Favorite {s.name}"
				aria-pressed={s.favorite}
				onclick={() => call('snippets.favor', { id: s.id, favorite: !s.favorite }).catch((e) => app.fail(e))}
			>
				<Star size={13} fill={s.favorite ? 'currentColor' : 'none'} />
			</button>
		{/snippet}
		{#snippet empty()}{all.data ? 'No command matches.' : ''}{/snippet}
	</Groups>
</div>

<Dialog bind:open={editing} title={edited?.id ? 'Change command' : 'New command'}>
	{#if edited}
		{const s = $derived(edited)}
		<form
			class="stack wide"
			onsubmit={(e) => {
				e.preventDefault();
				void save.run(s);
			}}
		>
			<Field label="Name">
				{#snippet children({ id })}<input {id} class="input" bind:value={s.name} required />{/snippet}
			</Field>
			<Field label="Commands" hint="Several lines are pasted one after the other. PRISM asks first.">
				{#snippet children({ id, described })}
					<textarea
						{id}
						class="input mono"
						rows="4"
						spellcheck="false"
						aria-describedby={described}
						bind:value={s.command}
						required></textarea>
				{/snippet}
			</Field>
			<Field label="Category">
				{#snippet children({ id })}<input {id} class="input" bind:value={s.category} required />{/snippet}
			</Field>
			<Field label="What it is for" optional>
				{#snippet children({ id })}<input {id} class="input" bind:value={s.description} />{/snippet}
			</Field>
			<Problem error={save.error ?? remove.error} compact />
			<div class="row">
				<button class="btn primary" type="submit" aria-busy={save.busy}>Save</button>
				{#if s.id}
					<button class="btn quiet" type="button" onclick={() => s.id && remove.run(s.id)}>Delete</button>
				{/if}
			</div>
		</form>
	{/if}
</Dialog>

<style>
	.head {
		padding: 10px;
	}
	.list {
		flex: 1;
		min-height: 0;
		padding: 0 6px 12px;
		overflow-y: auto;
	}
	.use {
		display: grid;
		flex: 1;
		min-width: 0;
		padding: 5px 8px;
		line-height: 1.35;
	}
	.use:disabled {
		opacity: 0.7;
	}
	.use code {
		font-size: 12px;
	}
</style>
