/** What a change should touch, carried from wherever it was picked to the planner. */
import { goto } from '$app/navigation';
import type { PortKey, PortSettings } from '#lib/api/types.ts';

/** What a person can ask for. The engine calls these intents. */
export type Kind = 'park' | 'enable' | 'configure' | 'remediate' | 'custom' | 'restore';

export interface Draft {
	kind: Kind;
	ports: PortKey[];
	devices: number[];
	/** Everything that matches, instead of a list. */
	query: string;
	title: string;
	rules: string[];
	settings: PortSettings;
	version: number;
	sections: string[];
}

const empty = (): Draft => ({
	kind: 'park',
	ports: [],
	devices: [],
	query: '',
	title: '',
	rules: [],
	settings: {},
	version: 0,
	sections: []
});

class Planner {
	draft = $state.raw<Draft>(empty());

	/** Open the planner with a choice already made. */
	start(kind: Kind, what: Partial<Omit<Draft, 'kind'>> = {}) {
		this.draft = { ...empty(), ...what, kind };
		return goto(`/changes/new?kind=${kind}`);
	}
	reset() {
		this.draft = empty();
	}
}

export const planner = new Planner();
