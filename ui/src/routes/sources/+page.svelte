<script lang="ts">
	import Ellipsis from '@lucide/svelte/icons/ellipsis';
	import Plus from '@lucide/svelte/icons/plus';
	import RefreshCw from '@lucide/svelte/icons/refresh-cw';
	import { untrack } from 'svelte';
	import { page } from '$app/state';
	import { call } from '#lib/api/client.ts';
	import type { Credential, Source } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import { devicesWith, setParams } from '#lib/links.ts';
	import AddDevices from '#lib/sources/AddDevices.svelte';
	import CatalystEdit from '#lib/sources/CatalystEdit.svelte';
	import CredentialEdit from '#lib/sources/CredentialEdit.svelte';
	import ListEdit from '#lib/sources/ListEdit.svelte';
	import { app } from '#lib/state/app.svelte.ts';
	import { live } from '#lib/state/live.svelte.ts';
	import Confirm from '#lib/ui/Confirm.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Head from '#lib/ui/Head.svelte';
	import Menu from '#lib/ui/Menu.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import State from '#lib/ui/State.svelte';
	import { scrolls } from '#lib/ui/scrolls.ts';

	const sources = live('sources.list', () => null, 'sources', 'estate');
	const credentials = live('credentials.list', () => null, 'credentials', 'sources');
	const lists = $derived(sources.data?.filter((s) => s.kind === 'manual' && !s.lab) ?? []);

	type Open = 'catalyst' | 'devices' | 'list' | 'credential' | 'remove-source' | 'remove-credential' | null;
	let open = $state<Open>(null);
	let source = $state.raw<Source>();
	let credential = $state.raw<Credential>();
	const showing = (what: Open) => ({
		get: () => open === what,
		set: (v: boolean) => (open = v ? what : null)
	});
	const [catalyst, devices, list, login, dropSource, dropLogin] = [
		showing('catalyst'),
		showing('devices'),
		showing('list'),
		showing('credential'),
		showing('remove-source'),
		showing('remove-credential')
	];

	// Links from elsewhere come with the task in the address.
	$effect(() => {
		const add = page.url.searchParams.get('add');
		if (add !== 'catalyst' && add !== 'devices') return;
		untrack(() => {
			source = undefined;
			open = add;
			void setParams({ add: null });
		});
	});

	function edit(s: Source) {
		source = s;
		open = s.kind === 'catalyst' ? 'catalyst' : 'list';
	}
	async function sync(s: Source) {
		try {
			const job = await call('sources.sync', { id: s.id });
			app.toast({
				tone: 'plain',
				title: `Reading the inventory of ${s.name}`,
				action: { label: 'Follow it', href: `/activity?job=${job.id}` }
			});
		} catch (e) {
			app.fail(e);
		}
	}
	async function readAll(s: Source) {
		try {
			const job = await call('devices.collect', { query: `source:"${s.name}"` });
			app.toast({
				tone: 'plain',
				title: `Reading ${f.switches(s.devices)}`,
				action: { label: 'Follow it', href: `/activity?job=${job.id}` }
			});
		} catch (e) {
			app.fail(e);
		}
	}
	const syncing = (s: Source) =>
		app.jobs.some((j) => j.kind === 'sync' && j.state === 'running' && j.title.endsWith(s.name));
	const loginOf = (id: number | null) => credentials.data?.find((c) => c.id === id)?.name;
</script>

