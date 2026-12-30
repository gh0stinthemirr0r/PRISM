<script lang="ts">
	import Bookmark from '@lucide/svelte/icons/bookmark';
	import X from '@lucide/svelte/icons/x';
	import { call } from '#lib/api/client.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { action, live } from '#lib/state/live.svelte.ts';
	import Dialog from './Dialog.svelte';
	import Field from './Field.svelte';
	import Menu from './Menu.svelte';
	import Problem from './Problem.svelte';

	/** Searches worth coming back to. */
	export interface View {
		query: string;
		sort: string;
		descending: boolean;
	}
	let { page, view, onopen }: { page: string; view: View; onopen: (v: View) => void } = $props();
	const all = live('views.list', () => null, 'views');
	const mine = $derived(all.data?.filter((v) => v.page === page) ?? []);
	let naming = $state(false);
	let name = $state('');
	const save = action(async () => {
		await call('views.save', { id: 0, name, page, body: { ...view } });
		naming = false;
		name = '';
	});
</script>

<Menu label="Saved searches" class="btn icon">
	{#snippet button()}<Bookmark size={15} />{/snippet}
	{#each mine as v (v.id)}
		<div class="saved">
			<button type="button" class="grow clip" onclick={() => onopen(v.body as unknown as View)}>
				{v.name}
			</button>
			<button
				type="button"
				class="btn quiet small icon"
				data-keep
				aria-label="Delete {v.name}"
				onclick={() => call('views.remove', { id: v.id }).catch((e) => app.fail(e))}
			>
				<X size={13} />
			</button>
		</div>
	{:else}
		<p class="muted small">No saved searches yet.</p>
	{/each}
	<hr />
	<button type="button" onclick={() => (naming = true)}>Save this search</button>
</Menu>

<Dialog bind:open={naming} title="Save this search" width={400}>
	<form
		class="stack wide"
		onsubmit={(e) => {
			e.preventDefault();
			void save.run();
		}}
	>
		<Field label="Name" hint={view.query || 'Everything'}>
			{#snippet children({ id, described })}
				<!-- svelte-ignore a11y_autofocus -->
				<input {id} class="input" autofocus required aria-describedby={described} bind:value={name} />
			{/snippet}
		</Field>
		<Problem error={save.error} compact />
		<div><button class="btn primary" type="submit" aria-busy={save.busy}>Save</button></div>
	</form>
</Dialog>

<style>
	.saved {
		display: flex;
		align-items: center;
		border-radius: 3px;
		font-size: 13px;
	}
	.saved:hover {
		background: var(--wash);
	}
	.saved .grow {
		padding: 6px 10px;
	}
	p {
		padding: 6px 10px;
	}
</style>
