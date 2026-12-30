/** What the links between devices say about the network, apart from how they are drawn. */
import type { TopologyLink, TopologyNode } from '#lib/api/types.ts';

export interface Near {
	id: string;
	link: TopologyLink;
}
export type Graph = Map<string, Near[]>;

export function graph(nodes: readonly TopologyNode[], links: readonly TopologyLink[]): Graph {
	const out: Graph = new Map(nodes.map((n) => [n.id, []]));
	for (const link of links) {
		out.get(link.from)?.push({ id: link.to, link });
		out.get(link.to)?.push({ id: link.from, link });
	}
	return out;
}

/**
 * Links that nothing can replace: a single cable, and without it a part of the network
 * is cut off. A bundle does not count, because one of its cables can fail.
 */
export function single(g: Graph): Set<TopologyLink> {
	const out = new Set<TopologyLink>();
	const order = new Map<string, number>();
	const low = new Map<string, number>();
	for (const start of g.keys()) {
		if (order.has(start)) continue;
		order.set(start, order.size);
		low.set(start, order.get(start)!);
		// Depth first, with a stack of its own: a chain of a thousand switches is no reason to crash.
		const stack: { id: string; via: TopologyLink | null; next: number }[] = [
			{ id: start, via: null, next: 0 }
		];
		while (stack.length) {
			const top = stack.at(-1)!;
			const near = g.get(top.id)![top.next++];
			if (near) {
				if (near.link === top.via || !g.has(near.id)) continue;
				const seen = order.get(near.id);
				if (seen === undefined) {
					order.set(near.id, order.size);
					low.set(near.id, order.get(near.id)!);
					stack.push({ id: near.id, via: near.link, next: 0 });
				} else {
					low.set(top.id, Math.min(low.get(top.id)!, seen));
				}
				continue;
			}
			stack.pop();
			const parent = stack.at(-1);
			if (!parent) continue;
			low.set(parent.id, Math.min(low.get(parent.id)!, low.get(top.id)!));
			if (low.get(top.id)! > order.get(parent.id)! && top.via!.cables.length < 2) out.add(top.via!);
		}
	}
	return out;
}

function reach(g: Graph, start: string, without: string): string[] {
	const seen = new Set([start, without]);
	const out = [start];
	for (const id of out)
		for (const near of g.get(id) ?? [])
			if (!seen.has(near.id) && g.has(near.id)) {
				seen.add(near.id);
				out.push(near.id);
			}
	return out;
}

/** Which devices lose the rest of the network when this one goes down. */
export function cutOff(g: Graph, id: string): string[] {
	const parts: string[][] = [];
	const seen = new Set<string>();
	for (const near of g.get(id) ?? []) {
		if (seen.has(near.id) || !g.has(near.id)) continue;
		const part = reach(g, near.id, id);
		for (const n of part) seen.add(n);
		parts.push(part);
	}
	// The largest part is the network. Everything else hangs on this device.
	parts.sort((a, b) => b.length - a.length);
	return parts.slice(1).flat();
}
