<script lang="ts">
	import type { PortSettings } from '#lib/api/types.ts';
	import type { Snippet } from 'svelte';

	/** Tick what should change. Everything else on the port stays the way it is. */
	let { settings = $bindable() }: { settings: PortSettings } = $props();
	const id = $props.id();

	const START: Required<{ [K in keyof PortSettings]: NonNullable<PortSettings[K]> }> = {
		description: '',
		enabled: true,
		mode: 'access',
		accessVlan: 1,
		voiceVlan: 0,
		speed: 'auto',
		duplex: 'auto',
		poe: true,
		portfast: true,
		bpduGuard: true
	};
	const on = (key: keyof PortSettings) => settings[key] !== undefined && settings[key] !== null;
	function toggle(key: keyof PortSettings) {
		const next = { ...settings };
		if (on(key)) delete next[key];
		else Object.assign(next, { [key]: START[key] });
		settings = next;
	}
	const set = (change: PortSettings) => (settings = { ...settings, ...change });
	const number = (e: Event) => Math.round(Number((e.currentTarget as HTMLInputElement).value) || 0);
	const text = (e: Event) => (e.currentTarget as HTMLInputElement | HTMLSelectElement).value;
</script>

{#snippet line(key: keyof PortSettings, label: string, control: Snippet)}
	<div class={['line', { on: on(key) }]}>
		<label>
			<input type="checkbox" checked={on(key)} onchange={() => toggle(key)} />
			<span id="{id}-{key}">{label}</span>
		</label>
		{#if on(key)}{@render control()}{:else}<span class="faint small">stays as it is</span>{/if}
	</div>
{/snippet}

{#snippet yes(key: 'enabled' | 'poe' | 'portfast' | 'bpduGuard')}
	<select
		class="input"
		aria-labelledby="{id}-{key}"
		value={settings[key] ? 'on' : 'off'}
		onchange={(e) => set({ [key]: text(e) === 'on' })}
	>
		<option value="on">On</option>
		<option value="off">Off</option>
	</select>
{/snippet}

<div class="form">
	{#snippet description()}
		<input
			class="input"
			aria-labelledby="{id}-description"
			placeholder="Empty removes the description"
			maxlength="200"
			value={settings.description}
			oninput={(e) => set({ description: text(e) })}
		/>
	{/snippet}
	{@render line('description', 'Description', description)}
	{#snippet enabled()}{@render yes('enabled')}{/snippet}
	{@render line('enabled', 'Port', enabled)}
	{#snippet mode()}
		<select
			class="input"
			aria-labelledby="{id}-mode"
			value={settings.mode}
			onchange={(e) => set({ mode: text(e) as 'access' | 'trunk' })}
		>
			<option value="access">Access</option>
			<option value="trunk">Trunk</option>
		</select>
	{/snippet}
	{@render line('mode', 'Mode', mode)}
	{#snippet access()}
		<input
			class="input"
			type="number"
			min="1"
			max="4094"
			aria-labelledby="{id}-accessVlan"
			value={settings.accessVlan}
			oninput={(e) => set({ accessVlan: number(e) })}
		/>
	{/snippet}
	{@render line('accessVlan', 'VLAN', access)}
	{#snippet voice()}
		<input
			class="input"
			type="number"
			min="0"
			max="4094"
			aria-labelledby="{id}-voiceVlan"
			title="0 removes the voice VLAN"
			value={settings.voiceVlan}
			oninput={(e) => set({ voiceVlan: number(e) })}
		/>
	{/snippet}
	{@render line('voiceVlan', 'Voice VLAN (0 for none)', voice)}
	{#snippet speed()}
		<select
			class="input"
			aria-labelledby="{id}-speed"
			value={settings.speed}
			onchange={(e) => set({ speed: text(e) })}
		>
			<option value="auto">Automatic</option>
			<option value="10">10 Mb/s</option>
			<option value="100">100 Mb/s</option>
			<option value="1000">1 Gb/s</option>
			<option value="2500">2.5 Gb/s</option>
			<option value="5000">5 Gb/s</option>
			<option value="10000">10 Gb/s</option>
			<option value="25000">25 Gb/s</option>
		</select>
	{/snippet}
	{@render line('speed', 'Speed', speed)}
	{#snippet duplex()}
		<select
			class="input"
			aria-labelledby="{id}-duplex"
			value={settings.duplex}
			onchange={(e) => set({ duplex: text(e) as 'auto' | 'full' | 'half' })}
		>
			<option value="auto">Automatic</option>
			<option value="full">Full</option>
			<option value="half">Half</option>
		</select>
	{/snippet}
	{@render line('duplex', 'Duplex', duplex)}
	{#snippet poe()}{@render yes('poe')}{/snippet}
	{@render line('poe', 'Power over Ethernet', poe)}
	{#snippet portfast()}{@render yes('portfast')}{/snippet}
	{@render line('portfast', 'PortFast', portfast)}
	{#snippet guard()}{@render yes('bpduGuard')}{/snippet}
	{@render line('bpduGuard', 'BPDU guard', guard)}
</div>

<style>
	.form {
		display: grid;
		border: 1px solid var(--line);
		border-radius: var(--r);
	}
	.line {
		display: grid;
		grid-template-columns: 220px minmax(0, 1fr);
		align-items: center;
		gap: 12px;
		min-height: 42px;
		padding: 4px 12px;
	}
	.line + .line {
		border-top: 1px solid var(--line);
	}
	label {
		display: flex;
		align-items: center;
		gap: 10px;
		cursor: pointer;
	}
	.line:not(.on) label {
		color: var(--muted);
	}
	select.input,
	input[type='number'] {
		max-width: 180px;
	}
</style>
