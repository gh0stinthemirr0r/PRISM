import { describe, expect, it } from 'vitest';
import type { TopologyLink, TopologyNode } from '#lib/api/types.ts';
import { cutOff, graph, single } from './graph.ts';
import { layout, line, NODE, tiers } from './layout.ts';

const node = (id: string, site = 'HQ', kind: TopologyNode['kind'] = 'switch'): TopologyNode => ({
	id,
	deviceId: 1,
	name: id.toUpperCase(),
	site,
	kind,
	platform: null,
	data: 'current',
	score: null
});
const link = (from: string, to: string, speed = 1000, cables = 1): TopologyLink => ({
	from,
	to,
	cables: Array.from({ length: cables }, (_, i) => `Gi1/0/${i} ↔ Gi1/0/${i}`),
	speed,
	util: null,
	oneSided: false
});

/** Two cores, two edge switches on both, and one more behind the second edge switch. */
const nodes = [node('c1'), node('c2'), node('e1'), node('e2'), node('e3')];
const links = [
	link('c1', 'c2', 100_000, 2),
	link('c1', 'e1', 10_000),
	link('c2', 'e1', 10_000),
	link('c1', 'e2', 10_000),
	link('c2', 'e2', 10_000),
	link('e2', 'e3')
];

describe('graph', () => {
	it('finds the links that nothing can replace', () => {
		expect([...single(graph(nodes, links))]).toEqual([links[5]]);
	});
	it('does not count a bundle as a single link', () => {
		const pair = [node('a'), node('b')];
		expect(single(graph(pair, [link('a', 'b', 2000, 2)])).size).toBe(0);
		expect(single(graph(pair, [link('a', 'b')])).size).toBe(1);
	});
	it('agrees with taking each link away, on many small networks', () => {
		let seed = 7;
		const random = (n: number) => (seed = (seed * 48271) % 2147483647) % n;
		for (let round = 0; round < 200; round++) {
			const all = Array.from({ length: 2 + random(9) }, (_, i) => node(`n${i}`));
			const pairs = new Map<string, TopologyLink>();
			for (let i = 0; i < random(14); i++) {
				const [a, b] = [random(all.length), random(all.length)].sort((x, y) => x - y) as [number, number];
				if (a !== b) pairs.set(`${a}-${b}`, link(`n${a}`, `n${b}`, 1000, 1 + random(2)));
			}
			const lines = [...pairs.values()];
			const joined = (without: TopologyLink) => {
				const g = graph(
					all,
					lines.filter((l) => l !== without)
				);
				const seen = [without.from];
				for (const id of seen) for (const n of g.get(id)!) if (!seen.includes(n.id)) seen.push(n.id);
				return seen.includes(without.to);
			};
			const slow = lines.filter((l) => l.cables.length < 2 && !joined(l));
			expect(new Set(slow)).toEqual(single(graph(all, lines)));
		}
	});
	it('says who is cut off when a device goes down', () => {
		const g = graph(nodes, links);
		expect(cutOff(g, 'e2')).toEqual(['e3']);
		expect(cutOff(g, 'c1')).toEqual([]);
		expect(cutOff(g, 'e3')).toEqual([]);
	});
	it('survives a very long chain and links to devices that are gone', () => {
		const chain = Array.from({ length: 20_000 }, (_, i) => node(`s${i}`));
		const g = graph(chain, [...chain.slice(1).map((n, i) => link(chain[i]!.id, n.id)), link('s1', 'gone')]);
		expect(single(g).size).toBe(19_999);
		expect(cutOff(g, 's5').length).toBe(5);
	});
});

describe('layout', () => {
	it('puts the way out above the core and the edge below it', () => {
		const all = [...nodes, node('r1', 'HQ', 'router'), node('alone')];
		const rows = tiers(all, [...links, link('r1', 'c1')]).map((r) => r.map((n) => n.id));
		expect(rows).toEqual([['r1'], ['c1', 'c2'], ['e1', 'e2'], ['e3'], ['alone']]);
	});
	it('places every device once, inside its site, without overlaps', () => {
		const many = Array.from({ length: 160 }, (_, i) => node(`x${i}`, `Site ${i % 7}`));
		const wires = many.slice(7).map((n, i) => link(many[i % 7]!.id, n.id));
		const l = layout(many, wires);
		expect(l.nodes.size).toBe(160);
		const placed = [...l.nodes.values()];
		for (const p of placed) {
			const b = l.boxes.find((x) => x.site === p.node.site)!;
			expect(p.x).toBeGreaterThanOrEqual(b.x);
			expect(p.x + NODE.w).toBeLessThanOrEqual(b.x + b.w);
			expect(p.y + NODE.h).toBeLessThanOrEqual(b.y + b.h);
		}
		for (let i = 0; i < placed.length; i++)
			for (let k = i + 1; k < placed.length; k++) {
				const [a, b] = [placed[i]!, placed[k]!];
				expect(Math.abs(a.x - b.x) >= NODE.w || Math.abs(a.y - b.y) >= NODE.h).toBe(true);
			}
	});
	it('is the same every time and works for nothing at all', () => {
		expect(layout(nodes, links)).toEqual(layout([...nodes].reverse(), links));
		expect(layout([], [])).toMatchObject({ boxes: [], w: 0, h: 0 });
	});
	it('draws a line between any two places', () => {
		const at = (x: number, y: number) => ({ node: nodes[0]!, x, y });
		expect(line(at(0, 0), at(150, 0))).toMatch(/^M\S+ \S+L/);
		expect(line(at(0, 0), at(900, 0))).toMatch(/C/);
		expect(line(at(0, 300), at(10, 0))).toMatch(/C/);
	});
});
