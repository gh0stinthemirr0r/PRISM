/**
 * Open terminals. They live here and not in a component, so a session survives moving
 * between pages, between the panel and the terminal page, and reloading the window.
 */
import '@xterm/xterm/css/xterm.css';
import { FitAddon } from '@xterm/addon-fit';
import { SearchAddon } from '@xterm/addon-search';
import { WebLinksAddon } from '@xterm/addon-web-links';
import { WebglAddon } from '@xterm/addon-webgl';
import { Terminal, type ITheme } from '@xterm/xterm';
import { ApiError, call, openLink, readClipboard, writeClipboard } from '#lib/api/client.ts';
import type {
	EngineEvent,
	LineWarning,
	TerminalInfo,
	TerminalSettings,
	TerminalTarget
} from '#lib/api/types.ts';
import { app } from '#lib/state/app.svelte.ts';
import { highlighter } from './highlight.ts';

export interface Tab {
	/** Stable while a connection is being made, broken and made again. */
	key: number;
	title: string;
	target: TerminalTarget | null;
	info: TerminalInfo | null;
	connecting: boolean;
	error: ApiError | null;
	/** Why the session ended. Its text stays readable. */
	ended: string | null;
}

interface Screen {
	term: Terminal;
	fit: FitAddon;
	search: SearchAddon;
	element: HTMLDivElement;
	webgl: WebglAddon | null;
	paint: (text: string) => string;
	decoder: TextDecoder;
	/** How many bytes are on the screen already. */
	at: number;
	/** Output that came before what it follows, while the gap is being filled. */
	early: { at: number; data: Uint8Array }[];
	attaching: boolean;
	queue: string;
	sending: boolean;
}

export interface Paste {
	key: number;
	text: string;
	lines: string[];
	warnings: LineWarning[];
}

const MONO = "'Ubuntu Sans Mono Variable', 'Ubuntu Sans Mono', Consolas, monospace";
const decode = (base64: string) => Uint8Array.from(atob(base64), (c) => c.charCodeAt(0));

function theme(): ITheme {
	const light = document.documentElement.dataset.theme === 'light';
	const css = getComputedStyle(document.documentElement);
	const v = (name: string) => css.getPropertyValue(name).trim();
	const [black, white] = light ? ['#16191d', '#6b747d'] : ['#22272c', '#c5cbd1'];
	const colors = light
		? {
				red: '#b3261e',
				green: '#006c10',
				yellow: '#775000',
				blue: '#1b64be',
				magenta: '#8a2f8a',
				cyan: '#00697a'
			}
		: {
				red: '#ff8f8a',
				green: '#5fcf62',
				yellow: '#f5c04a',
				blue: '#7fb6f5',
				magenta: '#d9a0e8',
				cyan: '#5cc8d6'
			};
	return {
		background: v('--well'),
		foreground: v('--ink'),
		cursor: v('--ink'),
		cursorAccent: v('--well'),
		selectionBackground: light ? '#1b64be40' : '#6aabf155',
		scrollbarSliderBackground: light ? '#16191d26' : '#ffffff26',
		scrollbarSliderHoverBackground: light ? '#16191d40' : '#ffffff40',
		black,
		white,
		...colors,
		brightBlack: v('--faint'),
		brightWhite: v('--ink'),
		brightRed: colors.red,
		brightGreen: colors.green,
		brightYellow: colors.yellow,
		brightBlue: colors.blue,
		brightMagenta: colors.magenta,
		brightCyan: colors.cyan
	};
}

class Terminals {
	tabs = $state<Tab[]>([]);
	active = $state(0);
	docked = $state(false);
	height = $state(Number(localStorage.getItem('prism-dock')) || 300);
	/** Text that waits for a second look before it is sent. */
	paste = $state.raw<Paste>();
	/** The dialog that asks where to connect to. */
	asking = $state(false);
	/** Where that dialog starts, when the address is known and only the login is not. */
	suggested = $state.raw<{ host: string; port: number }>();
	current = $derived(this.tabs.find((t) => t.key === this.active));

