import { describe, expect, it, vi } from 'vitest';
import * as f from './format.ts';

describe('format', () => {
	it('keeps a day without a time on that day, wherever the reader is', async () => {
		const before = process.env.TZ;
		for (const zone of ['America/New_York', 'Europe/Berlin', 'Pacific/Auckland']) {
			process.env.TZ = zone;
			// The formatters take the zone they are made in.
			vi.resetModules();
			const there = await import('./format.ts');
			expect(there.date('2026-12-22'), zone).toMatch(/22/);
			expect(there.date('2026-12-22T12:00:00Z'), zone).toMatch(zone === 'Pacific/Auckland' ? /23/ : /22/);
		}
		process.env.TZ = before;
	});
	it('counts and measures the way people say it', () => {
		expect([f.plural(1, 'port'), f.plural(2, 'port'), f.switches(1), f.switches(0)]).toEqual([
			'1 port',
			'2 ports',
			'1 switch',
			'0 switches'
		]);
		expect([f.speed(100), f.speed(2500), f.speed(100_000), f.speed(null)]).toEqual([
			'100 Mb/s',
			'2.5 Gb/s',
			'100 Gb/s',
			''
		]);
		expect([f.rate(999), f.rate(1500), f.rate(2.5e9)]).toEqual(['999 b/s', '1.5 kb/s', '2.5 Gb/s']);
		expect([f.bytes(12), f.bytes(1200), f.bytes(5e9)]).toEqual(['12 B', '1.2 kB', '5 GB']);
		expect([f.percent(1, 3), f.percent(1, 0)]).toEqual(['33%', '0%']);
		expect(f.n(123_456)).toBe('123.5K');
	});
	it('says how long ago and until when', () => {
		const now = Date.parse('2026-12-22T12:00:00Z');
		const at = (s: number) => new Date(now + s * 1000).toISOString();
		expect([f.ago(null, now), f.ago(at(-10), now), f.ago(at(-90), now), f.ago(at(-7200), now)]).toEqual([
			'never',
			'just now',
			'1 min ago',
			'2 h ago'
		]);
		expect([f.ago(at(300), now), f.until(at(-5), now), f.until(at(90_000), now)]).toEqual([
			'in 5 min',
			'now',
			'in 1 day'
		]);
		expect([f.days(0.5), f.days(1.2), f.days(900)]).toEqual(['12 h', '1 day', '2.5 years']);
	});
	it('tells moments of the same minute apart', () => {
		const at = ['2026-12-22T12:00:05Z', '2026-12-22T12:00:41Z', '2026-12-22T12:07:00Z'];
		const shown = f.moments(at);
		expect(new Set(shown).size).toBe(3);
		expect(shown[2]).toBe(f.when(at[2]!));
		expect(shown[0]).not.toBe(f.when(at[0]!));
	});
});
