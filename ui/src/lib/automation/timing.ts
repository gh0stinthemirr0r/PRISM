/** Schedules the way people say them, and the cron expression the engine keeps. */
import { hour } from '#lib/format.ts';

export type Rhythm = 'hours' | 'daily' | 'weekdays' | 'weekly' | 'biweekly' | 'monthly' | 'custom';

export interface Timing {
	rhythm: Rhythm;
	hour: number;
	minute: number;
	/** Sunday is 0. */
	weekday: number;
	/** Day of the month. 0 is the last one, however long the month is. */
	date: number;
	/** Hours between two runs. */
	every: number;
	/** What was typed, for `custom`. */
	cron: string;
}

export const RHYTHMS: { value: Rhythm; label: string }[] = [
	{ value: 'hours', label: 'Every few hours' },
	{ value: 'daily', label: 'Every day' },
	{ value: 'weekdays', label: 'Monday to Friday' },
	{ value: 'weekly', label: 'Every week' },
	{ value: 'biweekly', label: 'Every other week' },
	{ value: 'monthly', label: 'Every month' },
	{ value: 'custom', label: 'Cron expression' }
];
export const WEEKDAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
/** Divide a day evenly, so the hours are the same every day. */
export const HOURS = [1, 2, 3, 4, 6, 8, 12];

const START: Timing = {
	rhythm: 'daily',
	hour: 6,
	minute: 0,
	weekday: 1,
	date: 1,
	every: 6,
	cron: '0 6 * * *'
};
const number = (text: string, low: number, high: number) => {
	const v = /^\d{1,2}$/.test(text) ? Number(text) : NaN;
	return v >= low && v <= high ? v : undefined;
};

export function read(cron: string, everyOtherWeek = false): Timing {
	const custom: Timing = { ...START, rhythm: 'custom', cron };
	const [m, h, date, month, weekday, ...rest] = cron.trim().split(/\s+/);
	if (weekday === undefined || rest.length || month !== '*') return custom;
	const minute = number(m!, 0, 59);
	if (minute === undefined) return custom;
	const base = { ...START, minute, cron };
	const step = /^\*(?:\/(\d+))?$/.exec(h!);
	if (step && date === '*' && weekday === '*' && !everyOtherWeek) {
		const every = Number(step[1] ?? 1);
		return HOURS.includes(every) ? { ...base, rhythm: 'hours', every } : custom;
	}
	const hour = number(h!, 0, 23);
	if (hour === undefined) return custom;
	const at = { ...base, hour };
	if (date === '*' && weekday === '*' && !everyOtherWeek) return { ...at, rhythm: 'daily' };
	if (date === '*' && weekday === '1-5' && !everyOtherWeek) return { ...at, rhythm: 'weekdays' };
	const day = number(weekday, 0, 7);
	if (date === '*' && day !== undefined)
		return { ...at, rhythm: everyOtherWeek ? 'biweekly' : 'weekly', weekday: day % 7 };
	const of = date === 'L' ? 0 : number(date!, 1, 28);
	if (weekday === '*' && of !== undefined && !everyOtherWeek) return { ...at, rhythm: 'monthly', date: of };
	return custom;
}

export function write(t: Timing): { cron: string; everyOtherWeek: boolean } {
	const at = `${t.minute} ${t.hour}`;
	const cron = {
		hours: `${t.minute} ${t.every === 1 ? '*' : `*/${t.every}`} * * *`,
		daily: `${at} * * *`,
		weekdays: `${at} * * 1-5`,
		weekly: `${at} * * ${t.weekday}`,
		biweekly: `${at} * * ${t.weekday}`,
		monthly: `${at} ${t.date || 'L'} * *`,
		custom: t.cron.trim()
	}[t.rhythm];
	return { cron, everyOtherWeek: t.rhythm === 'biweekly' };
}

const two = (v: number) => String(v).padStart(2, '0');
/** For an `<input type="time">`. */
export const time = (t: Timing) => `${two(t.hour)}:${two(t.minute)}`;
const nth = (v: number) =>
	`${v}${v % 10 === 1 && v !== 11 ? 'st' : v % 10 === 2 && v !== 12 ? 'nd' : v % 10 === 3 && v !== 13 ? 'rd' : 'th'}`;

/** In words. An expression that has none is left to the engine's own description. */
export function say(t: Timing): string | undefined {
	const at = hour(t.hour, t.minute);
	switch (t.rhythm) {
		case 'hours':
			return `Every ${t.every === 1 ? 'hour' : `${t.every} hours`}${t.minute ? `, at ${t.minute} past` : ''}`;
		case 'daily':
			return `Every day at ${at}`;
		case 'weekdays':
			return `Monday to Friday at ${at}`;
		case 'weekly':
			return `Every ${WEEKDAYS[t.weekday]} at ${at}`;
		case 'biweekly':
			return `Every other ${WEEKDAYS[t.weekday]} at ${at}`;
		case 'monthly':
			return `On the ${t.date ? nth(t.date) : 'last day'} of every month at ${at}`;
		case 'custom':
			return undefined;
	}
}
