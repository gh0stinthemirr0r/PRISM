<script lang="ts">
	import type { Snippet } from 'svelte';

	/** More things to do, behind one button. */
	let {
		label,
		button,
		children,
		align = 'end',
		class: cls = 'btn quiet icon'
	}: {
		label: string;
		button: Snippet;
		children: Snippet;
		align?: 'start' | 'end';
		class?: string;
	} = $props();
	const id = $props.id();
	let opener = $state<HTMLButtonElement>();
	let menu = $state<HTMLDivElement>();

	function place() {
		if (!opener || !menu) return;
		const at = opener.getBoundingClientRect();
		const { offsetWidth: w, offsetHeight: h } = menu;
		const x = align === 'end' ? at.right - w : at.left;
		const below = at.bottom + 4 + h < innerHeight;
		menu.style.left = `${Math.max(8, Math.min(x, innerWidth - w - 8))}px`;
		menu.style.top = `${below ? at.bottom + 4 : Math.max(8, at.top - h - 4)}px`;
	}

	function items() {
		return [...(menu?.querySelectorAll<HTMLElement>('button:not(:disabled), a, input') ?? [])];
	}

	function keys(e: KeyboardEvent) {
		if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
		if (e.target instanceof HTMLInputElement && e.target.type === 'number') return;
		e.preventDefault();
		const all = items();
		const at = all.indexOf(document.activeElement as HTMLElement);
		all.at(e.key === 'ArrowDown' ? (at + 1) % all.length : at - 1)?.focus();
	}
</script>

<button bind:this={opener} type="button" class={cls} popovertarget={id} aria-label={label} title={label}>
	{@render button()}
</button>
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
	bind:this={menu}
	{id}
	popover="auto"
	class="menu"
	onkeydown={keys}
	onclick={(e) => {
		if ((e.target as Element).closest('button, a') && !(e.target as Element).closest('[data-keep]'))
			menu?.hidePopover();
	}}
	ontoggle={(e) => {
		if (e.newState === 'open') {
			place();
			items()[0]?.focus();
		}
	}}
>
	{@render children()}
</div>

<style>
	.menu {
		position: fixed;
		inset: auto;
		min-width: 190px;
		max-width: 380px;
		padding: 5px;
	}
	.menu :global(> button),
	.menu :global(> a) {
		display: flex;
		align-items: center;
		gap: 9px;
		width: 100%;
		padding: 6px 10px;
		border-radius: 3px;
		text-decoration: none;
		font-size: 13px;
	}
	.menu :global(> :is(button, a):hover:not(:disabled)) {
		background: var(--wash);
	}
	.menu :global(> :is(button, a):disabled) {
		color: var(--faint);
	}
	.menu :global(> hr) {
		margin: 5px 4px;
		border: 0;
		border-top: 1px solid var(--line);
	}
</style>
