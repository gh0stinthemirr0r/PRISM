import { describe, expect, it } from 'vitest';
import type { WallPort } from '#lib/api/types.ts';
import { LENSES, vlanLens } from './lenses.ts';
import { extent, fit, hit, layout, place } from './plate.ts';

const port = (name: string, more: Partial<Record<number, unknown>> = {}): WallPort => {
	const p = [name, 'connected', 'access', 'not-applicable', 'compliant', null, 0, 10, 0, 1000, 0.5];
	for (const [i, v] of Object.entries(more)) p[Number(i)] = v as string;
	return p as unknown as WallPort;
};
const size = { cell: 10, gap: 2 };
const at = (names: string[]) => {
	const plate = layout(
		names.map((n) => port(n)),
		size
	);
	return Object.fromEntries(plate.cells.map((c) => [names[c.at], [c.x, c.y]]));
};

describe('faceplate', () => {
	it('reads member, module and number from a name', () => {
		expect(place('Gi2/0/14')).toEqual({ row: 2, block: '0', number: 14 });
		expect(place('Te1/1/8')).toEqual({ row: 1, block: '1', number: 8 });
		expect(place('Eth1/54')).toEqual({ row: 1, block: '', number: 54 });
	});

	it('puts odd ports above even ones', () => {
		const p = at(['Gi1/0/1', 'Gi1/0/2', 'Gi1/0/3', 'Gi1/0/4']);
		expect(p['Gi1/0/1']).toEqual([0, 0]);
		expect(p['Gi1/0/2']).toEqual([0, 12]);
		expect(p['Gi1/0/3']).toEqual([12, 0]);
	});

	it('keeps uplinks apart and stack members below each other', () => {
		const p = at(['Gi1/0/1', 'Gi1/0/2', 'Te1/1/1', 'Gi2/0/1']);
		expect(p['Te1/1/1']![0]).toBeGreaterThan(12);
		expect(p['Te1/1/1']![1]).toBe(0);
		expect(p['Gi2/0/1']![0]).toBe(0);
		expect(p['Gi2/0/1']![1]).toBeGreaterThan(24);
	});

	it('puts a lone management port at the end of the first row', () => {
		const p = at(['Gi0/0', 'Gi1/0/1', 'Te1/1/1']);
		expect(p['Gi0/0']![0]).toBeGreaterThan(p['Te1/1/1']![0]!);
		expect(p['Gi0/0']![1]).toBe(0);
	});

	it('never draws two ports in one place', () => {
		const names = [
			...Array.from({ length: 48 }, (_, i) => `Gi1/0/${i + 1}`),
			...Array.from({ length: 4 }, (_, i) => `Gi1/1/${i + 1}`),
			...Array.from({ length: 4 }, (_, i) => `Te1/1/${i + 1}`)
		];
		const places = Object.values(at(names)).map(String);
		expect(new Set(places).size).toBe(names.length);
	});

	it('finds the port under the pointer', () => {
		const names = ['Gi1/0/1', 'Gi1/0/2', 'Gi1/0/3'];
		const plate = layout(
			names.map((n) => port(n)),
			size
		);
		expect(names[hit(plate, size, 15, 5)]).toBe('Gi1/0/3');
		expect(names[hit(plate, size, 3, 16)]).toBe('Gi1/0/2');
		expect(hit(plate, size, 500, 5)).toBe(-1);
	});

	it('always fits the width it is given', () => {
		const ports = Array.from({ length: 52 }, (_, i) => port(i < 48 ? `Gi1/0/${i + 1}` : `Te1/1/${i - 47}`));
		for (const width of [400, 640, 805, 1100, 1900, 3000])
			for (const total of [100, 3000, 20_000]) {
				const f = fit(width, extent(ports), total);
				const used = f.columns * (layout(ports, f.size).width + 4) + (f.columns - 1) * 26;
				if (f.columns > 1) expect(used).toBeLessThanOrEqual(width - 40);
			}
	});
});

describe('lenses', () => {
	const lens = (id: string) => LENSES.find((l) => l.id === id)!;
	const says = (id: string, p: WallPort) => lens(id).keys[lens(id).of(p)]?.label;

	it('sorts a port into the right bucket', () => {
		expect(says('status', port('Gi1/0/1'))).toBe('Connected');
		expect(says('status', port('Gi1/0/1', { 1: 'err-disabled' }))).toBe('Err-disabled');
		expect(says('idle', port('Gi1/0/1', { 1: 'not-connected', 6: -1 }))).toBe('Unknown');
		expect(says('idle', port('Gi1/0/1', { 1: 'not-connected', 6: 29 }))).toBe('Under 30 days');
		expect(says('idle', port('Gi1/0/1', { 1: 'not-connected', 6: 365 }))).toBe('Over a year');
		expect(says('speed', port('Gi1/0/1', { 9: 100 }))).toBe('100 Mb/s or less');
		expect(says('speed', port('Gi1/0/1', { 9: 10_000 }))).toBe('10 Gb/s');
		expect(says('power', port('Gi1/0/1', { 8: 15 }))).toBe('15 to 30 W');
	});

	it('says nothing where there is nothing to say', () => {
		expect(says('idle', port('Gi1/0/1'))).toBeUndefined();
		expect(says('problems', port('Gi1/0/1'))).toBeUndefined();
		expect(says('power', port('Gi1/0/1'))).toBeUndefined();
		expect(says('status', port('Gi1/0/1', { 1: 'unknown' }))).toBeUndefined();
	});

	it('uses at most three hues, and a different shape or step for each key', () => {
		const neutral = new Set(['--p-off', '--p-quiet', '--p-ring']);
		for (const l of [...LENSES, vlanLens(20)]) {
			const hues = new Set(
				l.keys
					.map((k) => k.color)
					.filter((c) => !neutral.has(c))
					.map((c) => (/^--[sh]\d/.test(c) ? c.slice(0, 3) : c))
			);
			expect(hues.size, l.id).toBeLessThanOrEqual(3);
			expect(new Set(l.keys.map((k) => k.color + k.shape)).size, l.id).toBe(l.keys.length);
		}
	});
});
