/**
 * Lenses: ways to look at every port at once.
 *
 * Any two ports can end up side by side, so a lens has at most three hues. Size and
 * shape say the same thing a second time, for people who do not see the hues apart.
 */
import type { WallPort } from '#lib/api/types.ts';

/** `[name, status, role, reclaim, identity, severity, idle days, vlan, watts, speed, utilization]` */
const STATUS = 1;
const ROLE = 2;
const RECLAIM = 3;
const IDENTITY = 4;
const SEVERITY = 5;
const IDLE = 6;
const VLAN = 7;
const WATTS = 8;
const SPEED = 9;
const USE = 10;

export type Shape = 'full' | 'most' | 'small' | 'half' | 'ring' | 'cross';

export interface Key {
	label: string;
	/** A CSS variable. */
	color: string;
	shape: Shape;
	/** The search that lists these ports. */
	query: string;
}

export interface Lens {
	id: string;
	label: string;
	/** The question it answers. */
	help: string;
	keys: Key[];
	/** Index into `keys`, or -1 when this lens has nothing to say about the port. */
	of(p: WallPort): number;
}

const key = (label: string, color: string, shape: Shape, query: string): Key => ({
	label,
	color,
	shape,
	query
});
const step = (v: number, limits: number[]) => {
	const i = limits.findIndex((l) => v < l);
	return i < 0 ? limits.length : i;
};

const INFRASTRUCTURE = new Set(['uplink', 'trunk', 'channel-member', 'routed']);
const EDGE = new Set(['access', 'access-voice']);

