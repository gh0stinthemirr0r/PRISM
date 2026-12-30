/** The changes PRISM knows how to plan. */
import History from '@lucide/svelte/icons/history';
import Power from '@lucide/svelte/icons/power';
import Recycle from '@lucide/svelte/icons/recycle';
import ShieldCheck from '@lucide/svelte/icons/shield-check';
import SlidersHorizontal from '@lucide/svelte/icons/sliders-horizontal';
import SquareChevronRight from '@lucide/svelte/icons/square-chevron-right';
import type { Kind } from './draft.svelte.ts';

export const KINDS: { id: Kind; label: string; about: string; icon: typeof Power }[] = [
	{ id: 'park', label: 'Take back ports', about: 'Shut down unused ports and note why', icon: Recycle },
	{ id: 'enable', label: 'Turn ports on', about: 'Put parked ports back into service', icon: Power },
	{
		id: 'configure',
		label: 'Configure ports',
		about: 'VLAN, description, speed, PoE and more',
		icon: SlidersHorizontal
	},
	{
		id: 'remediate',
		label: 'Fix policy findings',
		about: 'Apply the fix of a rule wherever it fails',
		icon: ShieldCheck
	},
	{
		id: 'custom',
		label: 'Run your own commands',
		about: 'Checked and undoable like the rest',
		icon: SquareChevronRight
	},
	{
		id: 'restore',
		label: 'Restore a configuration',
		about: 'An earlier one, or a few of its sections',
		icon: History
	}
];

export const KIND: Record<string, string> = {
	...Object.fromEntries(KINDS.map((k) => [k.id, k.label])),
	undo: 'Undo'
};

/** Work that still needs somebody. */
export const isOpen = (state: string) => state === 'draft' || state === 'approved' || state === 'running';
