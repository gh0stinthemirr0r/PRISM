<script lang="ts">
	import type { RuleSummary } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import { live } from '#lib/state/live.svelte.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import State from '#lib/ui/State.svelte';

	/** Rules that fail somewhere and that PRISM knows how to fix. */
	let { rules = $bindable() }: { rules: string[] } = $props();
	const all = live('policy.rules', () => null, 'estate', 'policy', 'settings');
	const parameters = live('policy.parameters', () => null, 'policy', 'settings');
	const list = $derived((all.data ?? []).filter((r) => r.fixable && (r.fail > 0 || rules.includes(r.rule))));
	let filter = $state('');
	const shown = $derived(
		list.filter((r) =>
			`${r.title} ${r.packName} ${r.rule}`.toLowerCase().includes(filter.trim().toLowerCase())
		)
	);
	const missing = (r: RuleSummary) =>
		parameters.data?.filter((p) => !p.value && p.usedBy.includes(r.title)).map((p) => f.value(p.name)) ?? [];
	const toggle = (rule: string) =>
		(rules = rules.includes(rule) ? rules.filter((r) => r !== rule) : [...rules, rule]);
</script>

{#if all.data && !list.length}
	<Empty title="Nothing to fix" detail="No rule fails that PRISM has a fix for." />
{:else}
	<div class="rules">
		<div class="row top-line">
			<input
				class="input"
				type="search"
				placeholder="Filter rules"
				aria-label="Filter rules"
				bind:value={filter}
			/>
			<button
				class="btn quiet small"
				type="button"
				onclick={() => (rules = shown.every((r) => rules.includes(r.rule)) ? [] : shown.map((r) => r.rule))}
			>
				{shown.length && shown.every((r) => rules.includes(r.rule)) ? 'None' : 'All'}
			</button>
		</div>
		<ul>
			{#each shown as r (r.rule)}
				{const needs = $derived(missing(r))}
				<li>
					<label>
						<input type="checkbox" checked={rules.includes(r.rule)} onchange={() => toggle(r.rule)} />
						<span class="grow">
							<State tone={f.TONE.severity[r.severity]} label={r.title} />
							<span class="muted small">{r.packName}</span>
							{#if needs.length && rules.includes(r.rule)}
								<span class="small warn">
									Needs a value: {f.and(needs)}. <a href="/settings#values">Enter it</a>
								</span>
							{/if}
						</span>
						<span class="muted small num nowrap">
							{r.scope === 'port' ? `${f.ports(r.fail)} on ` : ''}{f.switches(r.devices)}
						</span>
					</label>
				</li>
			{/each}
		</ul>
	</div>
{/if}

<style>
	.rules {
		border: 1px solid var(--line);
		border-radius: var(--r);
	}
	.top-line {
		padding: 8px;
		border-bottom: 1px solid var(--line);
	}
	ul {
		max-height: 330px;
		overflow-y: auto;
	}
	label {
		display: flex;
		align-items: center;
		gap: 11px;
		padding: 7px 12px;
		cursor: pointer;
	}
	label:hover {
		background: var(--wash);
	}
	label .grow {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: 0 10px;
	}
	.warn {
		flex-basis: 100%;
	}
</style>
