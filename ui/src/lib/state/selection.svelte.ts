/** Ports someone picked, on the wall or in a table, to do something with. */
import { SvelteMap } from 'svelte/reactivity';
import type { PortKey } from '#lib/api/types.ts';

class Selection {
	/** `7 Gi1/0/3` → the port and the name of its switch. */
	#ports = new SvelteMap<string, PortKey & { hostname: string }>();

	static key = (deviceId: number, port: string) => `${deviceId} ${port}`;

	get size() {
		return this.#ports.size;
	}
	get devices() {
		return new Set([...this.#ports.values()].map((p) => p.deviceId)).size;
	}
	has(deviceId: number, port: string) {
		return this.#ports.has(Selection.key(deviceId, port));
	}
	add(deviceId: number, port: string, hostname: string) {
		this.#ports.set(Selection.key(deviceId, port), { deviceId, port, hostname });
	}
	remove(deviceId: number, port: string) {
		this.#ports.delete(Selection.key(deviceId, port));
	}
	toggle(deviceId: number, port: string, hostname: string) {
		if (this.has(deviceId, port)) this.remove(deviceId, port);
		else this.add(deviceId, port, hostname);
	}
	clear() {
		this.#ports.clear();
	}
	list(): PortKey[] {
		return [...this.#ports.values()].map(({ deviceId, port }) => ({ deviceId, port }));
	}
}

export const selection = new Selection();
