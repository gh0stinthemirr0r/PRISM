import { describe, expect, it } from 'vitest';
import { hour } from '#lib/format.ts';
import { HOURS, read, RHYTHMS, say, write, type Timing } from './timing.ts';

const base = read('0 6 * * *');

describe('timing', () => {
	it('gives back every rhythm it writes', () => {
		for (const { value: rhythm } of RHYTHMS)
			for (const [hour, minute] of [
				[0, 0],
				[6, 5],
				[23, 59]
			] as const)
				for (const extra of [
					{ weekday: 0 },
					{ weekday: 6 },
					{ date: 0 },
					{ date: 28 },
					...HOURS.map((every) => ({ every }))
				] as Partial<Timing>[]) {
					if (rhythm === 'custom') continue;
					const wanted: Timing = { ...base, rhythm, hour, minute, ...extra };
					const { cron, everyOtherWeek } = write(wanted);
					const got = read(cron, everyOtherWeek);
					expect(got.rhythm, cron).toBe(rhythm);
					expect(write(got)).toEqual({ cron, everyOtherWeek });
					expect(say(got)).toBe(say(wanted));
				}
	});
	it('says it in words', () => {
		const words = (cron: string, other = false) => say(read(cron, other));
		expect(words('15 * * * *')).toBe('Every hour, at 15 past');
		expect(words('0 */6 * * *')).toBe('Every 6 hours');
		expect(words('30 5 * * 1-5')).toBe(`Monday to Friday at ${hour(5, 30)}`);
		expect(words('0 22 * * 7')).toBe(`Every Sunday at ${hour(22, 0)}`);
		expect(words('0 22 * * 2', true)).toBe(`Every other Tuesday at ${hour(22, 0)}`);
		expect(words('0 3 1 * *')).toBe(`On the 1st of every month at ${hour(3, 0)}`);
		expect(words('0 3 L * *')).toBe(`On the last day of every month at ${hour(3, 0)}`);
	});
	it('keeps an expression it cannot say, exactly as it was', () => {
		for (const cron of [
			'*/5 8-18 * * 1-5',
			'0 6 1,15 * *',
			'0 6 * 1 *',
			'0 */5 * * *',
			'0 6 31 * *',
			'0 6 1 * 1',
			'nonsense',
			''
		]) {
			const t = read(cron);
			expect(t.rhythm, cron).toBe('custom');
			expect(write(t).cron).toBe(cron);
			expect(say(t)).toBeUndefined();
		}
	});
});
