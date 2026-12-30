<script lang="ts">
	import X from '@lucide/svelte/icons/x';
	import type { Snippet } from 'svelte';

	/** One task that needs all the attention. Escape and the cross always lead out. */
	let {
		open = $bindable(),
		title,
		width = 520,
		children,
		footer,
		onclose
	}: {
		open: boolean;
		title: string;
		width?: number;
		children: Snippet;
		footer?: Snippet;
		onclose?: () => void;
	} = $props();
	let dialog = $state<HTMLDialogElement>();
	const id = $props.id();

	$effect(() => {
		if (open && dialog && !dialog.open) dialog.showModal();
		if (!open && dialog?.open) dialog.close();
	});
</script>

{#if open}
	<dialog
		bind:this={dialog}
		aria-labelledby={id}
		style:width="min({width}px, calc(100vw - 32px))"
		onclose={() => {
			open = false;
			onclose?.();
		}}
	>
		<header class="row">
			<h2 {id} class="grow">{title}</h2>
			<button class="btn quiet small icon" type="button" aria-label="Close" onclick={() => (open = false)}>
				<X size={16} />
			</button>
		</header>
		<div class="body">{@render children()}</div>
		{#if footer}<footer class="row">{@render footer()}</footer>{/if}
	</dialog>
{/if}

<style>
	dialog {
		margin: auto;
		max-height: calc(100vh - 48px);
		padding: 0;
		overflow: hidden;
	}
	dialog[open] {
		display: flex;
		flex-direction: column;
	}
	header {
		padding: 14px 12px 0 20px;
	}
	.body {
		padding: 12px 20px 20px;
		overflow-y: auto;
	}
	footer {
		justify-content: flex-end;
		padding: 12px 20px;
		border-top: 1px solid var(--line);
	}
</style>
