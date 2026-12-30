<script lang="ts">
	import Copy from '@lucide/svelte/icons/copy';
	import Plus from '@lucide/svelte/icons/plus';
	import Trash2 from '@lucide/svelte/icons/trash-2';
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { call } from '#lib/api/client.ts';
	import type { Pack, Rule } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import { newPack, newRule, target, unique } from '#lib/policy/check.ts';
	import RuleEdit from '#lib/policy/RuleEdit.svelte';
	import { app } from '#lib/state/app.svelte.ts';
	import { action, live } from '#lib/state/live.svelte.ts';
	import Check from '#lib/ui/Check.svelte';
	import Confirm from '#lib/ui/Confirm.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Head from '#lib/ui/Head.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import Save from '#lib/ui/Save.svelte';
	import State from '#lib/ui/State.svelte';
	import Unsaved from '#lib/ui/Unsaved.svelte';

	const id = $derived(page.params.id ?? '');
	const from = $derived(page.url.searchParams.get('from'));
	const packs = live('policy.packs', () => null, 'policy');
	const stored = $derived(packs.data?.find((p) => p.id === id));

	/** What is being edited. Built-in packs are only shown. */
	let draft = $state.raw<Pack>();
	let saved = $state('');
	let at = $state(0);
	const dirty = $derived(draft !== undefined && !draft.builtin && JSON.stringify(draft) !== saved);
	const rule = $derived(draft?.rules[at]);

	$effect(() => {
		const all = packs.data;
		if (!all) return;
		untrack(() => {
			// Somebody is in the middle of something, so what is on screen stays.
			if (dirty && draft && (draft.id === id || id === 'new')) return;
			if (id === 'new') {
				const source = all.flatMap((p) => p.rules).find((r) => r.id === from);
				draft = {
					...newPack(),
					rules: [source ? { ...source, id: '', title: `${source.title} (ours)`, enabled: true } : newRule()]
				};
				saved = source ? '' : JSON.stringify(draft);
			} else {
				draft = all.find((p) => p.id === id);
				saved = JSON.stringify(draft);
			}
			at = Math.min(at, Math.max(0, (draft?.rules.length ?? 1) - 1));
		});
	});

	const change = (part: Partial<Pack>) => draft && (draft = { ...draft, ...part });
	const changeRule = (r: Rule) => draft && change({ rules: draft.rules.with(at, r) });
	function add(r: Rule = newRule()) {
		if (!draft) return;
		change({ rules: [...draft.rules, r] });
		at = draft.rules.length - 1;
	}
	function remove(i: number) {
		if (!draft) return;
		change({ rules: draft.rules.toSpliced(i, 1) });
		at = Math.max(0, Math.min(at, draft.rules.length - 1));
	}

	const save = action(async () => {
		if (!draft) return;
		const others = (packs.data ?? []).filter((p) => p.id !== draft?.id);
		// Exceptions and findings refer to identifiers, so a rule keeps its own when its title changes.
		const taken = new Set(
			[...others.flatMap((p) => p.rules), ...draft.rules].map((r) => r.id).filter(Boolean)
		);
		const rules = draft.rules.map((r) => {
			const ruleId = r.id || unique(r.title, taken, 'rule');
			taken.add(ruleId);
			return {
				...r,
				id: ruleId,
				fix: r.fix.filter((l) => l.trim()),
				references: r.references.map((x) => x.trim()).filter(Boolean)
			};
		});
		const pack = {
			...draft,
			rules,
			id: draft.id || unique(draft.name, ['new', ...others.map((p) => p.id)], 'pack')
		};
		await call('policy.savePack', pack);
		draft = pack;
		saved = JSON.stringify(pack);
		app.toast({
			tone: 'good',
			title: `Saved ${pack.name}`,
			detail: `${f.plural(rules.length, 'rule')}. Every switch was judged again.`
		});
		if (id !== pack.id) await goto(`/compliance/packs/${encodeURIComponent(pack.id)}`, { replace: true });
	});
	async function enable(r: Rule, enabled: boolean) {
		try {
			await call('policy.changeRule', { rule: r.id, enabled });
		} catch (e) {
			app.fail(e);
		}
	}

	let removing = $state(false);
</script>

