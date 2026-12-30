<script lang="ts">
	import Terminals from './Terminals.svelte';
	import { terminals } from './terminals.svelte.ts';

	/** Terminals at the bottom of every page, so evidence and session stay side by side. */
	let dragging = $state(false);
</script>

<section class="dock" style:height="{terminals.height}px" aria-label="Terminal panel">
	<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
	<div
		class={['edge', { dragging }]}
		role="separator"
		aria-orientation="horizontal"
		aria-label="Height of the terminal panel"
		aria-valuenow={terminals.height}
		tabindex="0"
		onpointerdown={(e) => {
			dragging = true;
			e.currentTarget.setPointerCapture(e.pointerId);
		}}
		onpointermove={(e) => dragging && terminals.resizeDock(innerHeight - e.clientY)}
		onpointerup={() => (dragging = false)}
		onpointercancel={() => (dragging = false)}
		onkeydown={(e) => {
			if (e.key === 'ArrowUp') terminals.resizeDock(terminals.height + 24);
			if (e.key === 'ArrowDown') terminals.resizeDock(terminals.height - 24);
		}}
	></div>
	<Terminals onhide={() => (terminals.docked = false)} />
</section>

<style>
	.dock {
		position: relative;
		flex: none;
		border-top: 1px solid var(--line-strong);
		background: var(--panel);
	}
	.edge {
		position: absolute;
		inset: -4px 0 auto;
		z-index: 6;
		height: 8px;
		cursor: ns-resize;
		touch-action: none;
	}
	.edge:is(:hover, .dragging, :focus-visible)::after {
		content: '';
		position: absolute;
		inset: 3px 0 auto;
		height: 2px;
		background: var(--focus);
	}
	.edge:focus-visible {
		outline: none;
	}
</style>
