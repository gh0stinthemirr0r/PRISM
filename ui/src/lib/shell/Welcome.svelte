<script lang="ts">
	import Cloud from '@lucide/svelte/icons/cloud';
	import FlaskConical from '@lucide/svelte/icons/flask-conical';
	import Server from '@lucide/svelte/icons/server';
	import { isDesktop } from '#lib/api/client.ts';
	import Restore from '#lib/settings/Restore.svelte';
	import { startLab } from '#lib/state/lab.ts';
	import { action } from '#lib/state/live.svelte.ts';
	import Mark from '#lib/ui/Mark.svelte';
	import Problem from '#lib/ui/Problem.svelte';

	let restoring = $state(false);
	const lab = action(() => startLab());
</script>

<div class="welcome">
	<Mark size={52} />
	<h1>See every port of your network</h1>
	<p class="muted">
		PRISM reads your Cisco switches over SSH, shows what each port is doing and why, and changes only what
		somebody approved. Everything stays on this computer.
	</p>
	<ul>
		<li>
			<a class="way" href="/sources?add=catalyst">
				<Cloud size={20} strokeWidth={1.75} aria-hidden="true" />
				<span>
					<strong>Connect Catalyst Center</strong><span class="muted">
						Take over the inventory and keep it up to date
					</span>
				</span>
			</a>
		</li>
		<li>
			<a class="way" href="/sources?add=devices">
				<Server size={20} strokeWidth={1.75} aria-hidden="true" />
				<span>
					<strong>Add switches yourself</strong><span class="muted">
						Type an address, or paste a list or a CSV file
					</span>
				</span>
			</a>
		</li>
		<li>
			<button class="way" type="button" aria-busy={lab.busy} onclick={() => lab.run()}>
				<FlaskConical size={20} strokeWidth={1.75} aria-hidden="true" />
				<span>
					<strong>{lab.busy ? 'Starting two dozen switches' : 'Try it on a simulated network'}</strong>
					<span class="muted">Real SSH, invented switches. Break things and undo them</span>
				</span>
			</button>
		</li>
	</ul>
	<Problem error={lab.error} />
	{#if isDesktop}
		<p class="muted">
			Moving from another computer?
			<button class="link" type="button" onclick={() => (restoring = true)}>Restore a backup</button>
		</p>
	{/if}
</div>
<Restore bind:open={restoring} />

<style>
	.welcome {
		display: grid;
		justify-items: start;
		gap: 14px;
		width: min(560px, 100%);
		margin: 9vh auto 0;
		padding: 24px;
	}
	h1 {
		margin-top: 6px;
		font-size: 30px;
	}
	ul {
		display: grid;
		gap: 8px;
		width: 100%;
		margin-top: 10px;
	}
	.way {
		display: flex;
		align-items: center;
		gap: 16px;
		width: 100%;
		padding: 13px 16px;
		border: 1px solid var(--line-strong);
		border-radius: var(--r-lg);
		background: var(--panel);
		text-decoration: none;
	}
	.way:hover {
		border-color: var(--edge);
		background: var(--raised);
	}
	.way span {
		display: grid;
	}
	strong {
		font-weight: 600;
	}
</style>