{#snippet certificate(s: Source)}
	{#if !s.lab && (s.confirmBy || s.lastError?.code === 'tls')}
		<button class="btn small look" type="button" onclick={() => edit(s)}>Look at the certificate</button>
	{/if}
{/snippet}

<div class="page">
	<Head title="Sources" note="Where PRISM learns which switches there are, and how it logs in to them.">
		<button class="btn" type="button" onclick={() => (open = 'devices')}>
			<Plus size={15} />Add switches
		</button>
		<button
			class="btn"
			type="button"
			onclick={() => {
				source = undefined;
				open = 'catalyst';
			}}
		>
			Connect Catalyst Center
		</button>
	</Head>
	<Problem error={sources.error} />

	{#if sources.data?.length}
		<section class="panel">
			<div class="scroll" {@attach scrolls}>
				<table class="plain">
					<thead>
						<tr>
							<th class="wide">Source</th><th>Login for switches</th><th class="num">Switches</th><th>
								Last synchronized
							</th><th></th>
						</tr>
					</thead>
					<tbody>
						{#each sources.data as s (s.id)}
							<tr>
								<td>
									<strong>{s.name}</strong>{#if s.lab}{' '}<span class="tag">Simulated</span>{/if}
									<span class="muted small line">
										{s.kind === 'catalyst' ? s.url : 'A list you keep yourself'}
									</span>
								</td>
								<td>
									{#if loginOf(s.cliCredential)}{loginOf(s.cliCredential)}{:else}<span class="serious">
											None yet
										</span>{/if}
								</td>
								<td class="num"><a href={devicesWith(`source:"${s.name}"`)}>{f.n(s.devices)}</a></td>
								<td class="nowrap">
									{#if s.kind === 'manual'}<span class="faint">Not needed</span>
									{:else if syncing(s)}<State tone="live" label="Now" />
									{:else if s.lastError}<State tone="critical" label="Failed" />
									{:else if s.lastSync}<span title={f.when(s.lastSync)}>{f.ago(s.lastSync)}</span>
									{:else}<span class="faint">Never</span>{/if}
								</td>
								<td class="actions">
									{#if s.kind === 'catalyst'}
										<button class="btn small" type="button" disabled={syncing(s)} onclick={() => sync(s)}>
											<RefreshCw size={14} />Synchronize
										</button>
									{/if}
									<Menu label="More for {s.name}" class="btn quiet small icon">
										{#snippet button()}<Ellipsis size={16} />{/snippet}
										<button type="button" disabled={!s.devices} onclick={() => readAll(s)}>
											Read its switches
										</button>
										{#if s.lab}
											<a href="/settings#lab">Simulated network</a>
										{:else}
											<button type="button" onclick={() => edit(s)}>Change</button>
											<hr />
											<button
												type="button"
												onclick={() => {
													source = s;
													open = 'remove-source';
												}}
											>
												Delete
											</button>
										{/if}
									</Menu>
								</td>
							</tr>
							{#if s.lastError && !syncing(s)}
								<tr class="note">
									<td colspan="5">
										<Problem error={s.lastError} compact>{@render certificate(s)}</Problem>
									</td>
								</tr>
							{:else if s.confirmBy && !syncing(s)}
								<tr class="note">
									<td colspan="5">
										<div class="row wrap">
											<State
												tone="warn"
												label={Date.parse(s.confirmBy) <= f.now()
													? `The trust in its certificate ended on ${f.date(s.confirmBy)}. Compare it once more.`
													: `The trust in its certificate ends on ${f.date(s.confirmBy)}. Compare it once more before then.`}
											/>
											{@render certificate(s)}
										</div>
									</td>
								</tr>
							{/if}
							{#if s.overlaps.length}
								<tr class="note">
									<td colspan="5">
										<State
											tone="warn"
											label="{f.and(
												s.overlaps.map((o) => `${f.switches(o.devices)} also in ${o.source}`)
											)}. Whatever is in two sources counts twice."
										/>
									</td>
								</tr>
							{/if}
						{/each}
					</tbody>
				</table>
			</div>
		</section>
	{:else if sources.data}
		<Empty
			title="PRISM does not know any switches yet"
			detail="Take over the inventory of Catalyst Center, or add switches from a list."
		>
			<button class="btn" type="button" onclick={() => (open = 'catalyst')}>Connect Catalyst Center</button>
			<button class="btn" type="button" onclick={() => (open = 'devices')}>Add switches</button>
		</Empty>
	{/if}

	<section class="panel">
		<header>
			<h2 class="grow">Credentials</h2>
			<button
				class="btn small"
				type="button"
				onclick={() => {
					credential = undefined;
					open = 'credential';
				}}
			>
				<Plus size={14} />New credential
			</button>
		</header>
		<Problem error={credentials.error} compact />
		{#if credentials.data?.length}
			<div class="scroll" {@attach scrolls}>
				<table class="plain">
					<thead>
						<tr>
							<th class="wide">Name</th><th>User</th><th>Logs in with</th><th>Used by</th><th>Changed</th><th
							></th>
						</tr>
					</thead>
					<tbody>
						{#each credentials.data as c (c.id)}
							<tr>
								<td><strong>{c.name}</strong></td>
								<td class="mono">{c.username}</td>
								<td>{c.usesKey ? 'Private key' : 'Password'}{c.hasEnable ? ' and enable secret' : ''}</td>
								<td>
									{c.usedBy ? f.plural(c.usedBy, 'source or switch', 'sources and switches') : 'Nothing'}
								</td>
								<td class="nowrap" title={f.when(c.updatedAt)}>{f.ago(c.updatedAt)}</td>
								<td class="actions">
									<Menu label="More for {c.name}" class="btn quiet small icon">
										{#snippet button()}<Ellipsis size={16} />{/snippet}
										<button
											type="button"
											onclick={() => {
												credential = c;
												open = 'credential';
											}}
										>
											Change
										</button>
										<button
											type="button"
											onclick={() => {
												credential = c;
												open = 'remove-credential';
											}}
										>
											Delete
										</button>
									</Menu>
								</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
		{:else if credentials.data}
			<p class="muted pad">None yet. They are encrypted on this computer, and nobody can read them back.</p>
		{/if}
	</section>
</div>

<CatalystEdit bind:open={catalyst.get, catalyst.set} {source} />
<AddDevices bind:open={devices.get, devices.set} {lists} />
<ListEdit bind:open={list.get, list.set} {source} />
<CredentialEdit bind:open={login.get, login.set} {credential} />
<Confirm
	bind:open={dropSource.get, dropSource.set}
	title="Delete {source?.name}?"
	verb="Delete"
	work={() => call('sources.remove', { id: source!.id })}
>
	<p>
		{#if source?.devices}Its {f.switches(source.devices)} go with it, and everything PRISM has read from them: configurations,
			history and findings. This cannot be undone.{:else}It has no switches.{/if}
	</p>
	<p class="muted">Nothing changes on the switches or in Catalyst Center. The audit log stays.</p>
</Confirm>
<Confirm
	bind:open={dropLogin.get, dropLogin.set}
	title="Delete {credential?.name}?"
	verb="Delete"
	work={() => call('credentials.remove', { id: credential!.id })}
>
	<p>
		{#if credential?.usedBy}{f.plural(credential.usedBy, 'source or switch uses', 'sources and switches use')} it.
			PRISM cannot log in there until you choose another.{:else}Nothing uses it.{/if}
	</p>
</Confirm>

<style>
	.wide {
		width: 34%;
	}
	.line {
		display: block;
	}
	strong {
		font-weight: 600;
	}
	.actions {
		text-align: right;
		white-space: nowrap;
	}
	.note:hover {
		background: none !important;
	}
	.look {
		margin-top: 8px;
	}
	.row .look {
		margin-top: 0;
	}
</style>
