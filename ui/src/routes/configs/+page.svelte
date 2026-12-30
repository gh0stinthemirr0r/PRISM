<script lang="ts">
	import Search from '@lucide/svelte/icons/search';
	import { page } from '$app/state';
	import type { ConfigHit } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import { setParams } from '#lib/links.ts';
	import { live } from '#lib/state/live.svelte.ts';
	import Check from '#lib/ui/Check.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Head from '#lib/ui/Head.svelte';
	import Problem from '#lib/ui/Problem.svelte';

	/** The search is in the address, so it can be shared and the back button works. */
	const params = $derived(page.url.searchParams);
	const text = $derived(params.get('q') ?? '');
	const section = $derived(params.get('in') ?? '');
	const regex = $derived(params.get('regex') === '1');
	const missing = $derived(params.get('missing') === '1');
	const asked = $derived(!!(text || section));

	const found = live(
		'configs.search',
		() => (asked ? { text, section, regex, missing } : undefined),
		'estate'
	);
	const changes = live('configs.changes', () => ({ limit: 100 }), 'estate');

	/** Hits by switch, and under each switch by section. */
	const groups = $derived.by(() => {
		const out = new Map<number, { host: string; version: number; sections: Map<string, string[]> }>();
		for (const h of found.data?.hits ?? ([] as ConfigHit[])) {
			const g = out.get(h.deviceId) ?? {
				host: h.hostname,
				version: h.version,
				sections: new Map<string, string[]>()
			};
			const lines = g.sections.get(h.section ?? '') ?? [];
			if (h.line) lines.push(h.line);
			g.sections.set(h.section ?? '', lines);
			out.set(h.deviceId, g);
		}
		return [...out];
	});
	const EXAMPLES = [
		{ label: 'Switches without an NTP server', q: 'ntp server', missing: '1' },
		{ label: 'Who may manage them', q: 'access-class', in: 'line vty' },
		{ label: 'Whole sections, such as line vty', in: 'line vty' },
		{ label: 'Where a VLAN is trunked', q: 'switchport trunk allowed vlan', in: 'interface' },
		{ label: 'SNMP communities', q: 'snmp-server community' },
		{ label: 'Static routes', q: '^ip route', regex: '1' }
	];
	let input = $state<HTMLInputElement>();
</script>

<div class="page">
	<Head
		title="Configurations"
		note="Search the newest configuration of every switch at once, and see what changed. Passwords and keys stay hidden."
	/>

	<form
		class="search"
		role="search"
		onsubmit={(e) => {
			e.preventDefault();
			const data = new FormData(e.currentTarget);
			const [q, within] = ['q', 'in'].map((k) => String(data.get(k)).trim());
			if (q || within) void setParams({ q, in: within }, false);
			else input?.focus();
		}}
	>
		<div class="row wrap">
			<div class="box grow">
				<Search size={15} aria-hidden="true" />
				<input
					bind:this={input}
					class="input mono"
					type="search"
					name="q"
					aria-label="Text to find"
					placeholder="ntp server"
					value={text}
				/>
			</div>
			<input
				class="input mono section"
				type="text"
				name="in"
				aria-label="Only in sections that start with"
				placeholder="In section, such as line vty"
				value={section}
			/>
			<button class="btn primary" type="submit" aria-busy={found.loading}>Search</button>
		</div>
		<div class="row wrap options">
			<Check
				checked={missing}
				label="Switches where it is missing"
				onchange={(on) => setParams({ missing: on ? '1' : null })}
			/>
			<Check
				checked={regex}
				label="Regular expression"
				onchange={(on) => setParams({ regex: on ? '1' : null })}
			/>
		</div>
	</form>
	<Problem error={found.error} />

	{#if asked && found.data}
		<div class="row">
			<p class="muted grow">
				{#if missing}
					Missing on {f.n(found.data.devices)} of {f.switches(found.data.searched)}.
				{:else}
					{f.plural(found.data.total, 'line')} on {f.n(found.data.devices)} of {f.switches(
						found.data.searched
					)}.{found.data.hits.length < found.data.total
						? ` Showing the first ${f.n(found.data.hits.length)}.`
						: ''}
				{/if}
			</p>
			<button
				class="btn quiet small"
				type="button"
				onclick={() => setParams({ q: null, in: null, regex: null, missing: null })}
			>
				Clear the search
			</button>
		</div>
		{#if missing && groups.length}
			<section class="panel pad hosts">
				{#each groups as [id, g] (id)}<a class="mono" href="/devices/{id}?tab=config">{g.host}</a>{/each}
			</section>
		{:else}
			{#each groups as [id, g] (id)}
				<section class="panel">
					<header><h2 class="mono"><a href="/devices/{id}?tab=config">{g.host}</a></h2></header>
					<div class="lines mono">
						{#each g.sections as [name, lines] (name)}
							{#if name}<p class="muted">{name}</p>{/if}
							{#each lines as line, i (i)}<p class={{ nested: name }}>{line}</p>{/each}
						{/each}
					</div>
				</section>
			{/each}
		{/if}
		{#if !groups.length}
			<Empty title={missing ? 'Every switch has it' : 'No configuration contains this'} />
		{/if}
	{:else if !asked}
		<p class="row wrap examples">
			<span class="muted small">For example</span>
			{#each EXAMPLES as e (e.label)}
				<button
					class="btn small"
					type="button"
					onclick={() =>
						setParams(
							{ q: e.q ?? null, in: e.in ?? null, regex: e.regex ?? null, missing: e.missing ?? null },
							false
						)}
				>
					{e.label}
				</button>
			{/each}
		</p>
		<Problem error={changes.error} />
		<section class="panel">
			<header><h2>Latest changes</h2></header>
			{#if changes.data?.length}
				<table class="plain">
					<thead>
						<tr>
							<th>Switch</th><th>Site</th><th class="num">Added</th><th class="num">Removed</th><th>
								Seen
							</th><th>By</th>
						</tr>
					</thead>
					<tbody>
						{#each changes.data as c (c.id)}
							<tr>
								<td>
									<a class="mono" href="/devices/{c.deviceId}?tab=config&version={c.id}">
										<strong>{c.hostname}</strong>
									</a>
								</td>
								<td class="muted">{c.site}</td>
								<td class="num good">+{c.added}</td>
								<td class="num critical">−{c.removed}</td>
								<td class="nowrap" title={f.when(c.firstSeen)}>{f.ago(c.firstSeen)}</td>
								<td>
									{#if c.plan}<a href="/changes/{c.plan}">Plan {c.plan}</a>{:else}<span class="muted">
											Outside PRISM
										</span>{/if}
								</td>
							</tr>
						{/each}
					</tbody>
				</table>
			{:else if changes.data}
				<p class="muted pad">
					Nothing has changed since PRISM read these switches for the first time. Every later difference is
					kept as a version you can compare and go back to.
				</p>
			{/if}
		</section>
	{/if}
</div>

<style>
	.search {
		display: grid;
		gap: 10px;
	}
	.box {
		position: relative;
		min-width: 260px;
	}
	.box :global(svg) {
		position: absolute;
		top: 9px;
		left: 10px;
		color: var(--muted);
	}
	.box .input {
		padding-left: 34px;
	}
	.section {
		width: 260px;
	}
	.options {
		gap: 8px 20px;
	}
	.hosts {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
		gap: 6px 16px;
	}
	.lines {
		padding: 10px 16px;
		font-size: 13px;
		overflow-wrap: anywhere;
	}
	.nested {
		padding-left: 14px;
	}
	.examples {
		gap: 6px;
	}
	strong {
		font-weight: 600;
	}
</style>
