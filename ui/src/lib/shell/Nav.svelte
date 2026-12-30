<script lang="ts">
	import { page } from '$app/state';
	import { NAV } from '#lib/nav.ts';
	import { live } from '#lib/state/live.svelte.ts';
	import Mark from '#lib/ui/Mark.svelte';

	const plans = live('plans.list', () => ({ limit: 200 }), 'plans');
	/** Changes that wait for a person: to approve, or to be looked after. */
	const waiting = $derived(
		plans.data?.filter((p) => (p.state === 'draft' && !p.stuck) || p.state === 'interrupted').length ?? 0
	);
	const here = (href: string) =>
		href === '/'
			? page.url.pathname === '/'
			: page.url.pathname === href || page.url.pathname.startsWith(`${href}/`);
</script>

<nav aria-label="Main">
	<a class="brand" href="/"><Mark size={24} /><span>PRISM</span></a>
	{#each NAV as group (group.label)}
		{#if group.label}<h2 class="small">{group.label}</h2>{/if}
		<ul>
			{#each group.pages as p (p.href)}
				<li>
					<a href={p.href} aria-current={here(p.href) ? 'page' : undefined}>
						<p.icon size={16} strokeWidth={1.75} aria-hidden="true" />
						<span class="grow">{p.label}</span>
						{#if p.href === '/changes' && waiting}
							<span class="count num" title="Waiting for a person">{waiting}</span>
						{/if}
					</a>
				</li>
			{/each}
		</ul>
	{/each}
</nav>

<style>
	nav {
		width: var(--nav);
		flex: none;
		padding: 0 10px 16px;
		overflow-y: auto;
		border-right: 1px solid var(--line);
		background: var(--panel);
	}
	.brand {
		display: flex;
		align-items: center;
		gap: 9px;
		height: var(--bar);
		padding: 0 8px;
		font-size: 16px;
		font-weight: 650;
		letter-spacing: 0.02em;
		text-decoration: none;
	}
	h2 {
		margin: 14px 10px 4px;
		font-weight: 500;
		color: var(--faint);
	}
	li a {
		display: flex;
		align-items: center;
		gap: 10px;
		height: 31px;
		padding: 0 10px;
		border-radius: var(--r);
		color: var(--muted);
		text-decoration: none;
	}
	li a:hover {
		color: var(--ink);
		background: var(--wash);
	}
	[aria-current] {
		color: var(--ink);
		background: var(--press);
		font-weight: 500;
	}
	.count {
		min-width: 19px;
		padding: 0 5px;
		border-radius: 9px;
		font-size: 12px;
		line-height: 18px;
		text-align: center;
		color: var(--ink);
		background: var(--press);
	}
</style>
