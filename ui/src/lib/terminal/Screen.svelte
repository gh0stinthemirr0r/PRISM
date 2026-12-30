<script lang="ts">
	import { terminals } from './terminals.svelte.ts';

	/** Where a terminal's screen is shown at the moment. */
	let { tab }: { tab: number } = $props();
</script>

{#key tab}
	<div class="screen" {@attach (node) => terminals.mount(tab, node as HTMLElement)}></div>
{/key}

<style>
	.screen {
		position: absolute;
		inset: 0;
		padding: 8px 4px 4px 12px;
		overflow: hidden;
		background: var(--well);
	}
</style>
