<script lang="ts">
	import EthernetPort from '@lucide/svelte/icons/ethernet-port';
	import FlaskConical from '@lucide/svelte/icons/flask-conical';
	import MapPin from '@lucide/svelte/icons/map-pin';
	import Moon from '@lucide/svelte/icons/moon';
	import RefreshCw from '@lucide/svelte/icons/refresh-cw';
	import Server from '@lucide/svelte/icons/server';
	import SquareTerminal from '@lucide/svelte/icons/square-terminal';
	import Sun from '@lucide/svelte/icons/sun';
	import { goto } from '$app/navigation';
	import { call } from '#lib/api/client.ts';
	import type { Hit } from '#lib/api/types.ts';
	import { devicesWith } from '#lib/links.ts';
	import { PAGES } from '#lib/nav.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { startLab } from '#lib/state/lab.ts';
	import { terminals } from '#lib/terminal/terminals.svelte.ts';

	/** Everything by name: devices, ports, addresses, pages and the common actions. */
	let { open = $bindable() }: { open: boolean } = $props();

	interface Item {
		id: string;
		group: string;
		icon: typeof Server;
		title: string;
		detail: string;
		run: () => unknown;
	}

	const id = $props.id();
	let dialog = $state<HTMLDialogElement>();
	let text = $state('');
	let hits = $state.raw<Hit[]>([]);
	let at = $state(0);

	$effect(() => {
		if (open && dialog && !dialog.open) {
			text = '';
			at = 0;
			dialog.showModal();
		}
		if (!open && dialog?.open) dialog.close();
	});

	let latest = 0;
	$effect(() => {
		const wanted = text.trim();
		const mine = ++latest;
		if (!open || !wanted) {
			hits = [];
			return;
		}
		call('estate.find', { text: wanted, limit: 14 }).then(
			(h) => {
				if (mine === latest) hits = h;
			},
			() => {}
		);
	});

	const ICONS = { device: Server, port: EthernetPort, site: MapPin };
	const GROUPS = { device: 'Devices', port: 'Ports', site: 'Sites' };

	function follow(h: Hit) {
		if (h.kind === 'site') return goto(devicesWith(`site:"${h.title}"`));
		if (h.kind === 'port' && h.port)
			return goto(`/devices/${h.deviceId}?port=${encodeURIComponent(`${h.deviceId}:${h.port}`)}`);
		return goto(`/devices/${h.deviceId}`);
	}

	const actions = $derived<Item[]>([
		{
			id: 'collect',
			group: 'Actions',
			icon: RefreshCw,
			title: 'Read every switch now',
			detail: 'Configuration, ports and neighbors',
			run: () => call('devices.collect', {}).catch((e) => app.fail(e))
		},
		{
			id: 'theme',
			group: 'Actions',
			icon: document.documentElement.dataset.theme === 'light' ? Moon : Sun,
			title: document.documentElement.dataset.theme === 'light' ? 'Dark theme' : 'Light theme',
			detail: 'Change how PRISM looks',
			run: async () => {
				const theme = document.documentElement.dataset.theme === 'light' ? 'dark' : 'light';
				try {
					await call('settings.save', { ...(await call('settings.get')), theme });
				} catch (e) {
					app.fail(e);
				}
			}
		},
		...(app.status?.lab.running
			? []
			: [
					{
						id: 'lab',
						group: 'Actions',
						icon: FlaskConical,
						title: 'Start the simulated network',
						detail: 'Two dozen switches on this computer, to try things out',
						run: () => startLab().catch((e) => app.fail(e))
					}
				])
	]);

	const items = $derived.by<Item[]>(() => {
		const words = text.trim().toLowerCase().split(/\s+/).filter(Boolean);
		const says = (i: { title: string; detail: string }) => {
			const all = `${i.title} ${i.detail}`.toLowerCase();
			return words.every((w) => all.includes(w));
		};
		const pages = PAGES.map((p) => ({
			id: p.href,
			group: 'Pages',
			icon: p.icon as typeof Server,
			title: p.label,
			detail: p.about,
			run: () => goto(p.href)
		}));
		const found = hits.flatMap<Item>((h, i) => {
			const open: Item = {
				id: `hit-${i}`,
				group: GROUPS[h.kind],
				icon: ICONS[h.kind],
				title: h.title,
				detail: h.detail,
				run: () => follow(h)
			};
			// One exact match is most likely the switch someone wants to log in to.
			if (h.kind !== 'device' || i > 0) return [open];
			const terminal: Item = {
				id: `ssh-${h.deviceId}`,
				group: 'Devices',
				icon: SquareTerminal,
				title: `Terminal on ${h.title}`,
				detail: 'Open SSH',
				run: () => terminals.openDevice(h.deviceId!)
			};
			return [open, terminal];
		});
		return [...found, ...pages.filter(says), ...actions.filter(says)];
	});
	$effect(() => {
		void items;
		at = 0;
	});

	function run(item: Item | undefined) {
		if (!item) return;
		open = false;
		void item.run();
	}

	function keys(e: KeyboardEvent) {
		const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
		if (step) {
			e.preventDefault();
			at = (at + step + items.length) % Math.max(1, items.length);
			document.getElementById(`${id}-${at}`)?.scrollIntoView({ block: 'nearest' });
		} else if (e.key === 'Enter') {
			e.preventDefault();
			run(items[at]);
		}
	}
