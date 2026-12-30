<script lang="ts">
	import CircleHelp from '@lucide/svelte/icons/circle-help';
	import Search from '@lucide/svelte/icons/search';
	import X from '@lucide/svelte/icons/x';
	import type { ApiError } from '#lib/api/client.ts';
	import type { Facet, Field } from '#lib/api/types.ts';
	import { suggest, type Suggestion } from '#lib/query.ts';
	import Dialog from './Dialog.svelte';

	/** A search that helps while it is written, and says what is wrong when it is. */
	let {
		value,
		onsearch,
		fields,
		facets = {},
		error,
		placeholder,
		examples = []
	}: {
		value: string;
		onsearch: (q: string) => void;
		fields: Field[];
		facets?: Record<string, Facet[]>;
		error?: ApiError;
		placeholder: string;
		examples?: [query: string, meaning: string][];
	} = $props();

	const id = $props.id();
	let input = $state<HTMLInputElement>();
	let text = $state('');
	let hint = $state.raw<{ from: number; to: number; items: Suggestion[] }>();
	let at = $state(-1);
	let help = $state(false);
	let timer: ReturnType<typeof setTimeout> | undefined;

	// Follow changes that come from elsewhere, such as a facet or the back button.
	$effect(() => {
		if (value !== text.trim() && document.activeElement !== input) text = value;
	});

	function update() {
		if (!input) return;
		hint = suggest(text, input.selectionStart ?? text.length, fields, facets);
		at = -1;
	}
	function search(now = false) {
		clearTimeout(timer);
		timer = setTimeout(() => onsearch(text.trim()), now ? 0 : 160);
	}
	function take(s: Suggestion | undefined) {
		if (!s || !hint || !input) return;
		const end = hint.from + s.text.length + (s.done ? 1 : 0);
		text = text.slice(0, hint.from) + s.text + (s.done ? ' ' : '') + text.slice(hint.to).trimStart();
		input.focus();
		// The value reaches the input after this, and the cursor only then.
		setTimeout(() => {
			input?.setSelectionRange(end, end);
			update();
		});
		if (s.done) search();
	}
	function keys(e: KeyboardEvent) {
		const n = hint?.items.length ?? 0;
		if ((e.key === 'ArrowDown' || e.key === 'ArrowUp') && n) {
			e.preventDefault();
			at = e.key === 'ArrowDown' ? (at + 1) % n : (at - 1 + n) % n;
			document.getElementById(`${id}-${at}`)?.scrollIntoView({ block: 'nearest' });
		} else if ((e.key === 'Tab' || e.key === 'Enter') && hint && n && at >= 0) {
			e.preventDefault();
			take(hint.items[at]);
		} else if (e.key === 'Enter') {
			hint = undefined;
			search(true);
		} else if (e.key === 'Escape') {
			e.stopPropagation();
			if (hint?.items.length) hint = undefined;
			else input?.blur();
		}
	}
</script>

<div class="query">
	<div class={['box', { bad: error }]}>
		<Search size={15} aria-hidden="true" />
		<input
			bind:this={input}
			bind:value={text}
			data-filter
			type="text"
			{placeholder}
			spellcheck="false"
			autocomplete="off"
			role="combobox"
			aria-label="Search"
			aria-expanded={!!hint?.items.length}
			aria-controls="{id}-list"
			aria-activedescendant={at >= 0 ? `${id}-${at}` : undefined}
			aria-invalid={!!error}
			aria-describedby={error ? `${id}-error` : undefined}
			oninput={() => {
				update();
				search();
			}}
			onfocus={update}
			onclick={update}
			onblur={() => (hint = undefined)}
			onkeydown={keys}
		/>
		{#if text}
			<button
				type="button"
				class="btn quiet small icon"
				aria-label="Clear the search"
				onclick={() => {
					text = '';
					search(true);
					input?.focus();
				}}
			>
				<X size={14} />
			</button>
		{:else}
			<kbd>/</kbd>
		{/if}
		<button
			type="button"
			class="btn quiet small icon"
			aria-label="How to search"
			title="How to search"
			onclick={() => (help = true)}
		>
			<CircleHelp size={15} />
		</button>
	</div>
	{#if hint?.items.length}
		<ul id="{id}-list" role="listbox" aria-label="Suggestions">
			{#each hint.items as s, i (s.text)}
				<li
					id="{id}-{i}"
					role="option"
					aria-selected={i === at}
					onpointerdown={(e) => {
						e.preventDefault();
						take(s);
					}}
				>
					<span class="mono clip">{s.label}</span><span class="muted small clip">{s.help}</span>
				</li>
			{/each}
		</ul>
	{/if}
	{#if error}<p class="small critical" id="{id}-error">{error.message}</p>{/if}
</div>

<Dialog bind:open={help} title="How to search" width={680}>
	<div class="stack wide">
		<p>
			A plain word looks everywhere. <code>field:value</code> looks in one place, <code>&gt;</code> and
			<code>&lt;</code>
			compare numbers, a comma means “or”, a minus in front means “not”, and <code>*</code> stands for anything.
		</p>
		{#if examples.length}
			<ul class="examples">
				{#each examples as [query, meaning] (query)}
					<li>
						<button
							type="button"
							class="mono link"
							onclick={() => {
								text = query;
								help = false;
								search(true);
							}}
						>
							{query}
						</button>
						<span class="muted">{meaning}</span>
					</li>
				{/each}
			</ul>
		{/if}
		<table class="plain">
			<thead><tr><th>Field</th><th>What it holds</th></tr></thead>
			<tbody>
				{#each fields as f (f.name)}
					<tr>
						<td class="mono">{f.name}</td>
						<td>
							{f.help}{#if f.values.length}<span class="muted small">: {f.values.join(', ')}</span>{/if}
						</td>
					</tr>
				{/each}
			</tbody>
		</table>
	</div>
</Dialog>

<style>
	.query {
		position: relative;
		flex: 1;
		min-width: 260px;
	}
	.box {
		display: flex;
		align-items: center;
		gap: 8px;
		height: 34px;
		padding: 0 4px 0 11px;
		border: 1px solid var(--edge);
		border-radius: var(--r);
		background: var(--well);
		color: var(--muted);
	}
	.box:focus-within {
		outline: 2px solid var(--focus);
		outline-offset: -1px;
	}
	.bad {
		border-color: var(--critical);
	}
	input {
		flex: 1;
		min-width: 0;
		height: 100%;
		border: 0;
		outline: none;
		background: none;
		color: var(--ink);
		font-family: var(--mono);
		font-size: 13px;
	}
	input::placeholder {
		font-family: var(--sans);
	}
	ul[role='listbox'] {
		position: absolute;
		top: 38px;
		left: 0;
		z-index: 25;
		min-width: 340px;
		max-width: 100%;
		max-height: 300px;
		padding: 5px;
		overflow-y: auto;
		border-radius: var(--r-lg);
		background: var(--raised);
		box-shadow: var(--shadow);
	}
	[role='option'] {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: 24px;
		padding: 5px 9px;
		border-radius: 3px;
		cursor: pointer;
	}
	[role='option']:hover,
	[aria-selected='true'] {
		background: var(--press);
	}
	p.critical {
		margin-top: 4px;
	}
	.examples {
		display: grid;
		gap: 4px;
	}
	.examples li {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
		gap: 16px;
	}
</style>
