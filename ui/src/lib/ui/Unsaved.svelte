<script lang="ts">
	import type { Snippet } from 'svelte';
	import { beforeNavigate, goto } from '$app/navigation';
	import { page } from '$app/state';
	import Confirm from './Confirm.svelte';

	/** Asks before work that was not saved is lost by going to another page. */
	let {
		dirty,
		discard,
		children
	}: {
		dirty: boolean;
		/** Makes `dirty` false again, so the way is free. */
		discard: () => void;
		/** What is lost. */
		children: Snippet;
	} = $props();
	let target = $state.raw<URL>();

	beforeNavigate((n) => {
		if (!dirty || n.willUnload || target || n.to?.url.pathname === page.url.pathname) return;
		n.cancel();
		target = n.to?.url;
	});
</script>

<Confirm
	bind:open={
		() => target !== undefined,
		(v) => {
			if (!v) target = undefined;
		}
	}
	title="Leave without saving?"
	verb="Leave"
	work={async () => {
		discard();
		await goto(target!);
	}}
>
	{@render children()}
</Confirm>
