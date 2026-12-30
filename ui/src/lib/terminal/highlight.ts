/**
 * Color for what matters in a Cisco session: trouble, state and addresses.
 *
 * Works on the stream as it arrives, so it is careful: text that already has a color is
 * left alone, escape sequences pass through untouched, and only the foreground changes.
 */
const RULES: [RegExp, number][] = [
	// Refusals and trouble.
	[/^% ?.+/gm, 91],
	[
		/\b(?:err-?disabled|down|failed|failure|failing|denied|invalid|unauthorized|inactive|err-disable|error-disabled|administratively down)\b/gi,
		91
	],
	[/\b(?:notconnect|notconnected|suspended|blocking|blk|disabled|warning|half|a-half)\b/gi, 93],
	[/\b(?:connected|up|forwarding|fwd|success(?:ful(?:ly)?)?|authorized|auth|active|enabled|a-full)\b/gi, 92],
	// Interfaces, then addresses.
	[
		/\b(?:Gi|Te|Fa|Fo|Hu|Twe|Tw|Fi|Eth|Po|Vl|Lo|GigabitEthernet|TenGigabitEthernet|FastEthernet|FortyGigabitEthernet|HundredGigE|TwentyFiveGigE|Ethernet|Port-channel|Vlan|Loopback)\d+(?:\/\d+)*(?:\.\d+)?\b/g,
		96
	],
	[/\b(?:\d{1,3}\.){3}\d{1,3}(?:\/\d{1,2})?\b/g, 94],
	[/\b[0-9a-f]{4}\.[0-9a-f]{4}\.[0-9a-f]{4}\b/gi, 95]
];

// eslint-disable-next-line no-control-regex
const ESCAPE = /\x1b(?:\[[0-?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\)|[@-_])/g;

function paint(text: string): string {
	const colors = new Uint8Array(text.length);
	let any = false;
	for (const [rule, color] of RULES) {
		for (const m of text.matchAll(rule)) {
			if (colors[m.index]) continue;
			colors.fill(color, m.index, m.index + m[0].length);
			any = true;
		}
	}
	if (!any) return text;
	let out = '';
	let now = 0;
	for (let i = 0; i < text.length; i++) {
		const next = colors[i] ?? 0;
		if (next !== now) {
			out += next ? `\x1b[${next}m` : '\x1b[39m';
			now = next;
		}
		out += text[i];
	}
	return now ? `${out}\x1b[39m` : out;
}

export function highlighter() {
	/** The device has chosen a color of its own. */
	let colored = false;
	return (text: string): string => {
		let out = '';
		let at = 0;
		const plain = (end: number) => {
			const piece = text.slice(at, end);
			out += colored ? piece : paint(piece);
		};
		for (const m of text.matchAll(ESCAPE)) {
			plain(m.index);
			out += m[0];
			at = m.index + m[0].length;
			if (m[0].endsWith('m') && m[0].startsWith('\x1b[')) {
				for (const code of m[0].slice(2, -1).split(';').map(Number)) {
					if (code === 0 || code === 39) colored = false;
					else if ((code >= 30 && code <= 38) || (code >= 90 && code <= 97)) colored = true;
				}
			}
		}
		plain(text.length);
		return out;
	};
}
