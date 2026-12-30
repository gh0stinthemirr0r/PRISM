import { describe, expect, it } from 'vitest';
import { highlighter } from './highlight.ts';

// eslint-disable-next-line no-control-regex
const bare = (s: string) => s.replace(/\x1b\[[0-9;]*m/g, '');

describe('terminal highlighting', () => {
	it('colors state, interfaces and addresses', () => {
		const out = highlighter()('Gi1/0/1  10.1.2.3  connected   down');
		expect(out).toBe(
			'\x1b[96mGi1/0/1\x1b[39m  \x1b[94m10.1.2.3\x1b[39m  \x1b[92mconnected\x1b[39m   \x1b[91mdown\x1b[39m'
		);
	});

	it('never changes the text itself', () => {
		const text =
			"\r\n% Invalid input detected at '^' marker.\r\nGigabitEthernet1/0/1 is administratively down, line protocol is down\r\nüñï 0011.2233.4455\b \b";
		expect(bare(highlighter()(text))).toBe(text);
	});

	it('leaves colors of the device and other sequences alone', () => {
		const h = highlighter();
		const text = '\x1b[31mdown\x1b[2Kup';
		expect(h(text)).toBe(text);
		// The color is still on in the next piece, and off after a reset.
		expect(h('down')).toBe('down');
		expect(h('\x1b[0mdown')).toBe('\x1b[0m\x1b[91mdown\x1b[39m');
	});

	it('keeps “not connected” apart from “connected”', () => {
		expect(highlighter()('notconnect')).toBe('\x1b[93mnotconnect\x1b[39m');
	});
});
