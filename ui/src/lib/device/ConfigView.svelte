<script lang="ts">
	import { page } from '$app/state';
	import { call, writeClipboard } from '#lib/api/client.ts';
	import { planner } from '#lib/change/draft.svelte.ts';
	import * as f from '#lib/format.ts';
	import { setParams } from '#lib/links.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { live } from '#lib/state/live.svelte.ts';
	import Choice from '#lib/ui/Choice.svelte';
	import Diff from '#lib/ui/Diff.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import Save from '#lib/ui/Save.svelte';
	import { scrolls } from '#lib/ui/scrolls.ts';

	/** Every configuration a switch has had since PRISM knows it, and what changed between them. */
	let { deviceId }: { deviceId: number } = $props();

	const versions = live('configs.versions', () => ({ id: deviceId }), 'estate');
	const wanted = $derived(Number(page.url.searchParams.get('version')) || 0);
	const at = $derived(versions.data?.find((v) => v.id === wanted) ?? versions.data?.[0]);
	const before = $derived.by(() => {
		const i = versions.data?.findIndex((v) => v.id === at?.id) ?? -1;
		return i >= 0 ? versions.data?.[i + 1] : undefined;
	});
	const seen = $derived(f.moments((versions.data ?? []).map((v) => v.firstSeen)));
	let mode = $state<'changes' | 'text'>(page.url.searchParams.get('version') ? 'changes' : 'text');
	let against = $state(0);
	const from = $derived(against || (before?.id ?? 0));

	const text = live('configs.text', () => (at && mode === 'text' ? { id: at.id } : undefined));
	const diff = live('configs.diff', () =>
		at && mode === 'changes' && from && from !== at.id ? { from, to: at.id } : undefined
	);
	let filter = $state('');

	/** A line is shown with the section it belongs to, or it would mean nothing. */
	const lines = $derived.by(() => {
		const all = (text.data ?? '').split('\n');
		const words = filter.trim().toLowerCase();
		if (!words) return all.map((line, i) => ({ i, line, hit: false }));
		const keep = new Set<number>();
		const parents: { i: number; depth: number }[] = [];
		all.forEach((line, i) => {
			const depth = line.length - line.trimStart().length;
			while (parents.length && parents.at(-1)!.depth >= depth) parents.pop();
			if (line.toLowerCase().includes(words)) {
				keep.add(i);
				for (const p of parents) keep.add(p.i);
			}
			parents.push({ i, depth });
		});
		return [...keep]
			.sort((a, b) => a - b)
			.map((i) => ({ i, line: all[i]!, hit: all[i]!.toLowerCase().includes(words) }));
	});

	async function copy() {
		await writeClipboard(text.data ?? '');
		app.toast({
			tone: 'good',
			title: 'The configuration is in the clipboard',
			detail: 'Secrets are left out.'
		});
	}
	async function read() {
		try {
			await call('devices.collect', { ids: [deviceId] });
		} catch (e) {
			app.fail(e);
		}
	}
</script>

{#if versions.data?.length === 0}
	<Empty
		title="No configuration yet"
		detail="PRISM keeps a copy each time it reads the switch and finds something new."
	>
		<button class="btn" type="button" onclick={read}>Read it now</button>
	</Empty>
{:else if at}
	<div class="split">
		<nav aria-label="Versions">
			<ol>
				{#each versions.data ?? [] as v, i (v.id)}
					<li>
						<button
							type="button"
							aria-current={v.id === at.id ? 'true' : undefined}
							onclick={() => setParams({ version: String(v.id) })}
						>
							<span>{i === 0 ? 'Now' : seen[i]}</span>
							<span class="small muted">
								{#if i === 0}since {seen[i]}{/if}
								{#if v.added || v.removed}<span class="num nowrap">
										<span class="good">+{v.added}</span> <span class="critical">−{v.removed}</span>
									</span>{/if}
								{#if v.plan}by plan {v.plan}{/if}
							</span>
						</button>
					</li>
				{/each}
			</ol>
		</nav>
		<div class="stack">
			<div class="row wrap">
				<Choice
					bind:value={mode}
					label="What to show"
					options={[
						{ value: 'text', label: 'Configuration' },
						{ value: 'changes', label: 'What changed' }
					]}
				/>
				{#if mode === 'changes'}
					<label class="row small muted">
						compared with
						<select class="input" bind:value={against}>
							<option value={0}>the version before</option>
							{#each versions.data ?? [] as v, i (v.id)}{#if v.id !== at.id}<option value={v.id}>
										{i === 0 ? 'now' : seen[i]}
									</option>{/if}{/each}
						</select>
					</label>
				{:else}
					<input
						class="input filter"
						type="search"
						data-filter
						placeholder="Filter lines"
						aria-label="Filter lines"
						bind:value={filter}
					/>
				{/if}
				<span class="grow"></span>
				{#if at.id !== versions.data?.[0]?.id}
					<button
						class="btn"
						type="button"
						onclick={() =>
							planner.start('restore', {
								devices: [deviceId],
								version: at.id,
								title: `Restore ${seen[versions.data?.indexOf(at) ?? 0]}`
							})}
					>
						Go back to this
					</button>
				{/if}
				<button class="btn" type="button" onclick={copy} disabled={mode !== 'text' || !text.data}>
					Copy
				</button>
				<Save kind="config" id={at.id} />
			</div>
			<Problem error={text.error ?? diff.error} />
			{#if mode === 'text'}
				<div class="text mono" {@attach scrolls}>
					{#each lines as l (l.i)}<div class={{ hit: l.hit }}>
							<span class="no" aria-hidden="true">{l.i + 1}</span>{l.line}
						</div>{:else}<p class="muted">No line contains “{filter}”.</p>{/each}
				</div>
			{:else if !from}
				<p class="muted">
					This is the first configuration PRISM has seen, so there is nothing to compare it with.
				</p>
			{:else if diff.data}
				<Diff diff={diff.data} height="calc(100vh - 330px)" />
			{/if}
		</div>
	</div>
{/if}

<style>
	.split {
		display: grid;
		grid-template-columns: 190px minmax(0, 1fr);
		gap: 18px;
	}
	nav {
		max-height: calc(100vh - 280px);
		overflow-y: auto;
	}
	nav button {
		display: grid;
		width: 100%;
		padding: 6px 10px;
		border-radius: var(--r);
		font-size: 13px;
	}
	nav button:hover {
		background: var(--wash);
	}
	nav [aria-current] {
		background: var(--press);
	}
	.filter {
		width: 200px;
	}
	select.input {
		width: 190px;
	}
	.text {
		max-height: calc(100vh - 320px);
		min-height: 240px;
		padding: 8px 0;
		overflow: auto;
		border-radius: var(--r);
		background: var(--well);
		font-size: 12.5px;
		line-height: 1.6;
	}
	.text > div {
		padding-right: 14px;
		white-space: pre;
		content-visibility: auto;
		contain-intrinsic-height: 20px;
	}
	.text .hit {
		background: color-mix(in srgb, var(--warn) 18%, transparent);
	}
	.text p {
		padding: 6px 16px;
		font-family: var(--sans);
	}
	.no {
		display: inline-block;
		width: 46px;
		padding-right: 14px;
		text-align: right;
		color: var(--faint);
		user-select: none;
	}
</style>
