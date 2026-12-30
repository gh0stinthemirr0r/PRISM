/** Rules in words, and the pieces their editor needs. */
import type { Check, Pack, Rule } from '#lib/api/types.ts';
import { ROLE } from '#lib/format.ts';

export type CheckKind = Check['kind'];

export const CHECKS: { value: CheckKind; label: string }[] = [
	{ value: 'line', label: 'This line is there' },
	{ value: 'matches', label: 'Lines match a pattern' },
	{ value: 'absent', label: 'No line matches a pattern' },
	{ value: 'number', label: 'A number is within bounds' },
	{ value: 'all', label: 'All of these' },
	{ value: 'any', label: 'At least one of these' },
	{ value: 'not', label: 'The opposite of' },
	{ value: 'sections', label: 'In every section' }
];

/** One statement, what it is about, and what it consists of. */
export interface Statement {
	text: string;
	code?: string;
	after?: string;
	parts: Statement[];
}

function bounds(min: number | null, max: number | null): string {
	if (min !== null && max !== null) return min === max ? `is ${min}` : `is between ${min} and ${max}`;
	if (min !== null) return `is ${min} or more`;
	if (max !== null) return `is ${max} or less`;
	return 'is there';
}

export function describe(c: Check): Statement {
	switch (c.kind) {
		case 'line':
			return { text: 'There is the line', code: c.line, parts: [] };
		case 'matches':
			return {
				text: c.min > 1 ? `There are at least ${c.min} lines like` : 'There is a line like',
				code: c.label || c.pattern,
				parts: []
			};
		case 'absent':
			return { text: 'No line matches', code: c.pattern, parts: [] };
		case 'number':
			return {
				text: 'The number after',
				code: c.prefix,
				after:
					bounds(c.min, c.max) + (c.default === null ? '' : `. It is ${c.default} where no line sets it`),
				parts: []
			};
		case 'all':
			return { text: 'All of these are true:', parts: c.checks.map(describe) };
		case 'any':
			return { text: 'At least one of these is true:', parts: c.checks.map(describe) };
		case 'not':
			return { text: 'This is not true:', parts: [describe(c.check)] };
		case 'sections':
			return {
				text: 'In every section that starts like',
				code: c.header,
				after: 'this is true:',
				parts: [describe(c.check)]
			};
	}
}

const line = (): Check => ({ kind: 'line', line: '' });

/** A new check of this kind, keeping whatever the old one had in common with it. */
export function become(kind: CheckKind, from?: Check): Check {
	const pattern = from && 'pattern' in from ? from.pattern : '';
	const children =
		from && 'checks' in from
			? from.checks
			: from && 'check' in from
				? [from.check]
				: from
					? [from]
					: [line()];
	switch (kind) {
		case 'line':
			return line();
		case 'matches':
			return { kind, pattern, min: 1, label: '' };
		case 'absent':
			return { kind, pattern };
		case 'number':
			return { kind, prefix: '', min: null, max: null, default: null };
		case 'all':
		case 'any':
			return { kind, checks: children };
		case 'not':
			return { kind, check: children[0] ?? line() };
		case 'sections':
			return { kind, header: from && 'header' in from ? from.header : '', check: children[0] ?? line() };
	}
}

export const slug = (text: string) =>
	text
		.toLowerCase()
		.normalize('NFKD')
		.replace(/\p{M}+/gu, '')
		.replace(/[^a-z0-9]+/g, '-')
		.replace(/^-+|-+$/g, '')
		.slice(0, 60);

/** An identifier that nothing else has. */
export function unique(text: string, taken: Iterable<string>, fallback: string): string {
	const known = new Set(taken);
	const base = slug(text) || fallback;
	let id = base;
	for (let i = 2; known.has(id); i++) id = `${base}-${i}`;
	return id;
}

/** What a rule is checked on, in a few words. */
export function target({ scope, roles }: Pick<Rule, 'scope' | 'roles'>): string {
	if (scope === 'device') return 'Every switch';
	return roles.length ? `Ports: ${roles.map((r) => ROLE[r]).join(', ')}` : 'Every edge port';
}

export const newRule = (): Rule => ({
	id: '',
	title: '',
	severity: 'medium',
	scope: 'device',
	os: [],
	roles: [],
	when: null,
	check: line(),
	rationale: '',
	fix: [],
	references: [],
	enabled: true
});

export const newPack = (): Pack => ({
	id: '',
	name: '',
	version: '1',
	description: '',
	builtin: false,
	enabled: true,
	rules: []
});

/** A pack from a file, or a sentence about what is wrong with it. The engine checks the rest. */
export function readPack(text: string): Pack | string {
	let value: unknown;
	try {
		value = JSON.parse(text);
	} catch {
		return 'This is not JSON.';
	}
	const pack = value as Partial<Pack>;
	if (typeof pack !== 'object' || pack === null || !Array.isArray(pack.rules))
		return 'This is not a policy pack: it has no list of rules.';
	if (typeof pack.name !== 'string') return 'The pack has no name.';
	return {
		...newPack(),
		...pack,
		builtin: false,
		id: pack.id || slug(pack.name),
		rules: pack.rules.map((r) => ({ ...newRule(), ...r }))
	};
}
