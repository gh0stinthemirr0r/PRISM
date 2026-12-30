/** Words and numbers, the same everywhere. */
import { createSubscriber } from 'svelte/reactivity';
import type {
	Compliance,
	Freshness,
	JobState,
	OsFamily,
	PlanState,
	PortRole,
	PortStatus,
	Posture,
	Reclaim,
	RiskLevel,
	RunState,
	Severity
} from '#lib/api/types.ts';

const number = new Intl.NumberFormat('en-US');
const whole = new Intl.NumberFormat('en-US', { maximumFractionDigits: 0 });
const tenth = new Intl.NumberFormat('en-US', { maximumFractionDigits: 1 });
const compact = new Intl.NumberFormat('en-US', { notation: 'compact', maximumFractionDigits: 1 });
const list = new Intl.ListFormat('en-US', { type: 'conjunction' });

export const n = (v: number) => (Math.abs(v) < 100_000 ? number.format(v) : compact.format(v));
export const round = (v: number) => whole.format(v);
export const decimal = (v: number) => tenth.format(v);
export const plural = (v: number, one: string, many = `${one}s`) => `${n(v)} ${v === 1 ? one : many}`;
export const ports = (v: number) => plural(v, 'port');
export const switches = (v: number) => plural(v, 'switch', 'switches');
export const percent = (part: number, all: number) => (all > 0 ? `${Math.round((100 * part) / all)}%` : '0%');
export const and = (items: string[]) => list.format(items);
export const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

export function bytes(v: number): string {
	if (v < 1000) return `${v} B`;
	for (const unit of ['kB', 'MB', 'GB']) {
		v /= 1000;
		if (v < 1000) return `${tenth.format(v)} ${unit}`;
	}
	return `${tenth.format(v / 1000)} TB`;
}

export function speed(mbps: number | null | undefined): string {
	if (!mbps) return '';
	return mbps < 1000 ? `${mbps} Mb/s` : `${tenth.format(mbps / 1000)} Gb/s`;
}

export function rate(bps: number): string {
	if (bps < 1000) return `${bps} b/s`;
	for (const unit of ['kb/s', 'Mb/s', 'Gb/s']) {
		bps /= 1000;
		if (bps < 1000) return `${tenth.format(bps)} ${unit}`;
	}
	return `${tenth.format(bps / 1000)} Tb/s`;
}

/** `45 s`, `12 min`, `5 h`, `23 days`, `2.4 years`. */
export function span(seconds: number): string {
	const s = Math.max(0, seconds);
	if (s < 60) return `${Math.floor(s)} s`;
	if (s < 3600) return `${Math.floor(s / 60)} min`;
	if (s < 86_400) return `${Math.floor(s / 3600)} h`;
	return days(s / 86_400);
}

export function days(d: number): string {
	if (d < 1) return `${Math.floor(d * 24)} h`;
	if (d < 730) return plural(Math.floor(d), 'day');
	return `${tenth.format(d / 365.25)} years`;
}

const passing = createSubscriber((update) => {
	const timer = setInterval(update, 20_000);
	return () => clearInterval(timer);
});
/** The time right now. Whatever is on screen because of it is brought up to date as time passes. */
export function now(): number {
	passing();
	return Date.now();
}

/** How long ago, from the engine's timestamp. */
export function ago(iso: string | null | undefined, at = now()): string {
	if (!iso) return 'never';
	const s = (at - Date.parse(iso)) / 1000;
	if (s < 0) return until(iso, at);
	return s < 45 ? 'just now' : `${span(s)} ago`;
}

export function until(iso: string, at = now()): string {
	const s = (Date.parse(iso) - at) / 1000;
	return s <= 0 ? 'now' : `in ${span(s)}`;
}

const moment = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });
const day = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium' });
const time = new Intl.DateTimeFormat(undefined, { timeStyle: 'short' });
export const when = (iso: string) => moment.format(new Date(iso));
const exact = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'medium' });
/** Moments to choose from. Seconds are shown only where two would read the same without them. */
export function moments(times: string[]): string[] {
	const short = times.map(when);
	return times.map((iso, i) =>
		short.indexOf(short[i]!) === short.lastIndexOf(short[i]!) ? short[i]! : exact.format(new Date(iso))
	);
}
/** A day without a time is that day everywhere. Read as midnight in London, it would be the day before in New York. */
export const date = (iso: string) => day.format(new Date(iso.length === 10 ? `${iso}T00:00` : iso));
export const clock = (iso: string) => time.format(new Date(iso));
/** An hour and a minute the way this computer writes them, "6:15 AM" or "06:15". */
export const hour = (hours: number, minutes: number) => time.format(new Date(2026, 0, 1, hours, minutes));

/** `2026-12-22T14:30`, for an `<input type="datetime-local">`. */
export function forInput(d: Date): string {
	return new Date(d.getTime() - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 16);
}

// ── Names of things ─────────────────────────────────────────────────────────

const VALUES: Record<string, string> = {
	banner_text: 'Login banner',
	clock_timezone: 'Time zone',
	identity_policy: '802.1X policy',
	ntp_server: 'NTP server',
	snmp_contact: 'SNMP contact',
	syslog_host: 'Syslog server'
};
/** What a value that fixes need is called. Policy packs of your own can ask for others. */
export const value = (name: string) => VALUES[name] ?? capital(name.replaceAll('_', ' '));

