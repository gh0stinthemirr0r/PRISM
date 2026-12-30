/**
 * Where everything goes on the map: one box per site, and inside it the devices in
 * tiers, from the way out at the top to the edge at the bottom. The same network always
 * gives the same picture, so people learn where to look.
 */
import type { TopologyLink, TopologyNode } from '#lib/api/types.ts';

export const NODE = { w: 136, h: 40 };
const GAP = { x: 18, y: 54, row: 26 };
const PAD = 18;
const HEAD = 34;
const APART = 44;

export interface Placed {
	node: TopologyNode;
	x: number;
	y: number;
}
export interface Box {
	site: string;
	devices: number;
	x: number;
	y: number;
	w: number;
	h: number;
}
export interface Layout {
	boxes: Box[];
	nodes: Map<string, Placed>;
	w: number;
	h: number;
}

const compare = new Intl.Collator('en', { numeric: true }).compare;

/** Devices by their distance from the core of the site, which is where most speed comes together. */
export function tiers(nodes: readonly TopologyNode[], links: readonly TopologyLink[]): TopologyNode[][] {
	const inside = new Map(nodes.map((n) => [n.id, n]));
	const speed = new Map(nodes.map((n) => [n.id, 0]));
	const near = new Map<string, string[]>(nodes.map((n) => [n.id, []]));
	for (const l of links) {
		for (const id of [l.from, l.to]) if (speed.has(id)) speed.set(id, speed.get(id)! + Math.max(1, l.speed));
		if (inside.has(l.from) && inside.has(l.to)) {
			near.get(l.from)!.push(l.to);
			near.get(l.to)!.push(l.from);
		}
	}
	const byName = [...nodes].sort((a, b) => compare(a.name, b.name));
	const above = byName.filter((n) => n.kind === 'router');
	const rest = byName.filter((n) => n.kind !== 'router');
	const most = Math.max(...rest.map((n) => speed.get(n.id)!), 0);
	const core = most ? rest.filter((n) => speed.get(n.id)! >= most * 0.6).slice(0, 4) : [];

	const out: TopologyNode[][] = [];
	if (above.length) out.push(above);
	const seen = new Set([...above, ...core].map((n) => n.id));
	let row = core;
	while (row.length) {
		out.push(row);
		const at = new Map(row.map((n, i) => [n.id, i]));
		const next = new Map<string, number[]>();
		for (const n of row)
			for (const id of near.get(n.id)!)
				if (!seen.has(id)) next.set(id, [...(next.get(id) ?? []), at.get(n.id)!]);
		for (const id of next.keys()) seen.add(id);
		// Under what they hang on, so lines cross as little as possible.
		const mean = (id: string) => next.get(id)!.reduce((a, b) => a + b, 0) / next.get(id)!.length;
		row = [...next.keys()]
			.map((id) => inside.get(id)!)
			.sort((a, b) => mean(a.id) - mean(b.id) || compare(a.name, b.name));
	}
	const lost = rest.filter((n) => !seen.has(n.id));
	if (lost.length) out.push(lost);
	return out;
}

function inner(site: string, nodes: readonly TopologyNode[], links: readonly TopologyLink[]) {
	const widest = Math.max(3, Math.min(14, Math.ceil(Math.sqrt(nodes.length * 2.4))));
	const placed: Placed[] = [];
	const rows: { tier: number; nodes: TopologyNode[] }[] = [];
	tiers(nodes, links).forEach((tier, t) => {
		// Even rows look calmer than a full one with a rest.
		const per = Math.ceil(tier.length / Math.ceil(tier.length / widest));
		for (let i = 0; i < tier.length; i += per) rows.push({ tier: t, nodes: tier.slice(i, i + per) });
	});
	const span = (n: number) => n * NODE.w + (n - 1) * GAP.x;
	const staggered = rows.some((r, i) => i > 0 && rows[i - 1]!.tier === r.tier);
	const w = Math.max(...rows.map((r) => span(r.nodes.length)), 150) + (staggered ? NODE.w / 2 : 0) + 2 * PAD;
	let y = HEAD;
	rows.forEach((r, i) => {
		const same = i > 0 && rows[i - 1]!.tier === r.tier;
		if (i > 0) y += NODE.h + (same ? GAP.row : GAP.y);
		// Rows of one tier are shifted, so the lines to the lower one pass between the boxes.
		const shift = !same || !staggered ? 0 : i % 2 ? (NODE.w + GAP.x) / 4 : -(NODE.w + GAP.x) / 4;
		const left = (w - span(r.nodes.length)) / 2 + shift;
		r.nodes.forEach((node, k) => placed.push({ node, x: left + k * (NODE.w + GAP.x), y }));
	});
	return { site, placed, w, h: y + NODE.h + PAD };
}

