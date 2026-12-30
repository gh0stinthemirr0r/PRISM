<script lang="ts">
	import Plus from '@lucide/svelte/icons/plus';
	import Upload from '@lucide/svelte/icons/upload';
	import { goto } from '$app/navigation';
	import { call } from '#lib/api/client.ts';
	import type { Pack } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { live } from '#lib/state/live.svelte.ts';
	import Check from '#lib/ui/Check.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import { readPack } from './check.ts';

	/** Sets of rules. The ones that come with PRISM can be turned off, and anybody can add their own. */
	const packs = live('policy.packs', () => null, 'policy');
	let file = $state<HTMLInputElement>();

	async function toggle(p: Pack, enabled: boolean) {
		try {
			await call('policy.enablePack', { id: p.id, enabled });
		} catch (e) {
			app.fail(e);
			packs.reload();
		}
	}
	async function add(files: FileList | null) {
		const chosen = files?.[0];
		if (!chosen) return;
		const pack = readPack(await chosen.text());
		if (file) file.value = '';
		if (typeof pack === 'string')
			return app.toast({ tone: 'critical', title: `${chosen.name} was not added`, detail: pack });
		if (packs.data?.some((p) => p.id === pack.id)) {
			return app.toast({
				tone: 'critical',
				title: `${chosen.name} was not added`,
				detail: `There is a pack called ${pack.id} already. Delete it first, or give this one another id.`
			});
		}
		try {
			await call('policy.savePack', pack);
			app.toast({ tone: 'good', title: `Added ${pack.name}`, detail: f.plural(pack.rules.length, 'rule') });
		} catch (e) {
			app.fail(e);
		}
	}
</script>

<Problem error={packs.error} />
<div class="row wrap">
	<p class="muted grow">
		Every rule is a plain description of configuration lines, so you can read it, change it and add your own.
	</p>
	<input
		class="sr"
		type="file"
		accept=".json,application/json"
		tabindex="-1"
		aria-label="Policy pack file"
		bind:this={file}
		onchange={(e) => add(e.currentTarget.files)}
	/>
	<button class="btn" type="button" onclick={() => file?.click()}><Upload size={15} />Add from a file</button>
	<button class="btn" type="button" onclick={() => goto('/compliance/packs/new')}>
		<Plus size={15} />New pack
	</button>
</div>
<ul class="packs">
	{#each packs.data ?? [] as p (p.id)}
		<li class={['panel', { off: !p.enabled }]}>
			<div class="grow">
				<h3><a href="/compliance/packs/{encodeURIComponent(p.id)}">{p.name}</a></h3>
				<p class="muted">{p.description}</p>
				<p class="muted small">
					{f.plural(p.rules.length, 'rule')}{p.rules.some((r) => !r.enabled)
						? `, ${p.rules.filter((r) => !r.enabled).length} off`
						: ''} · version {p.version}
					{p.builtin ? '' : ' · yours'}
				</p>
			</div>
			<Check checked={p.enabled} label="In use" onchange={(on) => toggle(p, on)} />
		</li>
	{/each}
</ul>

<style>
	.packs {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(360px, 1fr));
		gap: 12px;
	}
	.packs li {
		display: flex;
		gap: 16px;
		padding: 14px 16px;
	}
	h3 {
		font-size: 15px;
	}
	.off h3,
	.off p {
		opacity: 0.6;
	}
</style>
