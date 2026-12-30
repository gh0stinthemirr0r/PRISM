<script lang="ts">
	import Download from '@lucide/svelte/icons/download';
	import { saveExport } from '#lib/api/client.ts';
	import type { Format, ReportKind } from '#lib/api/types.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { action } from '#lib/state/live.svelte.ts';
	import Menu from './Menu.svelte';

	/** The same rows, as a file. */
	let {
		kind,
		query = '',
		id = null,
		label = 'Export',
		formats = ['xlsx', 'csv', 'html', 'json']
	}: { kind: ReportKind; query?: string; id?: number | null; label?: string; formats?: Format[] } = $props();

	const NAMES: Record<Format, string> = {
		xlsx: 'Excel workbook',
		csv: 'CSV',
		html: 'Page to print or save as PDF',
		json: 'JSON',
		text: 'Text'
	};
	const save = action(async (format: Format) => {
		try {
			const name = await saveExport({ kind, format, query, id });
			if (name) app.toast({ tone: 'good', title: `Saved ${name}` });
		} catch (e) {
			app.fail(e);
		}
	});
</script>

<Menu {label} class="btn">
	{#snippet button()}<Download size={15} aria-hidden="true" /><span>
			{save.busy ? 'Preparing' : label}
		</span>{/snippet}
	{#each formats as format (format)}
		<button type="button" onclick={() => save.run(format)}>{NAMES[format]}</button>
	{/each}
</Menu>
