/** What every page shares: who is here, what runs, and what just changed. */
import { SvelteMap } from 'svelte/reactivity';
import { ApiError, call, listen } from '#lib/api/client.ts';
import type { AppStatus, EngineEvent, Job, Theme } from '#lib/api/types.ts';
import { ago } from '#lib/format.ts';

export interface Toast {
	id: number;
	tone: 'plain' | 'good' | 'warn' | 'critical';
	title: string;
	detail?: string;
	action?: { label: string; href: string };
}

type TerminalListener = (e: EngineEvent & { type: 'terminal' | 'terminal-closed' }) => void;

/** Where to follow a job. A change has a page of its own. */
export const whereIs = (job: Job) => (job.plan ? `/changes/${job.plan}` : `/activity?job=${job.id}`);

/** When the backup was made that this window has just put in place. */
export const RESTORED = 'prism-restored';

/** Jobs that announce themselves some other way. */
const QUIET = new Set(['terminal']);

class App {
	status = $state.raw<AppStatus>();
	/** Why the engine could not even be asked. */
	failure = $state.raw<ApiError>();
	connected = $state(true);
	jobs = $state.raw<Job[]>([]);
	toasts = $state.raw<Toast[]>([]);
	running = $derived(this.jobs.filter((j) => j.state === 'running'));

	#ticks = new SvelteMap<string, number>();
	#pending = new Set<string>();
	#timer: ReturnType<typeof setTimeout> | undefined;
	#toast = 0;
	#terminal: TerminalListener = () => {};

	/** Read this in an effect to run it again when `topic` changes. */
	tick(topic: string): number {
		return (this.#ticks.get(topic) ?? 0) + (this.#ticks.get('everything') ?? 0);
	}

	/** Changes come in bursts, one per device. A page refreshes at most twice a second. */
	#changed(topic: string) {
		this.#pending.add(topic);
		if (this.#timer) return;
		this.#timer = setTimeout(() => {
			this.#timer = undefined;
			for (const t of this.#pending) this.#ticks.set(t, (this.#ticks.get(t) ?? 0) + 1);
			this.#pending.clear();
		}, 450);
	}

	async start() {
		await this.refresh();
		listen(
			(e) => this.#receive(e),
			(yes) => {
				// Whatever happened while nobody listened is unknown, so read all of it again.
				if (yes && !this.connected) this.#changed('everything');
				if (yes && (this.failure || !this.connected)) void this.refresh();
				this.connected = yes;
			}
		);
	}

	async refresh() {
		try {
			this.status = await call('app.status');
			this.failure = undefined;
			this.theme(this.status.theme);
			if (this.status.locked || this.status.broken) return;
			this.jobs = await call('jobs.list', { limit: 50 });
			const restored = sessionStorage.getItem(RESTORED);
			if (!restored) return;
			sessionStorage.removeItem(RESTORED);
			this.toast({ tone: 'good', title: 'The backup is restored', detail: `It was made ${ago(restored)}.` });
		} catch (e) {
			this.failure = ApiError.from(e);
		}
	}

	async lock() {
		try {
			await call('app.lock');
		} catch (e) {
			this.fail(e);
		}
	}

	theme(theme: Theme) {
		localStorage.setItem('prism-theme', theme);
		const light =
			theme === 'light' || (theme === 'system' && matchMedia('(prefers-color-scheme: light)').matches);
		document.documentElement.dataset.theme = light ? 'light' : 'dark';
		this.#ticks.set('theme', (this.#ticks.get('theme') ?? 0) + 1);
	}

	onTerminal(f: TerminalListener) {
		this.#terminal = f;
	}

	#receive(e: EngineEvent) {
		switch (e.type) {
			case 'estate':
				return this.#changed('estate');
			case 'plan':
				return this.#changed('plans');
			case 'job':
				return this.#job(e.job);
			case 'terminal':
			case 'terminal-closed':
				return this.#terminal(e);
			case 'lock':
				// Nothing that was on screen stays in memory behind the lock.
				this.jobs = [];
				this.toasts = [];
				return void this.refresh();
			case 'changed':
				this.#changed(e.what);
				if (['settings', 'lab', 'live', 'vault', 'everything'].includes(e.what)) void this.refresh();
		}
	}

	#job(job: Job) {
		const known = this.jobs.findIndex((j) => j.id === job.id);
		if (known < 0) this.jobs = [job, ...this.jobs].slice(0, 100);
		else this.jobs = this.jobs.with(known, job);
		if (job.state === 'running') return;
		this.#changed('jobs');
		if (QUIET.has(job.kind)) return;
		const failed = job.failures.length;
		const only = failed === 1 ? `${job.failures[0]!.label}: ${job.failures[0]!.error.message}` : undefined;
		const words = {
			succeeded: ['good', 'Done'],
			partial: ['warn', only ?? `${failed} of ${job.total} failed`],
			failed: ['critical', only ?? (failed ? `All ${failed} failed` : 'Failed')],
			cancelled: ['plain', 'Stopped'],
			interrupted: ['critical', 'Interrupted']
		} as const;
		const [tone, word] = words[job.state];
		this.toast({
			tone,
			title: job.title,
			detail: job.message ?? word,
			action: { label: 'Details', href: whereIs(job) }
		});
	}

	toast(t: Omit<Toast, 'id'>) {
		const id = ++this.#toast;
		// News about the same thing takes the place of what was said about it before.
		const others = this.toasts.filter((o) => !t.action || o.action?.href !== t.action.href);
		this.toasts = [...others.slice(-3), { ...t, id }];
		// Trouble stays until someone has seen it.
		if (t.tone !== 'critical') setTimeout(() => this.dismiss(id), t.tone === 'warn' ? 12_000 : 6_000);
	}

	dismiss(id: number) {
		this.toasts = this.toasts.filter((t) => t.id !== id);
	}

	/** Report a failure that has no place of its own on the page. */
	fail(e: unknown) {
		const error = ApiError.from(e);
		if (error.code === 'locked') return void this.refresh();
		const reference = error.reference && `Reference ${error.reference}, also in PRISM's log.`;
		const detail = [error.hint ?? error.detail, reference].filter(Boolean).join(' ');
		this.toast({ tone: 'critical', title: error.message, detail: detail || undefined });
	}
}

export const app = new App();
