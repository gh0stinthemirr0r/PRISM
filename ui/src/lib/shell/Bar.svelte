<script lang="ts">
	import Activity from '@lucide/svelte/icons/activity';
	import FlaskConical from '@lucide/svelte/icons/flask-conical';
	import Lock from '@lucide/svelte/icons/lock';
	import PanelBottom from '@lucide/svelte/icons/panel-bottom';
	import Search from '@lucide/svelte/icons/search';
	import Zap from '@lucide/svelte/icons/zap';
	import { page } from '$app/state';
	import { call } from '#lib/api/client.ts';
	import * as f from '#lib/format.ts';
	import { app, whereIs } from '#lib/state/app.svelte.ts';
	import { terminals } from '#lib/terminal/terminals.svelte.ts';
	import Menu from '#lib/ui/Menu.svelte';

	let { onsearch }: { onsearch: () => void } = $props();

	const jobs = $derived(app.running);
	const done = $derived(jobs.reduce((s, j) => s + j.done, 0));
	const total = $derived(jobs.reduce((s, j) => s + j.total, 0));
</script>

<header>
	<button type="button" class="search" onclick={onsearch}>
		<Search size={15} aria-hidden="true" />
		<span class="grow">Find a device, port, address or page</span>
		<kbd>Ctrl K</kbd>
	</button>
	<span class="grow"></span>

	{#if !app.connected}<span class="tag critical">Reconnecting</span>{/if}
	{#if app.status?.lab.running}
		<a class="btn quiet small" href="/settings#lab" title="A simulated network runs on this computer">
			<FlaskConical size={15} aria-hidden="true" />Simulated network
		</a>
	{/if}
	{#if app.status?.live}
		<a
			class="btn small live"
			href="/settings#live"
			title="Allowed by {app.status.live.by}: {app.status.live.reason}"
		>
			<Zap size={14} aria-hidden="true" />Real changes until {f.clock(app.status.live.until)}
		</a>
	{/if}

	{#if jobs.length}
		<Menu label="Running jobs" class="btn quiet small">
			{#snippet button()}
				<svg class="ring" width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
					<circle cx="8" cy="8" r="6.5" />
					<circle
						class="part"
						cx="8"
						cy="8"
						r="6.5"
						pathLength="1"
						stroke-dasharray="{total ? Math.max(0.04, done / total) : 0.25} 1"
					/>
				</svg>
				<span class="num">{total ? `${f.n(done)} of ${f.n(total)}` : 'Working'}</span>
			{/snippet}
			<ul class="jobs">
				{#each jobs as j (j.id)}
					<li>
						<a class="grow" href={whereIs(j)}>
							<span class="clip">{j.title}</span>
							<span class="muted small clip">
								{j.total ? `${j.done} of ${j.total}` : ''}
								{j.current.slice(0, 2).join(', ')}
							</span>
						</a>
						<button
							type="button"
							class="btn small"
							data-keep
							onclick={() => call('jobs.cancel', { id: j.id }).catch((e) => app.fail(e))}
						>
							Stop
						</button>
					</li>
				{/each}
			</ul>
		</Menu>
	{:else}
		<a class="btn quiet small icon" href="/activity" aria-label="Activity" title="Activity">
			<Activity size={16} />
		</a>
	{/if}
	{#if page.url.pathname !== '/terminal'}
		<button
			type="button"
			class="btn quiet small icon"
			aria-label="Terminal panel"
			title="Terminal panel (Ctrl `)"
			aria-pressed={terminals.docked}
			onclick={() => terminals.toggleDock()}
		>
			<PanelBottom size={16} />
		</button>
	{/if}
	{#if app.status?.hasPassphrase}
		<button
			type="button"
			class="btn quiet small icon"
			aria-label="Lock PRISM"
			title="Lock PRISM"
			onclick={() => app.lock()}
		>
			<Lock size={16} />
		</button>
	{/if}
</header>

<style>
	header {
		display: flex;
		align-items: center;
		gap: 6px;
		flex: none;
		height: var(--bar);
		padding: 0 14px 0 20px;
		border-bottom: 1px solid var(--line);
		background: var(--panel);
	}
	.search {
		display: flex;
		align-items: center;
		gap: 9px;
		width: min(400px, 40vw);
		height: 32px;
		padding: 0 8px 0 11px;
		border: 1px solid var(--line-strong);
		border-radius: var(--r);
		background: var(--well);
		color: var(--faint);
		white-space: nowrap;
		overflow: hidden;
	}
	.search:hover {
		border-color: var(--edge);
	}
	.live {
		border-color: var(--warn);
		color: var(--warn-ink);
	}
	.ring circle {
		fill: none;
		stroke: var(--line-strong);
		stroke-width: 2.4;
	}
	.ring .part {
		stroke: var(--focus);
		transform: rotate(-90deg);
		transform-origin: center;
		transition: stroke-dasharray 0.3s;
	}
	.jobs {
		width: 340px;
	}
	.jobs li {
		display: flex;
		align-items: center;
		gap: 8px;
		padding: 6px 8px;
	}
	.jobs a {
		display: grid;
		text-decoration: none;
	}
</style>
