<script lang="ts">
	import { untrack } from 'svelte';
	import { call } from '#lib/api/client.ts';
	import type { CertificateInfo, Source, TlsPolicy } from '#lib/api/types.ts';
	import * as f from '#lib/format.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import { action } from '#lib/state/live.svelte.ts';
	import Choice from '#lib/ui/Choice.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import State from '#lib/ui/State.svelte';
	import CredentialPick from './CredentialPick.svelte';

	/**
	 * A Catalyst Center. Its certificate is looked at before any password is sent: one that
	 * this computer does not trust has to be recognized by a person.
	 */
	let { open = $bindable(), source }: { open: boolean; source?: Source } = $props();
	let name = $state('');
	let address = $state('');
	let tls = $state.raw<TlsPolicy>({ kind: 'system' });
	let seen = $state.raw<CertificateInfo>();
	/** This computer trusts the certificate without any help. */
	let vouched = $state(false);
	let how = $state<'pinned' | 'ca'>('pinned');
	let pem = $state('');
	let api = $state<ReturnType<typeof CredentialPick>>();
	let cli = $state<ReturnType<typeof CredentialPick>>();

	$effect(() => {
		if (!open) return;
		save.clear();
		look.clear();
		name = source?.name ?? '';
		address = source?.url ?? '';
		tls = source?.tls ?? { kind: 'system' };
		seen = undefined;
		vouched = false;
		pem = '';
		how = 'pinned';
		// Whoever comes because of the certificate sees it first.
		if (doubtful) untrack(() => void look.run());
	});

	const url = $derived.by(() => {
		try {
			return new URL(address.includes('://') ? address : `https://${address}`);
		} catch {
			return undefined;
		}
	});
	/** The trust ends, or the server shows another certificate than before. */
	const doubtful = $derived(!!source?.confirmBy || source?.lastError?.code === 'tls');
	const known = $derived(source?.url === url?.origin);
	/** Asked again when the address changes, because it is another server then. */
	const decided = $derived(tls.kind !== 'system' && known && !doubtful);

	/** Fetches the certificate, and says whether nobody has to look at it. */
	async function inspect(at: URL): Promise<boolean> {
		seen = undefined;
		const c = await call('sources.inspect', {
			host: at.hostname.replace(/^\[|\]$/g, ''),
			port: Number(at.port) || 443
		});
		// Somebody typed another address in the meantime.
		if (url?.origin !== at.origin) return false;
		vouched = c.trusted;
		if (c.trusted) tls = { kind: 'system' };
		else seen = c;
		return c.trusted;
	}
	const look = action(async () => url && (await inspect(url)));

	const save = action(async () => {
		if (!url) return;
		let policy: TlsPolicy = tls;
		if (seen) policy = how === 'ca' ? { kind: 'ca', pem } : { kind: 'pinned', sha256: seen.sha256 };
		else if (!decided) {
			if (!(await inspect(url))) return;
			policy = { kind: 'system' };
		}
		const title = name.trim() || url.hostname;
		const apiCredential = await api!.settle(title);
		const cliCredential = (await cli!.settle(`${title}, switches`)) ?? apiCredential;
		const id = await call('sources.save', {
			id: source?.id ?? null,
			name: title,
			kind: 'catalyst',
			url: url.origin,
			tls: policy,
			apiCredential,
			cliCredential
		});
		open = false;
		// Whoever has just decided to trust it wants to connect. What failed before is tried again too.
		if (!source || seen || policy.kind !== source.tls.kind || source.lastError) {
			const job = await call('sources.sync', { id });
			app.toast({
				tone: 'plain',
				title: `Reading the inventory of ${title}`,
				action: { label: 'Follow it', href: `/activity?job=${job.id}` }
			});
		}
	});
	async function file(e: Event & { currentTarget: HTMLInputElement }) {
		const chosen = e.currentTarget.files?.[0];
		if (chosen) pem = await chosen.text();
	}
	const groups = (hex: string) =>
		hex
			.toUpperCase()
			.match(/.{1,2}/g)
			?.join(':') ?? hex;
</script>

