<script lang="ts">
	import Download from '@lucide/svelte/icons/download';
	import { saveExport } from '#lib/api/client.ts';
	import type { Format, ReportKind } from '#lib/api/types.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { action } from '#lib/state/live.svelte.ts';

	/** One thing as one file. */
	let {
		kind,
		id = null,
		query = '',
		format = 'text',
		label = 'Save',
		class: cls = 'btn'
	}: {
		kind: ReportKind;
		id?: number | null;
		query?: string;
		format?: Format;
		label?: string;
		class?: string;
	} = $props();
	const save = action(async () => {
		try {
			const name = await saveExport({ kind, format, query, id });
			if (name) app.toast({ tone: 'good', title: `Saved ${name}` });
		} catch (e) {
			app.fail(e);
		}
	});
</script>

<button class={cls} type="button" aria-busy={save.busy} onclick={() => save.run()}>
	<Download size={15} aria-hidden="true" />{label}
</button>