	#screens = new Map<number, Screen>();
	#next = 0;
	#settings: TerminalSettings = {
		fontSize: 14,
		scrollback: 10_000,
		copyOnSelect: false,
		rightClickPaste: true,
		record: false
	};

	async start() {
		app.onTerminal((e) => this.#receive(e));
		// Without the font, the first screen would be measured with the wrong letters.
		await Promise.all([this.configure(), document.fonts.load(`14px ${MONO}`)]);
		await this.recover();
	}

	/** Pick up sessions that are open in the engine, after a reload or an unlock. */
	async recover() {
		try {
			for (const info of await call('terminals.list')) {
				if (this.tabs.some((t) => t.info?.id === info.id)) continue;
				this.#add({
					title: info.title,
					target: info.deviceId === null ? null : { kind: 'device', deviceId: info.deviceId },
					info,
					connecting: false,
					ended: info.closed ? 'This session has ended.' : null
				});
			}
			this.active ||= this.tabs[0]?.key ?? 0;
		} catch {
			// Locked. Asked again after unlocking.
		}
	}

	async configure() {
		try {
			this.#settings = (await call('settings.get')).terminal;
		} catch {
			return;
		}
		for (const s of this.#screens.values()) {
			s.term.options.fontSize = this.#settings.fontSize;
			s.term.options.scrollback = this.#settings.scrollback;
			this.#fit(s);
		}
	}

	retheme() {
		for (const s of this.#screens.values()) s.term.options.theme = theme();
	}

	toggleDock() {
		this.docked = !this.docked;
		if (this.docked && this.tabs.length === 0) this.asking = true;
	}

	resizeDock(height: number) {
		this.height = Math.round(Math.max(140, Math.min(height, innerHeight - 220)));
		localStorage.setItem('prism-dock', String(this.height));
	}

	#add(t: Partial<Tab>): Tab {
		const tab: Tab = {
			key: ++this.#next,
			title: '',
			target: null,
			info: null,
			connecting: true,
			error: null,
			ended: null,
			...t
		};
		this.tabs.push(tab);
		return this.tabs.at(-1)!;
	}

	/** Go to a device's terminal, or open one. */
	openDevice(deviceId: number, title = 'Connecting', another = false) {
		const known = this.tabs.find(
			(t) => t.target?.kind === 'device' && t.target.deviceId === deviceId && !t.ended
		);
		if (known && !another) {
			this.show(known.key);
			return Promise.resolve();
		}
		return this.open({ kind: 'device', deviceId }, title);
	}

	async open(target: TerminalTarget, title: string) {
		const tab = this.#add({ title, target });
		this.show(tab.key);
		await this.#connect(tab);
	}

	show(key: number) {
		this.active = key;
		if (!location.pathname.startsWith('/terminal')) this.docked = true;
		setTimeout(() => this.#screens.get(key)?.term.focus());
	}

	async #connect(tab: Tab) {
		if (!tab.target) return;
		tab.connecting = true;
		tab.error = null;
		const size = this.#screens.get(this.active)?.term;
		try {
			const info = await call('terminals.open', {
				target: $state.snapshot(tab.target),
				cols: size?.cols ?? 120,
				rows: size?.rows ?? 32
			});
			tab.info = info;
			tab.title = info.title;
			tab.ended = null;
			const s = this.#screens.get(tab.key);
			if (s) {
				// The same screen goes on below what the last session left there.
				s.at = 0;
				s.early = [];
				void this.#attach(tab.key, s);
			}
			// A password typed for one connection is not kept for the next.
			if (tab.target.kind === 'host') tab.target = { ...tab.target, password: '' };
		} catch (e) {
			tab.error = ApiError.from(e);
		} finally {
			tab.connecting = false;
		}
	}

	async again(key: number) {
		const tab = this.tabs.find((t) => t.key === key);
		if (!tab?.target) return;
		if (tab.info) void call('terminals.close', { id: tab.info.id }).catch(() => {});
		if (tab.target.kind === 'host' && !tab.target.credentialId) {
			this.close(key);
			this.asking = true;
			return;
		}
		tab.info = null;
		await this.#connect(tab);
	}

	/** Ask for another login for the same address, after one was refused. */
	async otherLogin(key: number) {
		const target = this.tabs.find((t) => t.key === key)?.target;
		if (!target || target.kind === 'serial') return;
		try {
			if (target.kind === 'host') this.suggested = { host: target.host, port: target.port ?? 22 };
			else {
				const { device } = await call('devices.get', { id: target.deviceId });
				this.suggested = { host: device.connectHost ?? device.address, port: device.connectPort ?? 22 };
			}
		} catch (e) {
			return app.fail(e);
		}
		this.close(key);
		this.asking = true;
	}

	close(key: number) {
		const at = this.tabs.findIndex((t) => t.key === key);
		const tab = this.tabs[at];
		if (!tab) return;
		if (tab.info) void call('terminals.close', { id: tab.info.id }).catch(() => {});
		this.#forget(key);
		this.tabs.splice(at, 1);
		if (this.active === key) this.active = this.tabs[Math.min(at, this.tabs.length - 1)]?.key ?? 0;
		if (!this.tabs.length) this.docked = false;
	}

	/** Nothing of a session stays in memory while PRISM is locked. It goes on in the engine. */
	lock() {
		for (const key of [...this.#screens.keys()]) this.#forget(key);
		this.tabs = [];
		this.paste = undefined;
		this.asking = false;
	}

	#forget(key: number) {
		const s = this.#screens.get(key);
		s?.term.dispose();
		s?.element.remove();
		this.#screens.delete(key);
	}

	// ── The screen ──────────────────────────────────────────────────────────

	/** Put a terminal's screen into a container. Returns how to take it out again. */
	mount(key: number, into: HTMLElement): () => void {
		const s = this.#screens.get(key) ?? this.#create(key);
		into.append(s.element);
		if (!s.term.element) {
			s.term.open(s.element);
			void this.#attach(key, s);
		}
		try {
			// Browsers allow only a few of these, so only what is visible has one.
			s.webgl = new WebglAddon();
			s.webgl.onContextLoss(() => {
				s.webgl?.dispose();
				s.webgl = null;
			});
			s.term.loadAddon(s.webgl);
		} catch {
			s.webgl = null;
		}
		const watch = new ResizeObserver(() => this.#fit(s));
		watch.observe(into);
		s.term.focus();
		return () => {
			watch.disconnect();
			s.webgl?.dispose();
			s.webgl = null;
			s.element.remove();
		};
	}

	#fit(s: Screen) {
		if (s.element.clientWidth > 40 && s.element.clientHeight > 40) s.fit.fit();
	}

	#create(key: number): Screen {
		const term = new Terminal({
			fontFamily: MONO,
			fontSize: this.#settings.fontSize,
			lineHeight: 1.15,
			scrollback: this.#settings.scrollback,
			theme: theme(),
			cursorBlink: true,
			allowProposedApi: true,
			rightClickSelectsWord: false,
			minimumContrastRatio: 4.5
		});
		const element = document.createElement('div');
		element.style.height = '100%';
		const s: Screen = {
			term,
			element,
			fit: new FitAddon(),
			search: new SearchAddon(),
			webgl: null,
			paint: highlighter(),
			decoder: new TextDecoder(),
			at: 0,
			early: [],
			attaching: false,
			queue: '',
			sending: false
		};
		term.loadAddon(s.fit);
		term.loadAddon(s.search);
		term.loadAddon(new WebLinksAddon((_, url) => openLink(url)));
		term.onData((data) => this.#send(key, s, data));
		term.onResize(({ cols, rows }) => {
			const id = this.#id(key);
			if (id) void call('terminals.resize', { id, cols, rows }).catch(() => {});
		});
		term.onSelectionChange(() => {
			if (this.#settings.copyOnSelect && term.hasSelection())
				void writeClipboard(term.getSelection()).catch(() => {});
		});
		term.attachCustomKeyEventHandler((e) => {
			if (e.type !== 'keydown' || !e.ctrlKey || e.altKey) return true;
			const letter = e.key.toLowerCase();
			// The panel, the search and the palette belong to the window, not to the switch.
			if (e.key === '`' || letter === 'k' || letter === 'f') return false;
			if (letter === 'c' && term.hasSelection()) {
				void writeClipboard(term.getSelection());
				term.clearSelection();
				e.preventDefault();
				return false;
			}
			if (letter === 'v') return false;
			return true;
		});
		element.addEventListener(
			'paste',
			(e) => {
				e.preventDefault();
				e.stopPropagation();
				void this.offer(key, e.clipboardData?.getData('text/plain') ?? '');
			},
			true
		);
		element.addEventListener('contextmenu', (e) => {
			if (!this.#settings.rightClickPaste) return;
			e.preventDefault();
			void readClipboard().then(
				(text) => this.offer(key, text),
				() =>
					app.toast({
						tone: 'warn',
						title: 'The clipboard could not be read',
						detail: 'Paste with Ctrl V instead.'
					})
			);
		});
		this.#screens.set(key, s);
		return s;
	}

	#id(key: number) {
		const tab = this.tabs.find((t) => t.key === key);
		return tab && !tab.ended ? (tab.info?.id ?? 0) : 0;
	}

	/** Keys must arrive in the order they were pressed, so one request goes out at a time. */
	#send(key: number, s: Screen, data: string) {
		s.queue += data;
		if (s.sending) return;
		const id = this.#id(key);
		if (!id) {
			s.queue = '';
			// Enter on a session that has ended starts it again.
			if (data === '\r') void this.again(key);
			return;
		}
		s.sending = true;
		const now = s.queue;
		s.queue = '';
		call('terminals.write', { id, data: now })
			.catch(() => (s.queue = ''))
			.finally(() => {
				s.sending = false;
				if (s.queue) this.#send(key, s, '');
			});
	}

	async #attach(key: number, s: Screen) {
		const id = this.tabs.find((t) => t.key === key)?.info?.id;
		if (!id || s.attaching) return;
		s.attaching = true;
		try {
			const replay = await call('terminals.attach', { id });
			const data = decode(replay.data);
			const start = replay.at - data.length;
			if (s.at < start) {
				// More was missed than the engine remembers.
				if (s.at > 0) s.term.reset();
				s.at = start;
			}
			this.#show(s, start, data);
			for (const e of s.early.sort((a, b) => a.at - b.at)) this.#show(s, e.at, e.data);
			s.early = [];
			this.#fit(s);
			void call('terminals.resize', { id, cols: s.term.cols, rows: s.term.rows }).catch(() => {});
		} catch (e) {
			app.fail(e);
		} finally {
			s.attaching = false;
		}
	}

	/** Show output that starts at byte `at`, without repeating what is there already. */
	#show(s: Screen, at: number, data: Uint8Array) {
		const known = s.at - at;
		if (known >= data.length) return;
		const fresh = known > 0 ? data.subarray(known) : data;
		s.at = at + data.length;
		s.term.write(s.paint(s.decoder.decode(fresh, { stream: true })));
	}

	#receive(e: EngineEvent & { type: 'terminal' | 'terminal-closed' }) {
		const tab = this.tabs.find((t) => t.info?.id === e.id);
		if (!tab) return;
		const s = this.#screens.get(tab.key);
		if (e.type === 'terminal-closed') {
			if (e.reason === null) return;
			tab.ended = e.reason;
			s?.term.write(`\r\n\x1b[90m${e.reason} Press Enter to connect again.\x1b[39m\r\n`);
			return;
		}
		// Not shown yet. The engine keeps it until it is.
		if (!s) return;
		const data = decode(e.data);
		if (s.attaching) s.early.push({ at: e.at, data });
		else if (e.at > s.at) {
			s.early.push({ at: e.at, data });
			void this.#attach(tab.key, s);
		} else this.#show(s, e.at, data);
	}

	// ── Things a person does ────────────────────────────────────────────────

	/** Text from the clipboard. More than one line, or anything risky, gets a second look. */
	async offer(key: number, text: string) {
		const clean = text.replace(/\r\n?/g, '\n').replace(/\n+$/, '');
		if (!clean) return;
		let warnings: LineWarning[];
		try {
			warnings = await call('terminals.inspect', { text: clean });
		} catch (e) {
			return app.fail(e);
		}
		const lines = clean.split('\n');
		if (warnings.length || lines.length > 1) this.paste = { key, text: clean, lines, warnings };
		else this.type(key, clean);
	}

	/** Send text as if it was typed. */
	type(key: number, text: string) {
		const s = this.#screens.get(key);
		if (!s) return;
		this.#send(key, s, text.replace(/\n/g, '\r'));
		s.term.focus();
	}

	enable(key: number) {
		const id = this.#id(key);
		if (id) void call('terminals.enable', { id }).catch((e) => app.fail(e));
		this.#screens.get(key)?.term.focus();
	}

	clear(key: number) {
		this.#screens.get(key)?.term.clear();
	}

	/** Everything on the screen and above it, as text. */
	text(key: number): string {
		const buffer = this.#screens.get(key)?.term.buffer.active;
		if (!buffer) return '';
		const out: string[] = [];
		for (let i = 0; i < buffer.length; i++) {
			const line = buffer.getLine(i);
			const text = line?.translateToString(true) ?? '';
			if (line?.isWrapped && out.length) out[out.length - 1] += text;
			else out.push(text);
		}
		return out.join('\n').trimEnd();
	}

	find(key: number, text: string, back = false) {
		const s = this.#screens.get(key);
		if (!s) return;
		if (!text) return s.search.clearDecorations();
		const options = {
			incremental: !back,
			decorations: {
				matchOverviewRuler: '#fbb315',
				activeMatchColorOverviewRuler: '#f18a59',
				matchBackground: '#6b5210',
				activeMatchBackground: '#9a5a1c'
			}
		};
		if (back) s.search.findPrevious(text, options);
		else s.search.findNext(text, options);
	}

	focus(key: number) {
		this.#screens.get(key)?.term.focus();
	}

	zoom(step: number) {
		this.#settings = {
			...this.#settings,
			fontSize: Math.max(8, Math.min(28, this.#settings.fontSize + step))
		};
		for (const s of this.#screens.values()) {
			s.term.options.fontSize = this.#settings.fontSize;
			this.#fit(s);
		}
	}
}

export const terminals = new Terminals();