/** Sites that are linked come next to each other, the largest first. */
function order(
	sites: Map<string, TopologyNode[]>,
	links: readonly TopologyLink[],
	home: Map<string, string>
): string[] {
	const near = new Map<string, Set<string>>([...sites.keys()].map((s) => [s, new Set()]));
	for (const l of links) {
		const [a, b] = [home.get(l.from), home.get(l.to)];
		if (a !== undefined && b !== undefined && a !== b) {
			near.get(a)!.add(b);
			near.get(b)!.add(a);
		}
	}
	const bySize = [...sites].sort((a, b) => b[1].length - a[1].length || compare(a[0], b[0])).map(([s]) => s);
	const out = new Set<string>();
	for (const start of bySize) {
		if (out.has(start)) continue;
		out.add(start);
		const queue = [start];
		for (const s of queue)
			for (const n of [...near.get(s)!].sort(
				(a, b) => sites.get(b)!.length - sites.get(a)!.length || compare(a, b)
			))
				if (!out.has(n)) {
					out.add(n);
					queue.push(n);
				}
	}
	return [...out];
}

export function layout(nodes: readonly TopologyNode[], links: readonly TopologyLink[], aspect = 1.6): Layout {
	const sites = new Map<string, TopologyNode[]>();
	for (const n of nodes) (sites.get(n.site) ?? sites.set(n.site, []).get(n.site)!).push(n);
	const home = new Map(nodes.map((n) => [n.id, n.site]));
	const of = new Map<string, TopologyLink[]>([...sites.keys()].map((s) => [s, []]));
	for (const l of links)
		for (const s of new Set([home.get(l.from), home.get(l.to)])) if (s !== undefined) of.get(s)!.push(l);

	const parts = order(sites, links, home).map((s) => inner(s, sites.get(s)!, of.get(s)!));
	const area = parts.reduce((sum, p) => sum + (p.w + APART) * (p.h + APART), 0);
	const limit = Math.max(...parts.map((p) => p.w), Math.sqrt(area * aspect) * 1.05, 1);

	const out: Layout = { boxes: [], nodes: new Map(), w: 0, h: 0 };
	let [x, y, tall] = [0, 0, 0];
	for (const p of parts) {
		if (x > 0 && x + p.w > limit) {
			x = 0;
			y += tall + APART;
			tall = 0;
		}
		out.boxes.push({ site: p.site, devices: p.placed.length, x, y, w: p.w, h: p.h });
		for (const n of p.placed) out.nodes.set(n.node.id, { node: n.node, x: x + n.x, y: y + n.y });
		out.w = Math.max(out.w, x + p.w);
		tall = Math.max(tall, p.h);
		out.h = Math.max(out.h, y + p.h);
		x += p.w + APART;
	}
	return out;
}

/** The line of a link: straight between neighbors in a row, a soft bend otherwise. */
export function line(a: Placed, b: Placed): string {
	const [cx, dx] = [a.x + NODE.w / 2, b.x + NODE.w / 2];
	if (Math.abs(a.y - b.y) < NODE.h) {
		const [l, r] = a.x <= b.x ? [a, b] : [b, a];
		const [x1, x2] = [l.x + NODE.w, r.x];
		const [y1, y2] = [l.y + NODE.h / 2, r.y + NODE.h / 2];
		if (x2 - x1 <= GAP.x * 1.5) return `M${x1} ${y1}L${x2} ${y2}`;
		// Over the heads of what stands between them.
		const top = Math.min(l.y, r.y);
		return `M${l.x + NODE.w / 2} ${l.y}C${l.x + NODE.w / 2} ${top - 30} ${r.x + NODE.w / 2} ${top - 30} ${r.x + NODE.w / 2} ${r.y}`;
	}
	const down = a.y < b.y;
	const [y1, y2] = down ? [a.y + NODE.h, b.y] : [a.y, b.y + NODE.h];
	const mid = (y1 + y2) / 2;
	return `M${cx} ${y1}C${cx} ${mid} ${dx} ${mid} ${dx} ${y2}`;
}