</script>

{#if open}
	<dialog
		bind:this={dialog}
		aria-label="Find"
		onclose={() => (open = false)}
		onclick={(e) => {
			if (e.target === dialog) open = false;
		}}
	>
		<input
			autofocus
			type="text"
			placeholder="Find a device, port, address or page"
			spellcheck="false"
			autocomplete="off"
			role="combobox"
			aria-expanded="true"
			aria-controls="{id}-list"
			aria-activedescendant={items.length ? `${id}-${at}` : undefined}
			aria-label="Find"
			bind:value={text}
			onkeydown={keys}
		/>
		<div id="{id}-list" role="listbox" aria-label="Results" class="list">
			{#each items as item, i (item.id)}
				{#if item.group !== items[i - 1]?.group}<p class="small faint" role="presentation">
						{item.group}
					</p>{/if}
				<!-- svelte-ignore a11y_click_events_have_key_events -->
				<div
					id="{id}-{i}"
					role="option"
					tabindex="-1"
					aria-selected={i === at}
					onclick={() => run(item)}
					onpointermove={() => (at = i)}
				>
					<item.icon size={16} strokeWidth={1.75} aria-hidden="true" />
					<span class="clip title">{item.title}</span>
					<span class="clip muted small grow">{item.detail}</span>
				</div>
			{:else}
				<p class="none muted">
					Nothing is called “{text}”. Try part of a hostname, an IP address or a MAC address.
				</p>
			{/each}
		</div>
	</dialog>
{/if}

<style>
	dialog {
		width: min(620px, calc(100vw - 32px));
		margin: 12vh auto auto;
		padding: 0;
		overflow: hidden;
	}
	input {
		width: 100%;
		height: 50px;
		padding: 0 18px;
		border: 0;
		border-bottom: 1px solid var(--line);
		background: none;
		font-size: 16px;
		outline: none;
	}
	.list {
		max-height: 52vh;
		padding: 6px;
		overflow-y: auto;
	}
	.list p {
		padding: 8px 12px 3px;
	}
	.list .none {
		padding: 22px 12px;
	}
	[role='option'] {
		display: flex;
		align-items: center;
		gap: 11px;
		height: 36px;
		padding: 0 12px;
		border-radius: var(--r);
		cursor: pointer;
	}
	[aria-selected='true'] {
		background: var(--press);
	}
	.title {
		flex: none;
		max-width: 55%;
	}
</style>
