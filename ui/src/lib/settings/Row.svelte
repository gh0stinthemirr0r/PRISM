<script lang="ts">
	import type { Snippet } from 'svelte';

	/** One setting: what it means on the left, its value on the right. */
	let {
		label,
		hint,
		error,
		tall = false,
		plain = false,
		children
	}: {
		label: string;
		hint?: string;
		error?: string;
		/** The value needs the full width, so it goes below. */
		tall?: boolean;
		/** On the right are buttons that have names of their own, or nothing to fill in. */
		plain?: boolean;
		children: Snippet<[{ id: string; described: string | undefined }]>;
	} = $props();
	const id = $props.id();
	const described = $derived(hint || error ? `${id}-hint` : undefined);
</script>

<div class={['setting', { tall }]}>
	<div>
		{#if plain}<span class="name">{label}</span>{:else}<label for={id}>{label}</label>{/if}
		{#if hint || error}
			<div class="small" id={described}>
				{#if hint}<p class="muted">{hint}</p>{/if}
				{#if error}<p class="critical">{error}</p>{/if}
			</div>
		{/if}
	</div>
	<div class="value">{@render children({ id, described })}</div>
</div>

<style>
	.setting {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(200px, 260px);
		gap: 6px 24px;
		padding: 11px 16px;
	}
	.setting:not(:first-child) {
		border-top: 1px solid var(--line);
	}
	.tall {
		grid-template-columns: minmax(0, 1fr);
	}
	label,
	.name {
		font-weight: 500;
	}
	.value {
		display: flex;
		align-items: center;
		align-self: start;
		gap: 8px;
		min-width: 0;
	}
	.value > :global(input[type='checkbox']) {
		margin-top: 3px;
	}
	@media (max-width: 720px) {
		.setting {
			grid-template-columns: minmax(0, 1fr);
		}
	}
</style>
