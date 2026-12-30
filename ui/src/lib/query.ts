/** Helping someone write a search. The engine is the one that understands it. */
import type { Facet, Field } from '#lib/api/types.ts';

export interface Suggestion {
	/** What replaces the word under the cursor. */
	text: string;
	label: string;
	help: string;
	/** A value is complete; a field still needs one. */
	done: boolean;
}

const quote = (v: string) => (/[\s(),"]/.test(v) || v === '' ? `"${v.replaceAll('"', '')}"` : v);

/** Where the word under the cursor starts, with quotes respected. */
function wordStart(text: string, caret: number): number {
	let start = 0;
	let quoted = false;
	for (let i = 0; i < caret; i++) {
		if (text[i] === '"') quoted = !quoted;
		else if (!quoted && /[\s()]/.test(text[i]!)) start = i + 1;
	}
	return start;
}

export function suggest(
	text: string,
	caret: number,
	fields: Field[],
	facets: Record<string, Facet[]> = {}
): { from: number; to: number; items: Suggestion[] } {
	const start = wordStart(text, caret);
	const negated = text[start] === '-' ? 1 : 0;
	const from = start + negated;
	const word = text.slice(from, caret);
	const none = { from, to: caret, items: [] };
	const term = /^([\w-]+)(:|=|!=)(.*)$/s.exec(word);
	if (!term) {
		if (/[<>"]/.test(word)) return none;
		const w = word.toLowerCase();
		const hits = fields.filter(
			(f) => f.name.includes(w) || (w.length > 2 && f.help.toLowerCase().includes(w))
		);
		hits.sort((a, b) => Number(b.name.startsWith(w)) - Number(a.name.startsWith(w)));
		return {
			from,
			to: caret,
			items: hits.map((f) => ({
				text: f.name + (f.kind === 'number' ? '>' : ':'),
				label: f.name,
				help: f.help,
				done: false
			}))
		};
	}
	const [, name = '', op = ':', rest = ''] = term;
	const field = fields.find((f) => f.name === name.toLowerCase());
	if (!field || field.kind === 'number') return none;
	const comma = rest.lastIndexOf(',') + 1;
	const part = rest.slice(comma).replaceAll('"', '').toLowerCase();
	const taken = new Set(rest.slice(0, comma).split(','));
	const counts = facets[field.name] ?? [];
	const values = field.values.length ? field.values : counts.map((c) => c.value);
	return {
		from,
		to: caret,
		items: values
			.filter((v) => v.toLowerCase().includes(part) && !taken.has(v) && v.toLowerCase() !== part)
			.slice(0, 40)
			.map((v) => ({
				text: `${name}${op}${rest.slice(0, comma)}${quote(v)}`,
				label: v,
				help: counts.find((c) => c.value === v)?.count.toLocaleString('en-US') ?? '',
				done: true
			}))
	};
}

/** The one plain `field:a,b` of a search that facet menus read and write. */
const termOf = (field: string) => new RegExp(`(?<=^|\\s)${field}:((?:"[^"]*"|[^\\s()"])+)(?=\\s|$)`, 'i');

const split = (list: string) => [...list.matchAll(/"([^"]*)"|([^,"]+)/g)].map((m) => m[1] ?? m[2] ?? '');

/** Values that a facet menu shows as chosen. */
export function chosen(query: string, field: string): string[] {
	// Inside parentheses or next to an OR, a term means something else.
	if (/[()]|\bor\b|\|/i.test(query.replace(/"[^"]*"/g, '""'))) return [];
	const m = termOf(field).exec(query);
	return m && !/^[<>=]/.test(m[1]!) ? split(m[1]!) : [];
}

export function choose(query: string, field: string, values: string[]): string {
	const term = values.length ? `${field}:${values.map(quote).join(',')}` : '';
	const at = termOf(field);
	const next = chosen(query, field).length ? query.replace(at, () => term) : `${query} ${term}`;
	return next.replace(/\s+/g, ' ').trim();
}
