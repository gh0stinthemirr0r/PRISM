<script lang="ts">
	import Server from '@lucide/svelte/icons/server';
	import type { Algorithms, TerminalTarget } from '#lib/api/types.ts';
	import { live } from '#lib/state/live.svelte.ts';
	import Choice from '#lib/ui/Choice.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import { terminals } from './terminals.svelte.ts';

	/** Where to? A device PRISM knows, any other address, or the console cable. */
	let how = $state<'device' | 'host' | 'serial'>('device');
	let filter = $state('');
	let host = $state('');
	let port = $state(22);
	let credential = $state(0);
	let username = $state('');
	let password = $state('');
	let algorithms = $state<Algorithms>('compatible');
	let serial = $state('');
	let baud = $state(9600);

	$effect(() => {
		const known = terminals.asking ? terminals.suggested : undefined;
		if (!known) return;
		how = 'host';
		({ host, port } = known);
		credential = 0;
		username = password = '';
		terminals.suggested = undefined;
	});

	const devices = live(
		'devices.list',
		() =>
			terminals.asking && how === 'device'
				? { query: filter, limit: 60, offset: 0, descending: false }
				: undefined,
		'estate'
	);
	const credentials = live(
		'credentials.list',
		() => (terminals.asking && how === 'host' ? null : undefined),
		'credentials'
	);
	const ports = live('terminals.serial', () => (terminals.asking && how === 'serial' ? null : undefined));
	const serialPort = $derived(serial || (ports.data?.[0]?.name ?? ''));

	function open(target: TerminalTarget, title: string) {
		terminals.asking = false;
		password = '';
		void terminals.open(target, title);
	}
</script>

<Dialog bind:open={terminals.asking} title="New terminal" width={560}>
	<div class="stack wide">
		<Choice
			bind:value={how}
			label="Connect to"
			options={[
				{ value: 'device', label: 'A device' },
				{ value: 'host', label: 'Another address' },
				{ value: 'serial', label: 'Console cable' }
			]}
		/>
		{#if how === 'device'}
			<!-- svelte-ignore a11y_autofocus -->
			<input
				class="input"
				type="search"
				autofocus
				placeholder="Filter devices, such as HQ or 10.1."
				aria-label="Filter devices"
				bind:value={filter}
			/>
			{#if devices.error}<Problem error={devices.error} compact />{/if}
			<ul class="devices">
				{#each devices.data?.rows ?? [] as d (d.id)}
					<li>
						<button type="button" onclick={() => open({ kind: 'device', deviceId: d.id }, d.hostname)}>
							<Server size={15} class="faint" aria-hidden="true" />
							<span class="mono">{d.hostname}</span>
							<span class="muted small clip grow">{d.site}</span>
							<span class="muted small mono">{d.address}</span>
						</button>
					</li>
				{:else}
					{#if devices.data}<li class="muted none">
							No device matches. Another address can be typed in by hand.
						</li>{/if}
				{/each}
			</ul>
		{:else if how === 'host'}
			<form
				class="stack wide"
				onsubmit={(e) => {
					e.preventDefault();
					open(
						{ kind: 'host', host, port, credentialId: credential || null, username, password, algorithms },
						host
					);
				}}
			>
				<div class="two">
					<Field label="Address">
						{#snippet children({ id })}
							<!-- svelte-ignore a11y_autofocus -->
							<input {id} class="input" autofocus required bind:value={host} spellcheck="false" />
						{/snippet}
					</Field>
					<Field label="Port">
						{#snippet children({ id })}<input
								{id}
								class="input"
								type="number"
								min="1"
								max="65535"
								bind:value={port}
							/>{/snippet}
					</Field>
				</div>
				<Field label="Log in with">
					{#snippet children({ id })}
						<select {id} class="input" bind:value={credential}>
							<option value={0}>A user name and password for this time only</option>
							{#each credentials.data ?? [] as c (c.id)}<option value={c.id}>
									{c.name} ({c.username})
								</option>{/each}
						</select>
					{/snippet}
				</Field>
				{#if !credential}
					<div class="two even">
						<Field label="User name">
							{#snippet children({ id })}<input
									{id}
									class="input"
									required
									autocomplete="off"
									bind:value={username}
								/>{/snippet}
						</Field>
						<Field label="Password">
							{#snippet children({ id })}<input
									{id}
									class="input"
									type="password"
									autocomplete="off"
									bind:value={password}
								/>{/snippet}
						</Field>
					</div>
				{/if}
				<Field
					label="Algorithms"
					hint="Old devices may need the last one. PRISM shows how well a session is protected."
				>
					{#snippet children({ id, described })}
						<select {id} class="input" aria-describedby={described} bind:value={algorithms}>
							<option value="modern">Modern only</option>
							<option value="compatible">Modern, then older ones</option>
							<option value="legacy">Allow outdated ones</option>
						</select>
					{/snippet}
				</Field>
				<div><button class="btn primary" type="submit">Connect</button></div>
			</form>
		{:else if ports.data?.length === 0}
			<p class="muted">No serial port was found. Plug in the console cable and open this again.</p>
		{:else}
			<form
				class="stack wide"
				onsubmit={(e) => {
					e.preventDefault();
					open({ kind: 'serial', port: serialPort, baud }, serialPort);
				}}
			>
				<Problem error={ports.error} compact />
				<div class="two">
					<Field label="Port">
						{#snippet children({ id })}
							<select
								{id}
								class="input"
								value={serialPort}
								onchange={(e) => (serial = e.currentTarget.value)}
							>
								{#each ports.data ?? [] as p (p.name)}<option value={p.name}>
										{p.name}{p.detail ? `, ${p.detail}` : ''}
									</option>{/each}
							</select>
						{/snippet}
					</Field>
					<Field label="Baud">
						{#snippet children({ id })}
							<select {id} class="input" bind:value={baud}>
								{#each [9600, 19200, 38400, 57600, 115200] as b (b)}<option value={b}>{b}</option>{/each}
							</select>
						{/snippet}
					</Field>
				</div>
				<div><button class="btn primary" type="submit" disabled={!serialPort}>Open</button></div>
			</form>
		{/if}
	</div>
</Dialog>

<style>
	.devices {
		height: 320px;
		margin: 0 -8px;
		overflow-y: auto;
	}
	.devices button {
		display: flex;
		align-items: center;
		gap: 10px;
		width: 100%;
		height: 34px;
		padding: 0 10px;
		border-radius: var(--r);
	}
	.devices button:hover {
		background: var(--wash);
	}
	.none {
		padding: 10px;
	}
	.two {
		display: grid;
		grid-template-columns: 1fr 110px;
		gap: 12px;
	}
	.two.even {
		grid-template-columns: 1fr 1fr;
	}
</style>
