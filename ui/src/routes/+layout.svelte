<script lang="ts">
	import '../app.css';
	import type { Snippet } from 'svelte';
	import { page } from '$app/state';
	import { closePort } from '#lib/links.ts';
	import PortPanel from '#lib/port/PortPanel.svelte';
	import SelectionBar from '#lib/port/SelectionBar.svelte';
	import Bar from '#lib/shell/Bar.svelte';
	import Gate from '#lib/shell/Gate.svelte';
	import Nav from '#lib/shell/Nav.svelte';
	import Palette from '#lib/shell/Palette.svelte';
	import Shortcuts from '#lib/shell/Shortcuts.svelte';
	import { app } from '#lib/state/app.svelte.ts';
	import { selection } from '#lib/state/selection.svelte.ts';
	import Connect from '#lib/terminal/Connect.svelte';
	import Dock from '#lib/terminal/Dock.svelte';
	import PasteCheck from '#lib/terminal/PasteCheck.svelte';
	import { terminals } from '#lib/terminal/terminals.svelte.ts';
	import Tip from '#lib/ui/Tip.svelte';
	import Toasts from '#lib/ui/Toasts.svelte';

	let { children }: { children: Snippet } = $props();

	let finding = $state(false);
	let helping = $state(false);
	const open = $derived(!!app.status && !app.failure && !app.status.locked && !app.status.broken);
	const port = $derived(page.url.searchParams.get('port'));

	void app.start();

	// Terminals belong to an unlocked PRISM. The sessions themselves go on in the engine.
	let started = false;
	$effect(() => {
		if (!open) {
			terminals.lock();
			selection.clear();
			return;
		}
		if (started) void terminals.recover();
		else void terminals.start();
		started = true;
	});
	$effect(() => {
		app.tick('settings');
		if (started) void terminals.configure();
	});
	$effect(() => {
		app.tick('theme');
		terminals.retheme();
	});

	// The system can change its mind about the theme while PRISM runs.
	$effect(() => {
		const query = matchMedia('(prefers-color-scheme: light)');
		const follow = () => app.status && app.theme(app.status.theme);
		query.addEventListener('change', follow);
		return () => query.removeEventListener('change', follow);
	});

	// Lock when nobody has touched anything for a while.
	$effect(() => {
		const minutes = app.status?.hasPassphrase ? app.status.lockAfterMinutes : 0;
		if (!open || !minutes) return;
		let last = Date.now();
		const touched = () => (last = Date.now());
		const events = ['pointerdown', 'pointermove', 'keydown', 'wheel'] as const;
		for (const e of events) addEventListener(e, touched, { passive: true, capture: true });
		const timer = setInterval(() => {
			if (Date.now() - last > minutes * 60_000) void app.lock();
		}, 5_000);
		return () => {
			clearInterval(timer);
			for (const e of events) removeEventListener(e, touched, { capture: true });
		};
	});

	function keys(e: KeyboardEvent) {
		if (!open || e.isComposing) return;
		if (e.ctrlKey || e.metaKey) {
			if (e.key.toLowerCase() === 'k') {
				e.preventDefault();
				finding = !finding;
			} else if (e.key === '`') {
				e.preventDefault();
				if (page.url.pathname !== '/terminal') terminals.toggleDock();
			}
			return;
		}
		const target = e.target as HTMLElement;
		if (target.closest('input, textarea, select, [contenteditable], dialog, .xterm')) return;
		if (e.key === '/') {
			const filter = document.querySelector<HTMLInputElement>('main [data-filter]');
			if (!filter) return;
			e.preventDefault();
			filter.focus();
			filter.select();
		} else if (e.key === '?') {
			helping = true;
		} else if (e.key === 'Escape' && !document.querySelector(':popover-open')) {
			if (port) void closePort();
			else selection.clear();
		}
	}
</script>

<svelte:window onkeydown={keys} />

{#if app.failure || (app.status && !open)}
	<Gate />
{:else if app.status}
	{#if app.running.length}<div class="working" aria-hidden="true"></div>{/if}
	<div class="shell">
		<Nav />
		<div class="side">
			<Bar onsearch={() => (finding = true)} />
			<div class="middle">
				<main id="main" tabindex="-1">{@render children()}</main>
				{#if port}<PortPanel at={port} />{/if}
			</div>
			{#if terminals.docked && page.url.pathname !== '/terminal'}<Dock />{/if}
		</div>
	</div>
	<SelectionBar />
	<Palette bind:open={finding} />
	<Shortcuts bind:open={helping} />
	<Connect />
	<PasteCheck />
{/if}
<Toasts />
<Tip />

<style>
	.shell {
		display: flex;
		height: 100%;
	}
	.side {
		display: flex;
		flex-direction: column;
		flex: 1;
		min-width: 0;
	}
	.middle {
		position: relative;
		display: flex;
		flex: 1;
		min-height: 0;
	}
	main {
		flex: 1;
		min-width: 0;
		overflow: auto;
		outline: none;
	}
	.working {
		position: fixed;
		inset: 0 0 auto;
		z-index: 90;
		height: 2px;
		background: linear-gradient(
				90deg,
				var(--c8),
				var(--c2),
				var(--c4),
				var(--c6),
				var(--c1),
				var(--c7),
				var(--c8)
			)
			0 0 / 50% 100%;
		animation: flow 2.4s linear infinite;
	}
	@keyframes flow {
		to {
			background-position: 100% 0;
		}
	}
</style>