<Dialog bind:open title={source ? `Change ${source.name}` : 'Connect Catalyst Center'} width={560}>
	<form
		class="stack wide"
		autocomplete="off"
		onsubmit={(e) => {
			e.preventDefault();
			void save.run();
		}}
	>
		<div class="two">
			<Field label="Address" error={address && !url ? 'This is not an address.' : undefined}>
				{#snippet children({ id })}
					<input
						{id}
						class="input"
						required
						spellcheck="false"
						placeholder="catalyst.example.com"
						value={address}
						oninput={(e) => {
							address = e.currentTarget.value;
							seen = undefined;
							vouched = false;
						}}
					/>
				{/snippet}
			</Field>
			<Field label="Name" optional>
				{#snippet children({ id })}<input
						{id}
						class="input"
						maxlength="80"
						placeholder={url?.hostname}
						bind:value={name}
					/>{/snippet}
			</Field>
		</div>
		<CredentialPick
			bind:this={api}
			stored={source?.apiCredential}
			label="Login for Catalyst Center"
			hint="An account that may read the inventory is enough."
		/>
		<CredentialPick
			bind:this={cli}
			stored={source?.cliCredential}
			label="Login for its switches"
			none="The same"
			enable
			hint="PRISM reads the switches itself, over SSH."
		/>

		{#if seen}
			<section class="cert stack">
				<h3>Is this your Catalyst Center?</h3>
				<p>
					This computer does not trust its certificate{seen.selfSigned
						? ', because the server issued it to itself'
						: ''}. Compare it with the one Catalyst Center shows under System, Certificates.
				</p>
				{#if tls.kind === 'pinned' && known}
					{#if tls.sha256 === seen.sha256}
						<State tone="quiet" label="It is the certificate PRISM has trusted so far." />
					{:else}
						<State tone="warn" label="It is not the certificate PRISM has trusted so far." />
					{/if}
				{/if}
				<dl class="facts small">
					<dt>Issued to</dt>
					<dd>{seen.subject}</dd>
					<dt>Issued by</dt>
					<dd>{seen.issuer}</dd>
					<dt>Valid until</dt>
					<dd class={{ critical: seen.expired }}>{f.date(seen.notAfter)}{seen.expired ? ', expired' : ''}</dd>
					<dt>SHA-256</dt>
					<dd class="mono print">{groups(seen.sha256)}</dd>
				</dl>
				<Choice
					bind:value={how}
					label="How to trust it"
					options={[
						{ value: 'pinned', label: 'Trust exactly this certificate' },
						{ value: 'ca', label: 'Trust our own authority' }
					]}
				/>
				{#if how === 'ca'}
					<Field
						label="Certificate of the authority"
						hint="PEM. A renewed server certificate is trusted without asking again."
					>
						{#snippet children({ id, described })}
							<textarea
								{id}
								class="input mono"
								rows="4"
								required
								spellcheck="false"
								aria-describedby={described}
								placeholder="-----BEGIN CERTIFICATE-----"
								bind:value={pem}></textarea>
						{/snippet}
					</Field>
					<label class="btn small file">
						Choose a file<input class="sr" type="file" accept=".pem,.crt,.cer" onchange={file} />
					</label>
				{:else}
					<p class="muted small">
						PRISM asks again when the certificate is renewed, and after a year in any case.
					</p>
				{/if}
			</section>
		{:else if decided}
			<p class="muted small row">
				<span class="grow">
					{tls.kind === 'pinned'
						? `Only one certificate is trusted, by its fingerprint${tls.until ? `, until ${f.date(tls.until)}` : ''}.`
						: 'Certificates of your own authority are trusted.'}
				</span>
				<button class="btn quiet small" type="button" aria-busy={look.busy} onclick={() => look.run()}>
					Look at the certificate again
				</button>
			</p>
		{:else if vouched}
			<p class="muted small">This computer trusts its certificate without any help.</p>
		{/if}
		<Problem error={save.error ?? look.error} compact />
		<div>
			<button class="btn primary" type="submit" aria-busy={save.busy || look.busy}>
				{seen ? 'Trust and connect' : source ? 'Save' : 'Connect'}
			</button>
		</div>
	</form>
</Dialog>

<style>
	.two {
		display: grid;
		grid-template-columns: 3fr 2fr;
		gap: 14px;
	}
	.cert {
		padding: 12px 14px;
		border: 1px solid color-mix(in srgb, var(--warn) 60%, var(--line));
		border-radius: var(--r);
	}
	.print {
		overflow-wrap: anywhere;
	}
	.file {
		justify-self: start;
	}
</style>
