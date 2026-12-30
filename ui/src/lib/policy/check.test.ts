import { describe as group, expect, it } from 'vitest';
import { become, describe, readPack, slug, target, unique } from './check.ts';

group('checks in words', () => {
	it('says what a check wants', () => {
		expect(describe({ kind: 'line', line: 'no vstack' })).toMatchObject({
			text: 'There is the line',
			code: 'no vstack'
		});
		expect(
			describe({ kind: 'matches', pattern: '^ntp server', min: 2, label: 'ntp server <address>' })
		).toMatchObject({
			text: 'There are at least 2 lines like',
			code: 'ntp server <address>'
		});
		const timeout = { kind: 'number', prefix: 'exec-timeout', min: 1, max: 10, default: null } as const;
		expect(describe(timeout).after).toBe('is between 1 and 10');
		expect(describe({ ...timeout, min: null }).after).toBe('is 10 or less');
		expect(describe({ ...timeout, default: 10 }).after).toBe(
			'is between 1 and 10. It is 10 where no line sets it'
		);
	});

	it('keeps the parts of a combined check', () => {
		const d = describe({
			kind: 'sections',
			header: 'line vty',
			check: { kind: 'any', checks: [become('line'), become('absent')] }
		});
		expect(d.parts[0]?.parts).toHaveLength(2);
	});

	it('says where a rule looks, also when no kind of port is named', () => {
		expect(target({ scope: 'device', roles: [] })).toBe('Every switch');
		expect(target({ scope: 'port', roles: [] })).toBe('Every edge port');
		expect(target({ scope: 'port', roles: ['uplink', 'trunk'] })).toBe('Ports: Uplink, Trunk');
	});
});

group('the editor', () => {
	it('keeps what two kinds have in common', () => {
		expect(become('absent', { kind: 'matches', pattern: '^x', min: 1, label: '' })).toEqual({
			kind: 'absent',
			pattern: '^x'
		});
		const line = { kind: 'line', line: 'a' } as const;
		expect(become('all', line)).toEqual({ kind: 'all', checks: [line] });
		expect(become('any', { kind: 'all', checks: [line, line] })).toEqual({
			kind: 'any',
			checks: [line, line]
		});
		expect(become('not', { kind: 'all', checks: [line] })).toEqual({ kind: 'not', check: line });
	});

	it('makes identifiers the engine accepts', () => {
		expect(slug('  SSH: Version 2 (only)! ')).toBe('ssh-version-2-only');
		expect(slug('Zürich — Nord')).toBe('zurich-nord');
		expect(unique('Banner', ['banner', 'banner-2'], 'rule')).toBe('banner-3');
		expect(unique('!!!', [], 'rule')).toBe('rule');
	});
});

group('packs from files', () => {
	it('fills in what may be left out, and never claims to be built in', () => {
		const pack = readPack(
			'{"name":"Ours","builtin":true,"rules":[{"id":"a","title":"A","check":{"kind":"line","line":"x"}}]}'
		);
		expect(pack).toMatchObject({
			id: 'ours',
			builtin: false,
			rules: [{ id: 'a', severity: 'medium', enabled: true }]
		});
	});
	it('says what is wrong', () => {
		expect(readPack('nope')).toBe('This is not JSON.');
		expect(readPack('[]')).toContain('no list of rules');
		expect(readPack('{"rules":[]}')).toBe('The pack has no name.');
	});
});
