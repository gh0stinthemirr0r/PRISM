import { describe, expect, it } from 'vitest';
import { readVlans, readWords, sayVlans, siteOf } from './lists.ts';

describe('VLAN lists', () => {
	it('reads numbers and ranges in any order', () => {
		expect(readVlans('20-22, 10 21;4094')).toEqual([10, 20, 21, 22, 4094]);
		expect(readVlans('')).toEqual([]);
	});
	it('refuses what is not a VLAN', () => {
		for (const text of ['0', '4095', '30-20', 'voice', '1-', '10.5', '-5'])
			expect(readVlans(text), text).toBeUndefined();
	});
	it('writes runs as ranges and reads them back', () => {
		const vlans = [1002, 1003, 1004, 1005, 7, 9, 10];
		expect(sayVlans(vlans)).toBe('7, 9-10, 1002-1005');
		expect(readVlans(sayVlans(vlans))).toEqual([...vlans].sort((a, b) => a - b));
	});
});

describe('words', () => {
	it('keeps phrases and drops repetitions', () => {
		expect(readWords('ap, access point,\n AP ;; core\n')).toEqual(['ap', 'access point', 'core']);
	});
});

describe('site pattern', () => {
	it('takes the named group, else the first', () => {
		expect(siteOf('^([A-Za-z0-9]+)-', 'hq-asw01')).toBe('HQ');
		expect(siteOf('^sw-(?P<site>\\w+)-(\\d+)', 'sw-lisbon-01')).toBe('LISBON');
		expect(siteOf('^([A-Z]+)-', 'asw01')).toBeUndefined();
		expect(siteOf('(', 'asw01')).toBeUndefined();
	});
});
