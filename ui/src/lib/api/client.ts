/**
 * How the interface talks to the engine: over Tauri's IPC in the desktop app, over
 * loopback HTTP in a browser. Everything else in the interface only knows `call`.
 */
import { Channel, invoke } from '@tauri-apps/api/core';
import type { Api, Code, EngineEvent, ExportFile, ExportInput, Failure } from './types.ts';

export class ApiError extends Error {
	readonly code: Code;
	readonly hint: string | null;
	readonly detail: string | null;
	readonly reference: string | null;

	constructor(f: Failure) {
		super(f.message);
		this.name = 'ApiError';
		this.code = f.code;
		this.hint = f.hint;
		this.detail = f.detail;
		this.reference = f.reference;
	}

	/** Whatever was thrown, as something a person can read. */
	static from(e: unknown): ApiError {
		if (e instanceof ApiError) return e;
		if (typeof e === 'object' && e !== null && 'code' in e && 'message' in e)
			return new ApiError(e as Failure);
		return new ApiError({
			code: 'internal',
			message: 'Something in the interface went wrong.',
			hint: 'Reload the window. If it happens again, note what you did.',
			detail: e instanceof Error ? `${e.name}: ${e.message}` : String(e),
			reference: null
		});
	}
}

export type Method = keyof Api;
export type Input<M extends Method> = Api[M]['in'];
export type Output<M extends Method> = Api[M]['out'];
type Args<M extends Method> = Input<M> extends null ? [] : [input: Input<M>];

interface Transport {
	send(method: string, input: unknown): Promise<unknown>;
	listen(event: (e: EngineEvent) => void, connected: (yes: boolean) => void): void;
	save(input: ExportInput): Promise<string | null>;
	backup(passphrase: string, current: string | null): Promise<string | null>;
}

const desktop: Transport = {
	async send(method, input) {
		try {
			return await invoke('rpc', { method, input });
		} catch (e) {
			throw ApiError.from(e);
		}
	},
	listen(event, connected) {
		const channel = new Channel<EngineEvent>(event);
		// It only fails while the data cannot be opened, for example because another PRISM has it.
		const open = () =>
			invoke('listen', { channel }).then(
				() => connected(true),
				() => {
					connected(false);
					setTimeout(open, 1500);
				}
			);
		void open();
	},
	async save(input) {
		try {
			return await invoke<string | null>('save_export', { input });
		} catch (e) {
			throw ApiError.from(e);
		}
	},
	async backup(passphrase, current) {
		try {
			return await invoke<string | null>('save_backup', { passphrase, current });
		} catch (e) {
			throw ApiError.from(e);
		}
	}
};

/**
 * `prism serve` prints an address that ends in `#token=…`. Keep the token and take it out of the
 * address. Not in a cookie: a browser sends those to every program that listens on this computer.
 */
export function keepToken() {
	const token = /^#token=([\w-]+)$/.exec(location.hash)?.[1];
	if (!token) return;
	localStorage.setItem('prism-token', token);
	history.replaceState(history.state, '', location.pathname + location.search);
}
const headers = () => ({ 'x-prism-token': localStorage.getItem('prism-token') ?? '' });

/** The connection broke, before or in the middle of an answer. */
function gone(): never {
	throw new ApiError({
		code: 'unreachable',
		message: 'PRISM is not running.',
		hint: 'Start it again. This page reconnects on its own.',
		detail: null,
		reference: null
	});
}

const post = (path: string, input: unknown) =>
	fetch(path, { method: 'POST', headers: headers(), body: JSON.stringify(input) }).catch(gone);

function download(content: Blob, name: string) {
	const link = document.createElement('a');
	link.href = URL.createObjectURL(content);
	link.download = name;
	link.click();
	setTimeout(() => URL.revokeObjectURL(link.href), 10_000);
	return name;
}

const web: Transport = {
	async send(method, input) {
		const response = await post(`/rpc/${method}`, input);
		const text = await response.text().catch(gone);
		let body: unknown;
		try {
			body = JSON.parse(text);
		} catch {
			throw new ApiError({
				code: 'internal',
				message: text || `The answer was ${response.status}.`,
				hint: null,
				detail: null,
				reference: null
			});
		}
		if (!response.ok) throw ApiError.from(body);
		return body;
	},
	listen(event, connected) {
		// An `EventSource` cannot send the header.
		const read = async () => {
			const response = await fetch('/events', { headers: headers() });
			if (!response.ok || !response.body) return;
			connected(true);
			const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
			for (let rest = ''; ;) {
				const { done, value } = await reader.read();
				if (done) return;
				const lines = (rest + value).split('\n');
				rest = lines.pop() ?? '';
				for (const line of lines)
					if (line.startsWith('data: ')) event(JSON.parse(line.slice(6)) as EngineEvent);
			}
		};
		void (async () => {
			for (;;) {
				await read().catch(() => {});
				connected(false);
				await new Promise((again) => setTimeout(again, 1500));
			}
		})();
	},
	async save(input) {
		const file = (await web.send('exports.build', input)) as ExportFile;
		const bytes = Uint8Array.from(atob(file.base64), (c) => c.charCodeAt(0));
		return download(new Blob([bytes], { type: file.mime }), file.name);
	},
	async backup(passphrase, current) {
		const response = await post('/backup', { passphrase, current });
		if (!response.ok) throw ApiError.from(await response.json().catch(gone));
		return download(
			await response.blob().catch(gone),
			`PRISM ${new Date().toLocaleDateString('sv')}.prism-backup`
		);
	}
};

export const isDesktop = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
const transport = isDesktop ? desktop : web;

/** Ask the engine something. Fails with an `ApiError`. */
export function call<M extends Method>(method: M, ...[input]: Args<M>): Promise<Output<M>> {
	return transport.send(method, input ?? null) as Promise<Output<M>>;
}

export const listen = transport.listen;

/** Make a file and let the person choose where it goes. `null` if they changed their mind. */
export const saveExport = transport.save;

/** Everything in one encrypted file. `null` if they changed their mind. */
export const saveBackup = transport.backup;

/**
 * Let the person pick a backup and put it in place of everything here. Only in the desktop app.
 * The page has to load again afterwards. Says when the backup was made, `null` if they changed
 * their mind.
 */
export async function restoreBackup(passphrase: string): Promise<string | null> {
	try {
		return await invoke<string | null>('restore_backup', { passphrase });
	} catch (e) {
		throw ApiError.from(e);
	}
}

/** Links from devices and documents open outside PRISM. */
export function openLink(url: string) {
	if (!/^https?:\/\//i.test(url)) return;
	if (isDesktop) void invoke('plugin:opener|open_url', { url }).catch(() => {});
	else window.open(url, '_blank', 'noopener,noreferrer');
}

export const writeClipboard = (text: string): Promise<void> =>
	isDesktop ? invoke('plugin:clipboard-manager|write_text', { text }) : navigator.clipboard.writeText(text);

export const readClipboard = (): Promise<string> =>
	isDesktop ? invoke('plugin:clipboard-manager|read_text') : navigator.clipboard.readText();
