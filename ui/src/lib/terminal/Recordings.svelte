<script lang="ts">
	import Trash2 from '@lucide/svelte/icons/trash-2';
	import { call } from '#lib/api/client.ts';
	import type { SessionLog } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import { live } from '#lib/state/live.svelte.ts';
	import Code from '#lib/ui/Code.svelte';
	import Confirm from '#lib/ui/Confirm.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import Save from '#lib/ui/Save.svelte';

	/** Sessions that were recorded, to read again. */
	const logs = live('sessions.list', () => null, 'sessions');
	const settings = live('settings.get', () => null, 'settings');
	let filter = $state('');
	let shown = $state.raw<SessionLog>();
	let reading = $state(false);
	let removing = $state(false);
	const text = live('sessions.get', () => (reading && shown ? { id: shown.id } : undefined));
	const hits = $derived(
		(logs.data ?? []).filter((l) => l.title.toLowerCase().includes(filter.trim().toLowerCase()))
	);
	const minutes = (l: SessionLog) =>
		l.finishedAt ? f.span((Date.parse(l.finishedAt) - Date.parse(l.startedAt)) / 1000) : 'open';
</script>

<div class="head">
	<input
		class="input"
		type="search"
		placeholder="Filter recordings"
		aria-label="Filter recordings"
		bind:value={filter}
	/>
</div>
<div class="list">
	<Problem error={logs.error} compact />
	{#if settings.data && !settings.data.terminal.record}
		<p class="muted small note">Sessions are not recorded. <a href="/settings#terminal">Switch that on</a></p>
	{/if}
	<ul>
		{#each hits as l (l.id)}
			<li>
				<button
					class="use"
					type="button"
					onclick={() => {
						shown = l;
						reading = true;
					}}
				>
					<span class="mono clip">{l.title}</span>
					<span class="muted small clip">{f.when(l.startedAt)}, {minutes(l)}, {f.bytes(l.bytes)}</span>
				</button>
				<button
					class="btn quiet small icon"
					type="button"
					aria-label="Delete the recording of {l.title}"
					onclick={() => {
						shown = l;
						removing = true;
					}}
				>
					<Trash2 size={13} />
				</button>
			</li>
		{:else}
			{#if logs.data?.length}<li class="muted note">No recording matches.</li>{/if}
		{/each}
	</ul>
</div>

<Dialog bind:open={reading} title={shown?.title ?? ''} width={980}>
	{#if shown}
		<div class="stack">
			<div class="row">
				<p class="muted grow">{f.when(shown.startedAt)}, {minutes(shown)}</p>
				<Save kind="session" id={shown.id} format="text" label="Save as a file" />
			</div>
			<Problem error={text.error} compact />
			{#if text.data}<Code text={text.data.text} height="min(62vh, 700px)" />{/if}
		</div>
	{/if}
</Dialog>
<Confirm
	bind:open={removing}
	title="Delete this recording?"
	verb="Delete"
	work={() => call('sessions.remove', { id: shown!.id })}
>
	<p>The recording of {shown?.title} from {shown ? f.when(shown.startedAt) : ''} cannot be brought back.</p>
</Confirm>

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
	li {
		display: flex;
		align-items: center;
		border-radius: var(--r);
	}
	li:hover {
		background: var(--wash);
	}
	li > .btn {
		opacity: 0;
	}
	li:is(:hover, :focus-within) > .btn {
		opacity: 1;
	}
	.use {
		display: grid;
		flex: 1;
		min-width: 0;
		padding: 5px 8px;
		line-height: 1.35;
	}
	.note {
		padding: 6px 8px;
	}
</style>
