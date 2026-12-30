<script lang="ts">
	import { call } from '#lib/api/client.ts';
	import type { Exception, RuleSummary } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import { openPort } from '#lib/links.ts';
	import { live } from '#lib/state/live.svelte.ts';
	import Confirm from '#lib/ui/Confirm.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Problem from '#lib/ui/Problem.svelte';

	/** Deviations somebody accepted. Each has a reason, a name and an end. */
	let { rules }: { rules: RuleSummary[] } = $props();
	const all = live('exceptions.list', () => null, 'policy');
	const devices = live(
		'devices.list',
		() => ({ query: '', descending: false, offset: 0, limit: 5000 }),
		'estate'
	);
	const host = $derived(new Map(devices.data?.rows.map((d) => [d.id, d.hostname])));
	const title = $derived(
		new Map([...rules.map((r) => [r.rule, r.title] as const), ['keep-port', 'Port to keep'] as const])
	);
	const over = (e: Exception) => Date.parse(e.expiresAt) <= Date.now();
	const soon = (e: Exception) => !over(e) && Date.parse(e.expiresAt) - Date.now() < 14 * 86_400_000;

	let ending = $state<Exception>();
	let asking = $state(false);
</script>

<Problem error={all.error} />
{#if all.data?.length}
	<section class="panel">
		<table class="plain">
			<thead><tr><th>Rule</th><th>Where</th><th>Reason</th><th>By</th><th>Until</th><th></th></tr></thead>
			<tbody>
				{#each all.data as e (e.id)}
					<tr class={{ over: over(e) }}>
						<td>
							{#if e.rule === 'keep-port'}{title.get(e.rule)}{:else}<a
									href="/compliance?rule={encodeURIComponent(e.rule)}"
								>
									{title.get(e.rule) ?? e.rule}
								</a>{/if}
						</td>
						<td class="nowrap">
							{#if e.deviceId && e.port}
								<button class="link mono" type="button" onclick={() => openPort(e.deviceId!, e.port!)}>
									{host.get(e.deviceId) ?? 'a deleted switch'}
									{e.port}
								</button>
							{:else if e.deviceId}
								<a class="mono" href="/devices/{e.deviceId}">{host.get(e.deviceId) ?? 'a deleted switch'}</a>
							{:else}
								Everywhere
							{/if}
						</td>
						<td>{e.reason}</td>
						<td class="nowrap">{e.createdBy}<span class="muted small line">{f.date(e.createdAt)}</span></td>
						<td class={['nowrap', { warn: soon(e) }]}>
							{f.date(e.expiresAt)}<span class="muted small line">
								{over(e) ? 'over' : f.until(e.expiresAt)}
							</span>
						</td>
						<td class="num">
							<button
								class="btn quiet small"
								type="button"
								onclick={() => {
									ending = e;
									asking = true;
								}}
							>
								{over(e) ? 'Remove' : 'End'}
							</button>
						</td>
					</tr>
				{/each}
			</tbody>
		</table>
	</section>
{:else if all.data}
	<Empty
		title="No exceptions"
		detail="When a rule cannot be met yet, accept it on a switch or a port with a reason and an end date. It then no longer counts against the score."
	/>
{/if}

<Confirm
	bind:open={asking}
	title="End this exception?"
	verb="End"
	danger={false}
	work={() => call('exceptions.remove', { id: ending!.id })}
>
	<p>{title.get(ending?.rule ?? '') ?? ending?.rule} counts again right away.</p>
</Confirm>

<style>
	.line {
		display: block;
	}
	td {
		vertical-align: top;
	}
	.over td:not(:last-child) {
		opacity: 0.6;
	}
</style>
