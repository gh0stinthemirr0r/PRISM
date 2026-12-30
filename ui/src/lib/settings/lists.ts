/** Lists that people type as one line of text. */

/** `10, 20-22` as VLAN numbers. Undefined if something in it is not one. */
export function readVlans(text: string): number[] | undefined {
	const out = new Set<number>();
	for (const part of text.split(/[\s,;]+/).filter(Boolean)) {
		const m = /^(\d{1,4})(?:-(\d{1,4}))?$/.exec(part);
		if (!m) return undefined;
		const [from, to] = [Number(m[1]), Number(m[2] ?? m[1])];
		if (from < 1 || to > 4094 || from > to) return undefined;
		for (let v = from; v <= to; v++) out.add(v);
	}
	return [...out].sort((a, b) => a - b);
}

/** VLAN numbers as `10, 20-22`. */
export function sayVlans(vlans: readonly number[]): string {
	const runs: [number, number][] = [];
	for (const v of [...new Set(vlans)].sort((a, b) => a - b)) {
		const last = runs.at(-1);
		if (last && last[1] === v - 1) last[1] = v;
		else runs.push([v, v]);
	}
	return runs.map(([a, b]) => (a === b ? `${a}` : `${a}-${b}`)).join(', ');
}

/** Words or short phrases, separated by commas or line breaks. */
export function readWords(text: string): string[] {
	const seen = new Map<string, string>();
	for (const w of text.split(/[,;\n]+/).map((w) => w.trim()))
		if (w && !seen.has(w.toLowerCase())) seen.set(w.toLowerCase(), w);
	return [...seen.values()];
}

/** The site that a pattern finds in a hostname, as the engine does it. */
export function siteOf(pattern: string, hostname: string): string | undefined {
	try {
		// The engine also knows the older way to write a named group.
		const m = new RegExp(pattern.replaceAll('(?P<', '(?<')).exec(hostname);
		return (m?.groups?.site ?? m?.[1])?.toUpperCase();
	} catch {
		return undefined;
	}
}
