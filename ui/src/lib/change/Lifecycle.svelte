<script lang="ts">
	import type { Plan } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';

	/** Where a change stands on its way from an idea to a verified fact. */
	let { plan }: { plan: Plan } = $props();

	type Look = 'done' | 'now' | 'todo' | 'bad';
	const ended = $derived(['completed', 'failed', 'interrupted', 'cancelled'].includes(plan.state));
	const passed = $derived(plan.rehearsal?.devices.filter((d) => d.outcome === 'passed').length ?? 0);
	const verified = $derived(plan.runs.filter((r) => r.state === 'verified').length);
	const finished = $derived(plan.runs.filter((r) => r.state !== 'waiting' && r.state !== 'running').length);

	/** Nobody can approve it as it is. */
	const stuck = $derived(
		plan.state === 'draft' && plan.devices.some((d) => d.plan.blockers.length || d.plan.needs.length)
	);

	const steps = $derived.by((): { label: string; detail: string; look: Look }[] => {
		const r = plan.rehearsal;
		const bad = r?.devices.some((d) => d.outcome === 'failed');
		const approved = !!plan.approval;
		return [
			{ label: 'Planned', detail: `${plan.createdBy}, ${f.ago(plan.createdAt)}`, look: 'done' },
			{
				label: 'Rehearsed',
				detail: r
					? `${passed} of ${r.devices.length} passed`
					: ended || plan.state === 'running'
						? 'Skipped'
						: stuck
							? ''
							: 'Optional',
				look: r ? (bad ? 'bad' : 'done') : 'todo'
			},
			{
				label: 'Approved',
				detail: plan.approval
					? plan.approval.approver
					: plan.state === 'cancelled'
						? 'Withdrawn'
						: stuck
							? 'Not as it is'
							: 'Waiting',
				look: approved ? 'done' : plan.state === 'draft' && !stuck ? 'now' : 'todo'
			},
			{
				label: 'Carried out',
				detail: plan.startedAt
					? plan.state === 'running'
						? `${finished} of ${plan.runs.length}`
						: f.when(plan.startedAt)
					: plan.input.window && !ended
						? `From ${f.when(plan.input.window.from)}`
						: '',
				look:
					plan.state === 'running'
						? 'now'
						: plan.startedAt
							? 'done'
							: plan.state === 'approved'
								? 'now'
								: 'todo'
			},
			{
				label: 'Verified',
				detail: plan.runs.length ? `${verified} of ${plan.runs.length}` : '',
				look:
					plan.state === 'completed'
						? 'done'
						: plan.state === 'failed' || plan.state === 'interrupted'
							? 'bad'
							: 'todo'
			}
		];
	});
</script>

<ol>
	{#each steps as s (s.label)}
		<li class={s.look} aria-current={s.look === 'now' ? 'step' : undefined}>
			<svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
				{#if s.look === 'done'}
					<circle cx="8" cy="8" r="7" class="fill" /><path d="m4.8 8.2 2.2 2.2 4.2-4.6" class="tick" />
				{:else if s.look === 'bad'}
					<rect x="1.5" y="1.5" width="13" height="13" class="fill" /><path
						d="m5.4 5.4 5.2 5.2m0-5.2-5.2 5.2"
						class="tick"
					/>
				{:else}
					<circle cx="8" cy="8" r="6" class="ring" />{#if s.look === 'now'}<circle
							cx="8"
							cy="8"
							r="2.6"
							class="dot"
						/>{/if}
				{/if}
			</svg>
			<span><strong>{s.label}</strong><span class="muted small">{s.detail}</span></span>
		</li>
	{/each}
</ol>

<style>
	ol {
		display: flex;
		flex-wrap: wrap;
		gap: 10px 0;
	}
	li {
		display: flex;
		gap: 9px;
		flex: 1 1 150px;
		min-width: 0;
	}
	li svg {
		margin-top: 2px;
	}
	li > span {
		display: grid;
		align-content: start;
		min-width: 0;
	}
	li:not(:last-child)::after {
		content: '';
		flex: 1;
		min-width: 12px;
		height: 1px;
		margin: 10px 14px 0 2px;
		background: var(--line-strong);
	}
	strong {
		font-weight: 600;
		white-space: nowrap;
	}
	.todo strong {
		font-weight: 500;
		color: var(--muted);
	}
	.fill {
		fill: var(--good);
	}
	.bad .fill {
		fill: var(--critical);
	}
	.tick {
		fill: none;
		stroke: #fff;
		stroke-width: 1.8;
		stroke-linecap: round;
		stroke-linejoin: round;
	}
	.ring {
		fill: none;
		stroke: var(--edge);
		stroke-width: 1.6;
	}
	.now .ring {
		stroke: var(--focus);
	}
	.dot {
		fill: var(--focus);
	}
</style>
