<script lang="ts">
	import ArrowUp from '@lucide/svelte/icons/arrow-up';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import Circle from '@lucide/svelte/icons/circle';
	import Copy from '@lucide/svelte/icons/copy';
	import Ellipsis from '@lucide/svelte/icons/ellipsis';
	import KeyRound from '@lucide/svelte/icons/key-round';
	import Plus from '@lucide/svelte/icons/plus';
	import Search from '@lucide/svelte/icons/search';
	import X from '@lucide/svelte/icons/x';
	import { writeClipboard } from '#lib/api/client.ts';
	import * as f from '#lib/format.ts';
	import { app } from '#lib/state/app.svelte.ts';
	import Menu from '#lib/ui/Menu.svelte';
	import Problem from '#lib/ui/Problem.svelte';
	import Screen from './Screen.svelte';
	import { terminals } from './terminals.svelte.ts';

	/** The open terminals, one tab each. */
	let { onhide }: { onhide?: () => void } = $props();

	const tab = $derived(terminals.current);
	const security = $derived(tab?.info?.security);
	let finding = $state(false);
	let text = $state('');

	function copyAll() {
		void writeClipboard(terminals.text(terminals.active)).then(
			() => app.toast({ tone: 'good', title: 'The whole session is in the clipboard' }),
			(e) => app.fail(e)
		);
	}
	function done() {
		finding = false;
		terminals.find(terminals.active, '');
		terminals.focus(terminals.active);
	}
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
	class="terminals"
	onkeydown={(e) => {
		if (e.ctrlKey && e.key.toLowerCase() === 'f' && tab?.info) {
			e.preventDefault();
			finding = true;
		}
	}}
