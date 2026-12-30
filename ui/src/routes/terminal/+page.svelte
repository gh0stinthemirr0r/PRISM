<script lang="ts">
	import DeviceList from '#lib/terminal/DeviceList.svelte';
	import Recordings from '#lib/terminal/Recordings.svelte';
	import Snippets from '#lib/terminal/Snippets.svelte';
	import Terminals from '#lib/terminal/Terminals.svelte';
	import Choice from '#lib/ui/Choice.svelte';

	let list = $state<'devices' | 'commands' | 'recordings'>('devices');
</script>

<svelte:head><title>Terminal · PRISM</title></svelte:head>
<div class="whole">
	<h1 class="sr">Terminal</h1>
	<aside aria-label="Switches, commands and recordings">
		<div class="choose">
			<Choice
				bind:value={list}
				label="Show"
				options={[
					{ value: 'devices', label: 'Switches' },
					{ value: 'commands', label: 'Commands' },
					{ value: 'recordings', label: 'Recordings' }
				]}
			/>
		</div>
		{#if list === 'devices'}<DeviceList />{:else if list === 'commands'}<Snippets />{:else}<Recordings />{/if}
	</aside>
	<div class="screen"><Terminals /></div>
</div>

<style>
	.whole {
		display: flex;
		height: 100%;
	}
	aside {
		display: flex;
		flex-direction: column;
		flex: none;
		width: 272px;
		min-height: 0;
		border-right: 1px solid var(--line);
		background: var(--panel);
	}
	.choose {
		padding: 6px 8px 0;
	}
	.screen {
		flex: 1;
		min-width: 0;
		background: var(--panel);
	}
	@media (max-width: 900px) {
		aside {
			width: 210px;
		}
	}
</style>
