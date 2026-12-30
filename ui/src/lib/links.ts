/** Where things live. Anything worth looking at has an address. */
import { goto } from '$app/navigation';
import { page } from '$app/state';

export const portsWith = (query: string) => `/ports?q=${encodeURIComponent(query)}`;
export const devicesWith = (query: string) => `/devices?q=${encodeURIComponent(query)}`;

/** The address of this page with some parameters changed. An empty value removes one. */
export function withParams(changes: Record<string, string | null | undefined>): string {
	const params = new URLSearchParams(page.url.search);
	for (const [k, v] of Object.entries(changes)) {
		if (v) params.set(k, v);
		else params.delete(k);
	}
	const text = params.toString();
	return text ? `${page.url.pathname}?${text}` : page.url.pathname;
}

/** Change the address without starting over at the top of the page. */
export const setParams = (changes: Record<string, string | null | undefined>, replace = true) =>
	goto(withParams(changes), { replace, reset: false });

/** Show one port beside whatever is on screen. The back button closes it. */
export const openPort = (deviceId: number, port: string) =>
	setParams({ port: `${deviceId}:${port}` }, !!page.url.searchParams.get('port'));
export const closePort = () => setParams({ port: null });
