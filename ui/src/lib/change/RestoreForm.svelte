<script lang="ts">
	import type { DeviceRow } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import { live } from '#lib/state/live.svelte.ts';
	import Choice from '#lib/ui/Choice.svelte';
	import Diff from '#lib/ui/Diff.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Problem from '#lib/ui/Problem.svelte';

	/** An earlier configuration of one switch, and how much of it. */
	let {
		device = $bindable(),
		version = $bindable(),
		sections = $bindable(),
		names
	}: { device: number; version: number; sections: string[]; names: Map<number, DeviceRow> } = $props();

	const versions = live('configs.versions', () => (device ? { id: device } : undefined), 'estate');
	const now = $derived(versions.data?.[0]?.id ?? 0);
	const seen = $derived(f.moments((versions.data ?? []).map((v) => v.firstSeen)));
	const diff = live('configs.diff', () =>
		now && version && now !== version ? { from: now, to: version } : undefined
	);
	const headers = $derived([
		...new Set((diff.data?.sections ?? []).map((s) => s.path[0]).filter((p) => p !== undefined))
	]);
	let part = $state<'all' | 'some'>('all');
	$effect(() => {
		if (part === 'all' && sections.length) sections = [];
	});
</script>

<div class="stack wide">
	<div class="two">
		<Field label="Switch">
			{#snippet children({ id })}
				<select
					{id}
					class="input"
					value={device}
					onchange={(e) => {
						device = Number(e.currentTarget.value);
						version = 0;
						sections = [];
					}}
				>
					<option value={0} disabled>Choose a switch</option>
					{#each [...names.values()] as d (d.id)}<option value={d.id}>{d.hostname}</option>{/each}
				</select>
			{/snippet}
		</Field>
		<Field
			label="Configuration"
			hint={versions.data && versions.data.length < 2
				? 'PRISM has seen only one configuration of this switch.'
				: undefined}
		>
			{#snippet children({ id, described })}
				<select
					{id}
					class="input"
					aria-describedby={described}
					value={version}
					onchange={(e) => {
						version = Number(e.currentTarget.value);
						sections = [];
					}}
				>
					<option value={0} disabled>Choose a version</option>
					{#each versions.data?.slice(1) ?? [] as v, i (v.id)}
						<option value={v.id}>{seen[i + 1]} to {f.when(v.lastSeen)}</option>
					{/each}
				</select>
			{/snippet}
		</Field>
	</div>
	<Problem error={versions.error ?? diff.error} compact />
	{#if diff.data}
		{#if headers.length > 1}
			<Choice
				bind:value={part}
				label="How much"
				options={[
					{ value: 'all', label: 'All of it' },
					{ value: 'some', label: 'Some sections' }
				]}
			/>
		{/if}
		{#if part === 'some'}
			<ul class="sections">
				{#each headers as h (h)}
					<li>
						<label>
							<input
								type="checkbox"
								checked={sections.includes(h)}
								onchange={() =>
									(sections = sections.includes(h) ? sections.filter((s) => s !== h) : [...sections, h])}
							/>
							<span class="mono">{h}</span>
						</label>
					</li>
				{/each}
			</ul>
		{/if}
		<Diff
			diff={part === 'some' && sections.length
				? { ...diff.data, sections: diff.data.sections.filter((s) => sections.includes(s.path[0] ?? '')) }
				: diff.data}
			height="340px"
		/>
	{/if}
</div>

<style>
	.two {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 12px;
	}
	.sections {
		max-height: 220px;
		padding: 6px 4px;
		overflow-y: auto;
		border: 1px solid var(--line);
		border-radius: var(--r);
	}
	label {
		display: flex;
		align-items: center;
		gap: 10px;
		padding: 4px 8px;
		cursor: pointer;
	}
</style>