export const LENSES: Lens[] = [
	{
		id: 'status',
		label: 'Status',
		help: 'What is plugged in and working?',
		keys: [
			key('Connected', '--good', 'full', 'status:connected'),
			key('Not connected', '--p-quiet', 'most', 'status:not-connected'),
			key('Shut down', '--p-ring', 'ring', 'status:admin-down'),
			key('Err-disabled', '--critical', 'cross', 'status:err-disabled')
		],
		of: (p) => ['connected', 'not-connected', 'admin-down', 'err-disabled'].indexOf(p[STATUS])
	},
	{
		id: 'problems',
		label: 'Problems',
		help: 'Where is something wrong?',
		keys: [
			key('Critical', '--critical', 'cross', 'severity:critical'),
			key('High', '--serious', 'full', 'severity:high'),
			key('Medium', '--warn', 'most', 'severity:medium'),
			key('Low', '--p-quiet', 'small', 'severity:low,info')
		],
		of: (p) => (p[SEVERITY] ? { critical: 0, high: 1, medium: 2, low: 3, info: 3 }[p[SEVERITY]] : -1)
	},
	{
		id: 'reclaim',
		label: 'Reclaim',
		help: 'Which unused ports can be taken back?',
		keys: [
			key('Ready', '--c1', 'full', 'reclaim:ready'),
			key('Needs a look', '--c2', 'half', 'reclaim:review'),
			key('Not idle long enough', '--p-quiet', 'most', 'reclaim:waiting'),
			key('Protected', '--p-ring', 'ring', 'reclaim:blocked'),
			key('Parked', '--p-quiet', 'small', 'reclaim:parked')
		],
		of: (p) =>
			p[STATUS] === 'connected' ? -1 : ['ready', 'review', 'waiting', 'blocked', 'parked'].indexOf(p[RECLAIM])
	},
	{
		id: 'idle',
		label: 'Idle time',
		help: 'How long has nothing used it?',
		keys: [
			key('Under 30 days', '--s1', 'full', 'status:not-connected idle<30'),
			key('30 to 90', '--s2', 'full', 'status:not-connected idle>=30 idle<90'),
			key('90 to 180', '--s3', 'full', 'status:not-connected idle>=90 idle<180'),
			key('180 to 365', '--s4', 'full', 'status:not-connected idle>=180 idle<365'),
			key('Over a year', '--s6', 'full', 'status:not-connected idle>=365'),
			key('Unknown', '--p-ring', 'ring', 'status:not-connected idle:unknown')
		],
		of: (p) => (p[STATUS] !== 'not-connected' ? -1 : p[IDLE] < 0 ? 5 : step(p[IDLE], [30, 90, 180, 365]))
	},
	{
		id: 'identity',
		label: '802.1X',
		help: 'Does it check who is connecting?',
		keys: [
			key('Missing', '--critical', 'full', 'identity:non-compliant'),
			key('Partial', '--warn', 'half', 'identity:partial'),
			key('Complete', '--good', 'small', 'identity:compliant'),
			key('Unknown', '--p-ring', 'ring', 'identity:unknown')
		],
		of: (p) => ['non-compliant', 'partial', 'compliant', 'unknown'].indexOf(p[IDENTITY])
	},
	{
		id: 'role',
		label: 'Role',
		help: 'What is each port for?',
		keys: [
			key('Edge', '--c1', 'full', 'role:access,access-voice'),
			key('Access point', '--c3', 'half', 'role:access-point'),
			key('Uplink or trunk', '--c2', 'full', 'role:uplink,trunk,channel-member,routed'),
			key('Not configured', '--p-quiet', 'small', 'role:unconfigured')
		],
		of: (p) => {
			const r = p[ROLE];
			if (EDGE.has(r)) return 0;
			if (r === 'access-point') return 1;
			if (INFRASTRUCTURE.has(r)) return 2;
			return r === 'unconfigured' ? 3 : -1;
		}
	},
	{
		id: 'power',
		label: 'PoE',
		help: 'Where does the power go?',
		keys: [
			key('Under 7 W', '--h1', 'full', 'watts>0 watts<7'),
			key('7 to 15 W', '--h2', 'full', 'watts>=7 watts<15'),
			key('15 to 30 W', '--h3', 'full', 'watts>=15 watts<30'),
			key('Over 30 W', '--h5', 'full', 'watts>=30')
		],
		of: (p) => (p[WATTS] > 0 ? step(p[WATTS], [7, 15, 30]) : -1)
	},
	{
		id: 'speed',
		label: 'Speed',
		help: 'How fast are the links?',
		keys: [
			key('100 Mb/s or less', '--c2', 'half', 'status:connected speed<=100'),
			key('1 Gb/s', '--s2', 'full', 'status:connected speed:1000'),
			key('2.5 to 5 Gb/s', '--s3', 'full', 'status:connected speed>1000 speed<=5000'),
			key('10 Gb/s', '--s5', 'full', 'status:connected speed>5000 speed<=10000'),
			key('25 Gb/s or more', '--s6', 'full', 'status:connected speed>10000')
		],
		of: (p) => (p[STATUS] !== 'connected' || !p[SPEED] ? -1 : step(p[SPEED], [101, 1001, 5001, 10_001]))
	},
	{
		id: 'load',
		label: 'Load',
		help: 'Which links are busy right now?',
		keys: [
			key('Under 1%', '--s1', 'full', 'status:connected util<1'),
			key('1 to 10%', '--s2', 'full', 'status:connected util>=1 util<10'),
			key('10 to 40%', '--s4', 'full', 'status:connected util>=10 util<40'),
			key('Over 40%', '--c2', 'half', 'status:connected util>=40')
		],
		of: (p) => (p[STATUS] !== 'connected' ? -1 : step(p[USE], [1, 10, 40]))
	}
];

/** One VLAN against the rest: its ports, trunks, and everything else. */
export function vlanLens(vlan: number): Lens {
	return {
		id: 'vlan',
		label: 'VLAN',
		help: `Where is VLAN ${vlan}?`,
		keys: [
			key(`VLAN ${vlan}`, '--c1', 'full', `vlan:${vlan}`),
			key('Other VLANs', '--p-quiet', 'small', `-vlan:${vlan}`)
		],
		of: (p) => (p[VLAN] === vlan ? 0 : p[VLAN] ? 1 : -1)
	};
}
