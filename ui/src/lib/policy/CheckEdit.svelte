<script lang="ts">
	import Plus from '@lucide/svelte/icons/plus';
	import X from '@lucide/svelte/icons/x';
	import type { Check } from '#lib/api/types.ts';
	import { become, CHECKS, type CheckKind } from './check.ts';
	import Self from './CheckEdit.svelte';

	/** A check, piece by piece. Checks inside checks are edited the same way. */
	let {
		check,
		onchange,
		onremove,
		depth = 0
	}: { check: Check; onchange: (c: Check) => void; onremove?: () => void; depth?: number } = $props();
	const set = (part: object) => onchange({ ...check, ...part } as Check);
	const amount = (text: string) => (text.trim() === '' || Number.isNaN(Number(text)) ? null : Number(text));
</script>

<div class={['check', { inner: depth > 0 }]}>
	<div class="row wrap">
		<select
			class="input kind"
			aria-label="What to check"
			value={check.kind}
			onchange={(e) => onchange(become(e.currentTarget.value as CheckKind, check))}
		>
			{#each CHECKS as c (c.value)}<option value={c.value}>{c.label}</option>{/each}
		</select>
		{#if check.kind === 'line'}
			<input
				class="input mono"
				aria-label="Line"
				placeholder="ip ssh version 2"
				value={check.line}
				oninput={(e) => set({ line: e.currentTarget.value })}
			/>
		{:else if check.kind === 'matches'}
			<input
				class="input mono"
				aria-label="Pattern"
				placeholder="^ntp server \S+"
				value={check.pattern}
				oninput={(e) => set({ pattern: e.currentTarget.value })}
			/>
			<label class="row small nowrap">
				at least
				<input
					class="input few"
					type="number"
					min="1"
					max="1000"
					value={check.min}
					oninput={(e) => set({ min: Math.max(1, amount(e.currentTarget.value) ?? 1) })}
				/>
			</label>
		{:else if check.kind === 'absent'}
			<input
				class="input mono"
				aria-label="Pattern"
				placeholder="^ip http server"
				value={check.pattern}
				oninput={(e) => set({ pattern: e.currentTarget.value })}
			/>
		{:else if check.kind === 'number'}
			<input
				class="input mono"
				aria-label="Text before the number"
				placeholder="exec-timeout"
				value={check.prefix}
				oninput={(e) => set({ prefix: e.currentTarget.value })}
			/>
			<label class="row small nowrap">
				from <input
					class="input few"
					type="number"
					value={check.min}
					oninput={(e) => set({ min: amount(e.currentTarget.value) })}
				/>
			</label>
			<label class="row small nowrap">
				to <input
					class="input few"
					type="number"
					value={check.max}
					oninput={(e) => set({ max: amount(e.currentTarget.value) })}
				/>
			</label>
			<label class="row small nowrap" title="A device leaves its defaults out of the configuration">
				if not set <input
					class="input few"
					type="number"
					value={check.default}
					oninput={(e) => set({ default: amount(e.currentTarget.value) })}
				/>
			</label>
		{:else if check.kind === 'sections'}
			<input
				class="input mono"
				aria-label="Section header"
				placeholder="^line vty"
				value={check.header}
				oninput={(e) => set({ header: e.currentTarget.value })}
			/>
		{/if}
		{#if onremove}
			<button class="btn quiet small icon" type="button" aria-label="Remove this check" onclick={onremove}>
				<X size={15} />
			</button>
		{/if}
	</div>
	{#if check.kind === 'matches'}
		<input
			class="input"
			aria-label="How to describe the line"
			placeholder="How to describe it to people, for example: ntp server <address>"
			value={check.label}
			oninput={(e) => set({ label: e.currentTarget.value })}
		/>
	{:else if check.kind === 'all' || check.kind === 'any'}
		{#each check.checks as child, i (i)}
			<Self
				check={child}
				depth={depth + 1}
				onchange={(c) => set({ checks: check.checks.with(i, c) })}
				onremove={check.checks.length > 1 ? () => set({ checks: check.checks.toSpliced(i, 1) }) : undefined}
			/>
		{/each}
		<div class="inner">
			<button
				class="btn small"
				type="button"
				onclick={() => set({ checks: [...check.checks, become('line')] })}
			>
				<Plus size={14} />Add
			</button>
		</div>
	{:else if check.kind === 'not' || check.kind === 'sections'}
		<Self check={check.check} depth={depth + 1} onchange={(c) => set({ check: c })} />
	{/if}
</div>

<style>
	.check {
		display: grid;
		gap: 8px;
	}
	.inner {
		padding-left: 14px;
		border-left: 1px solid var(--line-strong);
	}
	.kind {
		flex: none;
		width: 212px;
	}
	/* The text gives way to the numbers beside it, and they go to a new line when it cannot. */
	.row > .mono {
		flex: 1 1 180px;
		width: auto;
	}
	label {
		flex: none;
	}
	.few {
		flex: none;
		width: 68px;
	}
</style>
