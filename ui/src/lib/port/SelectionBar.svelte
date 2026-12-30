<script lang="ts">
	import X from '@lucide/svelte/icons/x';
	import { page } from '$app/state';
	import { planner, type Kind } from '#lib/change/draft.svelte.ts';
	import { plural } from '#lib/format.ts';
	import { selection } from '#lib/state/selection.svelte.ts';

	/** Ports in hand, and what can be done with them. */
	const start = (kind: Kind) => planner.start(kind, { ports: selection.list() });
</script>

{#if selection.size && !page.url.pathname.startsWith('/changes/')}
	<div class="bar" role="region" aria-label="Selected ports" data-bottom-bar>
		<span class="num">
			<strong>{plural(selection.size, 'port')}</strong> on {plural(selection.devices, 'switch', 'switches')}
		</span>
		<button class="btn primary small" type="button" onclick={() => start('park')}>Take back</button>
		<button class="btn small" type="button" onclick={() => start('configure')}>Configure</button>
		<button class="btn small" type="button" onclick={() => start('remediate')}>Fix rules</button>
		<button class="btn small" type="button" onclick={() => start('enable')}>Turn on</button>
		<button
			class="btn quiet small icon"
			type="button"
			aria-label="Drop the selection"
			title="Drop the selection (Esc)"
			onclick={() => selection.clear()}
		>
			<X size={15} />
		</button>
	</div>
{/if}

<style>
	.bar {
		position: fixed;
		left: calc(var(--nav) + (100vw - var(--nav)) / 2);
		bottom: 18px;
		z-index: 30;
		display: flex;
		align-items: center;
		gap: 8px;
		padding: 8px 8px 8px 16px;
		border-radius: var(--r-lg);
		background: var(--raised);
		box-shadow: var(--shadow);
		transform: translateX(-50%);
	}
	span {
		margin-right: 6px;
		white-space: nowrap;
	}
</style>
