/** The pages, in the order someone would work through them. */
import Activity from '@lucide/svelte/icons/activity';
import CalendarClock from '@lucide/svelte/icons/calendar-clock';
import EthernetPort from '@lucide/svelte/icons/ethernet-port';
import FileDiff from '@lucide/svelte/icons/file-diff';
import Gauge from '@lucide/svelte/icons/gauge';
import GitPullRequestArrow from '@lucide/svelte/icons/git-pull-request-arrow';
import LayoutGrid from '@lucide/svelte/icons/layout-grid';
import Plug from '@lucide/svelte/icons/plug';
import Recycle from '@lucide/svelte/icons/recycle';
import ScrollText from '@lucide/svelte/icons/scroll-text';
import Server from '@lucide/svelte/icons/server';
import Settings from '@lucide/svelte/icons/settings';
import ShieldCheck from '@lucide/svelte/icons/shield-check';
import SquareTerminal from '@lucide/svelte/icons/square-terminal';
import Waypoints from '@lucide/svelte/icons/waypoints';

export interface Page {
	href: string;
	label: string;
	icon: typeof Activity;
	/** What it is good for, for people who search by task. */
	about: string;
}

const page = (href: string, label: string, icon: typeof Activity, about: string): Page => ({
	href,
	label,
	icon,
	about
});

export const NAV: { label: string; pages: Page[] }[] = [
	{ label: '', pages: [page('/', 'Overview', LayoutGrid, 'Every port at once, and what needs attention')] },
	{
		label: 'Estate',
		pages: [
			page('/devices', 'Devices', Server, 'Switches, their software and health'),
			page('/ports', 'Ports', EthernetPort, 'Search every interface'),
			page('/topology', 'Topology', Waypoints, 'How devices are connected'),
			page('/capacity', 'Capacity', Gauge, 'Port use, models, VLANs and forecasts')
		]
	},
	{
		label: 'Assurance',
		pages: [
			page('/compliance', 'Compliance', ShieldCheck, 'Policy rules, 802.1X and exceptions'),
			page('/configs', 'Configs', FileDiff, 'Search configurations and see what changed'),
			page('/audit', 'Audit', ScrollText, 'Who did what, and proof that the log is intact')
		]
	},
	{
		label: 'Operate',
		pages: [
			page('/reclaim', 'Reclaim', Recycle, 'Take back unused ports'),
			page('/changes', 'Changes', GitPullRequestArrow, 'Plan, rehearse, approve, run and undo'),
			page('/terminal', 'Terminal', SquareTerminal, 'SSH and serial consoles'),
			page('/automation', 'Automation', CalendarClock, 'Schedules and reports')
		]
	},
	{
		label: 'Set up',
		pages: [
			page('/sources', 'Sources', Plug, 'Catalyst Center, imports and credentials'),
			page('/settings', 'Settings', Settings, 'Guard rails, approvers, lock and theme')
		]
	}
];

/** Reached from the top bar. */
export const ACTIVITY = page('/activity', 'Activity', Activity, 'Jobs that run now and that ran before');

export const PAGES = [...NAV.flatMap((g) => g.pages), ACTIVITY];
