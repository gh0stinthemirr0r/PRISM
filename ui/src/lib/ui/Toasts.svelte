<script lang="ts">
	import X from '@lucide/svelte/icons/x';
	import { app } from '#lib/state/app.svelte.ts';
	import State from './State.svelte';

	const tones = { plain: 'quiet', good: 'good', warn: 'warn', critical: 'critical' } as const;
</script>

<div class="toasts" role="status" aria-live="polite">
	{#each app.toasts as t (t.id)}
		<div class="toast">
			<div class="grow">
				<State tone={tones[t.tone]} label={t.title} />
				{#if t.detail}<p class="muted small">{t.detail}</p>{/if}
				{#if t.action}<a class="small" href={t.action.href} onclick={() => app.dismiss(t.id)}>
						{t.action.label}
					</a>{/if}
			</div>
			<button
				class="btn quiet small icon"
				type="button"
				aria-label="Dismiss"
				onclick={() => app.dismiss(t.id)}
			>
				<X size={14} />
			</button>
		</div>
	{/each}
</div>

<style>
	.toasts {
		position: fixed;
		right: 16px;
		bottom: 16px;
		z-index: 60;
		display: grid;
		gap: 8px;
		width: 340px;
		pointer-events: none;
	}
	/* What is waiting to be saved or carried out stays within reach. */
	:global(body:has([data-bottom-bar])) .toasts {
		bottom: 84px;
	}
	.toast {
		display: flex;
		gap: 8px;
		padding: 10px 8px 10px 14px;
		background: var(--raised);
		border-radius: var(--r-lg);
		box-shadow: var(--shadow);
		pointer-events: auto;
		animation: in 0.18s ease-out;
	}
	.toast :global(.state) {
		white-space: normal;
		align-items: baseline;
	}
	p {
		margin-top: 2px;
		overflow-wrap: anywhere;
	}
	@keyframes in {
		from {
			opacity: 0;
			transform: translateY(6px);
		}
	}
</style>
