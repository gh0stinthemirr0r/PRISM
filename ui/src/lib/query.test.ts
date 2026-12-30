import { describe, expect, it } from 'vitest';
import type { Field } from '#lib/api/types.ts';
import { choose, chosen, suggest } from './query.ts';

const fields: Field[] = [
	{ name: 'site', kind: 'text', help: 'Site of the switch', values: [] },
	{
		name: 'status',
		kind: 'choice',
		help: 'Link state',
		values: ['connected', 'not-connected', 'admin-down']
	},
	{ name: 'idle', kind: 'number', help: 'Days without a link', values: [] }
];
const facets = {
	site: [
		{ value: 'Plant 3', count: 120 },
		{ value: 'HQ', count: 80 }
	]
};
const labels = (text: string) => suggest(text, text.length, fields, facets).items.map((i) => i.label);

describe('suggestions', () => {
	it('offers fields, best match first', () => {
		expect(labels('st')).toEqual(['status']);
		expect(labels('')).toEqual(['site', 'status', 'idle']);
		expect(labels('link')).toEqual(['status', 'idle']);
	});
	it('offers values of a field, and only those not taken', () => {
		expect(labels('status:conn')).toEqual(['connected', 'not-connected']);
		expect(labels('status:connected,')).toEqual(['not-connected', 'admin-down']);
		expect(labels('site:')).toEqual(['Plant 3', 'HQ']);
		expect(labels('idle:')).toEqual([]);
	});
	it('replaces only the word under the cursor', () => {
		const text = 'idle>90 -site:pl';
		const s = suggest(text, text.length, fields, facets);
		expect(text.slice(0, s.from) + s.items[0]!.text).toBe('idle>90 -site:"Plant 3"');
	});
	it('stays quiet inside quotes that are open', () => {
		const text = 'site:"Plant 3" st';
		expect(suggest(text, text.length, fields, facets).items[0]!.text).toBe('status:');
	});
});

describe('facets', () => {
	it('reads what is chosen', () => {
		expect(chosen('site:HQ,"Plant 3" idle>90', 'site')).toEqual(['HQ', 'Plant 3']);
		expect(chosen('-site:HQ', 'site')).toEqual([]);
		expect(chosen('website:HQ', 'site')).toEqual([]);
		expect(chosen('(site:HQ OR site:X)', 'site')).toEqual([]);
	});
	it('adds, changes and removes without touching the rest', () => {
		expect(choose('idle>90', 'site', ['HQ'])).toBe('idle>90 site:HQ');
		expect(choose('site:HQ idle>90', 'site', ['HQ', 'Plant 3'])).toBe('site:HQ,"Plant 3" idle>90');
		expect(choose('site:HQ idle>90', 'site', [])).toBe('idle>90');
		expect(choose('phone site:"Plant 3"', 'site', [])).toBe('phone');
	});
	it('gives back what it wrote', () => {
		for (const values of [['HQ'], ['Plant 3', 'HQ'], ['a,b'], ['x (y)']])
			expect(chosen(choose('idle>90', 'site', values), 'site')).toEqual(values);
	});
});
