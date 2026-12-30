<script lang="ts">
	import Dialog from '#lib/ui/Dialog.svelte';

	let { open = $bindable() }: { open: boolean } = $props();
	const KEYS = [
		['Ctrl K', 'Find anything'],
		['Ctrl `', 'Show or hide the terminal panel'],
		['/', 'Go to the filter of the page'],
		['Esc', 'Close what is open, then drop the selection'],
		['?', 'This list'],
		['Drag', 'On the port wall: select many ports'],
		['Ctrl click', 'On the port wall: add or remove one port'],
		['Shift click', 'In a table: select everything in between'],
		['↑ ↓', 'In a table: move between rows'],
		['Ctrl F', 'In a terminal: find in the session']
	];
</script>

<Dialog bind:open title="Keyboard and mouse" width={460}>
	<dl class="facts">
		{#each KEYS as [key, what] (key)}
			<dt><kbd>{key}</kbd></dt>
			<dd>{what}</dd>
		{/each}
	</dl>
</Dialog>