>
	<div class="strip">
		<ul class="tabs" aria-label="Terminals">
			{#each terminals.tabs as t (t.key)}
				<li class={['tab', { on: t.key === terminals.active }]}>
					<button
						type="button"
						class="show"
						aria-current={t.key === terminals.active}
						onclick={() => terminals.show(t.key)}
						onauxclick={(e) => e.button === 1 && terminals.close(t.key)}
					>
						<span class="dot {t.error ? 'bad' : t.ended ? 'off' : t.connecting ? 'busy' : 'ok'}"></span>
						<span class="mono clip">{t.title}</span>
						{#if t.error || t.ended}<span class="sr">{t.error ? 'failed' : 'ended'}</span>{/if}
					</button>
					<button
						type="button"
						class="shut"
						aria-label="Close {t.title}"
						onclick={() => terminals.close(t.key)}
					>
						<X size={13} />
					</button>
				</li>
			{/each}
		</ul>
		<button
			class="btn quiet small icon"
			type="button"
			aria-label="New terminal"
			title="New terminal"
			onclick={() => (terminals.asking = true)}
		>
			<Plus size={16} />
		</button>
		<span class="grow"></span>
		{#if tab?.info}
			{#if tab.info.recording && !tab.ended}
				<span class="small muted rec">
					<Circle size={9} fill="var(--critical)" stroke="none" aria-hidden="true" />Recording
				</span>
			{/if}
			{#if security}
				<span
					class="small {security.posture === 'weak' ? 'serious' : 'muted'}"
					title="{security.kex}, {security.hostKey}, {security.cipher}"
				>
					{f.POSTURE[security.posture]}
				</span>
			{/if}
			{#if tab.info.hasEnable && !tab.ended}
				<button
					class="btn quiet small"
					type="button"
					title="Types the stored enable secret"
					onclick={() => terminals.enable(tab.key)}
				>
					<KeyRound size={14} />Enable secret
				</button>
			{/if}
			<button
				class="btn quiet small icon"
				type="button"
				aria-label="Find"
				title="Find (Ctrl F)"
				aria-pressed={finding}
				onclick={() => (finding ? done() : (finding = true))}
			>
				<Search size={15} />
			</button>
			<Menu label="More" class="btn quiet small icon">
				{#snippet button()}<Ellipsis size={16} />{/snippet}
				<button type="button" onclick={copyAll}><Copy size={14} />Copy everything</button>
				<button type="button" onclick={() => terminals.clear(tab.key)}>Clear the screen</button>
				<hr />
				<button type="button" data-keep onclick={() => terminals.zoom(1)}>Larger text</button>
				<button type="button" data-keep onclick={() => terminals.zoom(-1)}>Smaller text</button>
				{#if tab.target?.kind === 'device'}
					<hr />
					<a href="/devices/{tab.target.deviceId}">Open device page</a>
					<button
						type="button"
						onclick={() =>
							tab.target?.kind === 'device' && terminals.openDevice(tab.target.deviceId, tab.title, true)}
					>
						Second session
					</button>
				{/if}
			</Menu>
		{/if}
		{#if onhide}
			<button
				class="btn quiet small icon"
				type="button"
				aria-label="Hide the panel"
				title="Hide the panel (Ctrl `)"
				onclick={onhide}
			>
				<ChevronDown size={16} />
			</button>
		{/if}
	</div>
	<div class="stage">
		{#if tab?.info}
			<Screen tab={tab.key} />
			{#if finding}
				<form
					class="find"
					onsubmit={(e) => {
						e.preventDefault();
						terminals.find(tab.key, text);
					}}
				>
					<!-- svelte-ignore a11y_autofocus -->
					<input
						class="input"
						autofocus
						placeholder="Find in this session"
						aria-label="Find in this session"
						bind:value={text}
						oninput={() => terminals.find(tab.key, text)}
						onkeydown={(e) => {
							if (e.key === 'Escape') done();
						}}
					/>
					<button
						class="btn quiet small icon"
						type="button"
						aria-label="Previous"
						onclick={() => terminals.find(tab.key, text, true)}
					>
						<ArrowUp size={15} />
					</button>
					<button class="btn quiet small icon" type="button" aria-label="Close" onclick={done}>
						<X size={15} />
					</button>
				</form>
			{/if}
		{:else if tab?.error}
			<div class="note">
				<Problem error={tab.error}>
					<div class="row" style:margin-top="10px">
						<button class="btn small" type="button" onclick={() => terminals.again(tab.key)}>
							Try again
						</button>
						{#if tab.error.code === 'auth-failed'}
							<button class="btn small" type="button" onclick={() => terminals.otherLogin(tab.key)}>
								Use another login
							</button>
						{/if}
						<button class="btn quiet small" type="button" onclick={() => terminals.close(tab.key)}>
							Close
						</button>
					</div>
				</Problem>
			</div>
		{:else if tab}
			<p class="note muted">Connecting to {tab.title}</p>
		{:else}
			<div class="note">
				<p class="muted">No terminal is open.</p>
				<button class="btn" type="button" onclick={() => (terminals.asking = true)}>New terminal</button>
			</div>
		{/if}
	</div>
</div>

<style>
	.terminals {
		display: flex;
		flex-direction: column;
		height: 100%;
		min-height: 0;
	}
	.strip {
		display: flex;
		align-items: center;
		gap: 4px;
		flex: none;
		height: 36px;
		padding: 0 8px 0 6px;
		border-bottom: 1px solid var(--line);
	}
	.tabs {
		display: flex;
		align-items: center;
		gap: 2px;
		min-width: 0;
		overflow-x: auto;
		scrollbar-width: none;
	}
	.tab {
		display: flex;
		align-items: center;
		flex: none;
		max-width: 220px;
		height: 27px;
		border-radius: var(--r);
		color: var(--muted);
	}
	.tab:hover {
		background: var(--wash);
	}
	.tab.on {
		color: var(--ink);
		background: var(--press);
	}
	.show {
		display: flex;
		align-items: center;
		gap: 8px;
		min-width: 0;
		height: 100%;
		padding: 0 4px 0 10px;
		font-size: 13px;
	}
	.shut {
		display: grid;
		place-items: center;
		flex: none;
		width: 20px;
		height: 20px;
		margin-right: 4px;
		border-radius: 3px;
		color: var(--faint);
	}
	.shut:hover {
		color: var(--ink);
		background: var(--press);
	}
	.dot {
		flex: none;
		width: 7px;
		height: 7px;
		border-radius: 50%;
		background: var(--good);
	}
	.dot.busy {
		background: var(--focus);
	}
	.dot.off {
		background: none;
		box-shadow: inset 0 0 0 1.5px var(--faint);
	}
	.dot.bad {
		border-radius: 1px;
		background: var(--critical);
	}
	.rec {
		display: inline-flex;
		align-items: center;
		gap: 5px;
	}
	.strip > .small {
		padding: 0 6px;
		white-space: nowrap;
	}
	.stage {
		position: relative;
		flex: 1;
		min-height: 0;
		background: var(--well);
	}
	.note {
		display: grid;
		justify-items: start;
		gap: 12px;
		max-width: 620px;
		padding: 18px 20px;
	}
	.find {
		position: absolute;
		top: 8px;
		right: 18px;
		z-index: 5;
		display: flex;
		align-items: center;
		gap: 4px;
		padding: 6px;
		border-radius: var(--r-lg);
		background: var(--raised);
		box-shadow: var(--shadow);
	}
	.find .input {
		width: 230px;
	}
</style>