export const STATUS: Record<PortStatus, string> = {
	connected: 'Connected',
	'not-connected': 'Not connected',
	'admin-down': 'Shut down',
	'err-disabled': 'Err-disabled',
	unknown: 'Unknown'
};

export const ROLE: Record<PortRole, string> = {
	access: 'Access',
	'access-voice': 'Access and voice',
	'access-point': 'Access point',
	uplink: 'Uplink',
	trunk: 'Trunk',
	'channel-member': 'Channel member',
	'port-channel': 'Port-channel',
	routed: 'Routed',
	svi: 'VLAN interface',
	loopback: 'Loopback',
	tunnel: 'Tunnel',
	management: 'Management',
	internal: 'Internal',
	unconfigured: 'Not configured'
};

export const RECLAIM: Record<Reclaim, string> = {
	ready: 'Ready to reclaim',
	review: 'Needs a look',
	waiting: 'Not idle long enough',
	blocked: 'Protected',
	parked: 'Parked',
	'not-applicable': 'Not an edge port'
};

export const IDENTITY: Record<Compliance, string> = {
	compliant: 'Complete',
	partial: 'Partial',
	'non-compliant': 'Missing',
	'not-applicable': 'Not needed',
	unknown: 'Unknown'
};

export const SEVERITY: Record<Severity, string> = {
	info: 'Info',
	low: 'Low',
	medium: 'Medium',
	high: 'High',
	critical: 'Critical'
};
export const SEVERITIES: Severity[] = ['critical', 'high', 'medium', 'low', 'info'];

export const DATA: Record<Freshness, string> = {
	current: 'Current',
	stale: 'Old',
	failing: 'Old, last try failed',
	failed: 'Cannot be read',
	never: 'Not read yet'
};

export const OS: Record<OsFamily, string> = {
	ios: 'IOS',
	'ios-xe': 'IOS XE',
	'nx-os': 'NX-OS',
	unknown: 'Unknown'
};

export const POSTURE: Record<Posture, string> = {
	'quantum-safe': 'Quantum-safe',
	modern: 'Modern',
	weak: 'Outdated'
};

export const PLAN: Record<PlanState, string> = {
	draft: 'Waiting for approval',
	approved: 'Approved',
	running: 'Running',
	completed: 'Done',
	failed: 'Failed',
	cancelled: 'Withdrawn',
	interrupted: 'Interrupted'
};

/** What a plan is waiting for. */
export const planState = (p: { state: PlanState; stuck: boolean }): [Tone, string] =>
	p.state === 'draft' && p.stuck ? ['serious', 'Not ready'] : [TONE.plan[p.state], PLAN[p.state]];

export const RUN: Record<RunState, string> = {
	waiting: 'Not started',
	running: 'Working',
	verified: 'Changed and verified',
	unchanged: 'Refused, nothing sent',
	'rolled-back': 'Put back',
	stranded: 'Needs a person',
	unknown: 'Unknown'
};

export const JOB: Record<JobState, string> = {
	running: 'Running',
	succeeded: 'Done',
	partial: 'Done with failures',
	failed: 'Failed',
	cancelled: 'Stopped',
	interrupted: 'Interrupted'
};

export const RISK: Record<RiskLevel, string> = {
	low: 'Low',
	medium: 'Medium',
	high: 'High',
	critical: 'Critical'
};

/** The tone a state is shown in. The word always stands next to it. */
export type Tone = 'good' | 'warn' | 'serious' | 'critical' | 'quiet' | 'live';

export const TONE = {
	severity: {
		info: 'quiet',
		low: 'quiet',
		medium: 'warn',
		high: 'serious',
		critical: 'critical'
	} satisfies Record<Severity, Tone>,
	status: {
		connected: 'good',
		'not-connected': 'quiet',
		'admin-down': 'quiet',
		'err-disabled': 'critical',
		unknown: 'quiet'
	} satisfies Record<PortStatus, Tone>,
	identity: {
		compliant: 'good',
		partial: 'warn',
		'non-compliant': 'critical',
		'not-applicable': 'quiet',
		unknown: 'quiet'
	} satisfies Record<Compliance, Tone>,
	data: {
		current: 'good',
		stale: 'warn',
		failing: 'serious',
		failed: 'critical',
		never: 'quiet'
	} satisfies Record<Freshness, Tone>,
	posture: { 'quantum-safe': 'good', modern: 'good', weak: 'serious' } satisfies Record<Posture, Tone>,
	plan: {
		draft: 'warn',
		approved: 'live',
		running: 'live',
		completed: 'good',
		failed: 'critical',
		cancelled: 'quiet',
		interrupted: 'critical'
	} satisfies Record<PlanState, Tone>,
	run: {
		waiting: 'quiet',
		running: 'live',
		verified: 'good',
		unchanged: 'warn',
		'rolled-back': 'serious',
		stranded: 'critical',
		unknown: 'critical'
	} satisfies Record<RunState, Tone>,
	job: {
		running: 'live',
		succeeded: 'good',
		partial: 'warn',
		failed: 'critical',
		cancelled: 'quiet',
		interrupted: 'critical'
	} satisfies Record<JobState, Tone>,
	risk: { low: 'good', medium: 'warn', high: 'serious', critical: 'critical' } satisfies Record<
		RiskLevel,
		Tone
	>
};

/** 0 to 100, where more is better. */
export const scoreTone = (s: number | null | undefined): Tone =>
	s == null ? 'quiet' : s >= 90 ? 'good' : s >= 75 ? 'warn' : s >= 50 ? 'serious' : 'critical';