<div class="page">
	{#if packs.data && id !== 'new' && !stored}
		<Problem
			error={{ message: 'There is no such policy pack.', hint: 'It may have been deleted.', detail: null }}
		>
			<a class="btn small" style:margin-top="10px" href="/compliance?tab=packs">All packs</a>
		</Problem>
	{:else if draft?.builtin}
		<Head title={draft.name} note={draft.description}>
			<Save kind="pack" format="json" query={id} label="Save as a file" />
		</Head>
		<p class="muted small">
			This pack comes with PRISM and is updated with it. Turn off what does not fit, or copy a rule into a
			pack of your own.
		</p>
		<section class="panel">
			<table class="plain">
				<thead><tr><th>Rule</th><th>Checked on</th><th></th><th></th></tr></thead>
				<tbody>
					{#each draft.rules as r (r.id)}
						<tr class={{ off: !r.enabled }}>
							<td>
								<a href="/compliance?rule={encodeURIComponent(r.id)}">
									<State tone={f.TONE.severity[r.severity]} label={r.title} />
								</a>
								<span class="muted small line">{r.rationale}</span>
							</td>
							<td>
								{target(r)}
								{#if r.os.length}
									<span class="muted small under">{f.and(r.os.map((o) => f.OS[o]))} only</span>
								{/if}
							</td>
							<td class="nowrap">
								<Check checked={r.enabled} label="In use" onchange={(on) => enable(r, on)} />
							</td>
							<td class="num">
								<a class="btn quiet small" href="/compliance/packs/new?from={encodeURIComponent(r.id)}">
									<Copy size={14} />Copy
								</a>
							</td>
						</tr>
					{/each}
				</tbody>
			</table>
		</section>
	{:else if draft}
		<Head title={id === 'new' ? 'New policy pack' : draft.name}>
			{#if id !== 'new'}
				<button class="btn quiet" type="button" onclick={() => (removing = true)}>Delete</button>
				{#if !dirty}<Save kind="pack" format="json" query={id} label="Save as a file" />{/if}
			{/if}
			<button
				class="btn primary"
				type="button"
				aria-busy={save.busy}
				disabled={!dirty}
				onclick={() => save.run()}
			>
				Save
			</button>
		</Head>
		<Problem error={save.error} />
		<div class="about">
			<Field label="Name">
				{#snippet children({ id: field })}
					<input
						id={field}
						class="input"
						maxlength="80"
						placeholder="Branch standard"
						value={draft?.name}
						oninput={(e) => change({ name: e.currentTarget.value })}
					/>
				{/snippet}
			</Field>
			<Field label="Description" optional>
				{#snippet children({ id: field })}
					<input
						id={field}
						class="input"
						maxlength="300"
						value={draft?.description}
						oninput={(e) => change({ description: e.currentTarget.value })}
					/>
				{/snippet}
			</Field>
			<Field label="Version">
				{#snippet children({ id: field })}
					<input
						id={field}
						class="input"
						maxlength="20"
						value={draft?.version}
						oninput={(e) => change({ version: e.currentTarget.value })}
					/>
				{/snippet}
			</Field>
		</div>
		<div class="columns">
			<section class="panel" aria-label="Rules">
				<ul class="rules">
					{#each draft.rules as r, i (i)}
						<li class={{ on: i === at }}>
							<button
								class="grow"
								type="button"
								aria-current={i === at ? 'true' : undefined}
								onclick={() => (at = i)}
							>
								<State tone={f.TONE.severity[r.severity]} label={r.title || 'Untitled rule'} />
							</button>
							<button
								class="btn quiet small icon"
								type="button"
								aria-label="Copy {r.title}"
								title="Copy"
								onclick={() => add({ ...r, id: '', title: `${r.title} (copy)` })}
							>
								<Copy size={14} />
							</button>
							<button
								class="btn quiet small icon"
								type="button"
								aria-label="Delete {r.title}"
								title="Delete"
								onclick={() => remove(i)}
							>
								<Trash2 size={14} />
							</button>
						</li>
					{/each}
				</ul>
				<div class="more">
					<button class="btn small" type="button" onclick={() => add()}><Plus size={14} />Add a rule</button>
				</div>
			</section>
			{#if rule}
				{#key at}<section class="panel pad"><RuleEdit {rule} onchange={changeRule} /></section>{/key}
			{:else}
				<p class="muted pad">Add a rule to begin.</p>
			{/if}
		</div>
	{/if}
</div>

<Confirm
	bind:open={removing}
	title="Delete {draft?.name}?"
	verb="Delete"
	work={async () => {
		await call('policy.removePack', { id });
		saved = JSON.stringify(draft);
		await goto('/compliance?tab=packs');
	}}
>
	<p>
		Its rules are no longer checked, and their findings disappear. Save it as a file first if you may want it
		back.
	</p>
</Confirm>
<Unsaved {dirty} discard={() => (saved = JSON.stringify(draft))}>
	<p>Your changes to this pack will be lost.</p>
</Unsaved>

<style>
	.about {
		display: grid;
		grid-template-columns: minmax(200px, 1fr) minmax(200px, 2fr) 120px;
		gap: 16px;
	}
	.columns {
		display: grid;
		grid-template-columns: minmax(240px, 320px) minmax(0, 1fr);
		align-items: start;
		gap: 16px;
	}
	.rules li {
		display: flex;
		align-items: center;
		padding-right: 6px;
		border-bottom: 1px solid var(--line);
	}
	.rules li:hover {
		background: var(--wash);
	}
	.rules li.on {
		background: var(--press);
	}
	.rules li > button:first-child {
		padding: 9px 6px 9px 14px;
	}
	.rules :global(.state) {
		white-space: normal;
		align-items: baseline;
	}
	.more {
		padding: 10px 14px;
	}
	.line {
		display: block;
		padding-left: 16px;
	}
	.under {
		display: block;
	}
	.off td:first-child {
		opacity: 0.6;
	}
	td a {
		text-decoration: none;
	}
	@media (max-width: 1000px) {
		.columns,
		.about {
			grid-template-columns: minmax(0, 1fr);
		}
	}
</style>
