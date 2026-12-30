/**
 * For an area with nothing but text in it: while it has more than it shows, the keyboard can
 * reach it and scroll it.
 */
export function scrolls(area: HTMLElement) {
	const check = () => {
		const more = area.scrollHeight > area.clientHeight || area.scrollWidth > area.clientWidth;
		if (more) area.tabIndex = 0;
		else area.removeAttribute('tabindex');
	};
	const size = new ResizeObserver(check);
	const content = new MutationObserver(check);
	size.observe(area);
	content.observe(area, { childList: true, characterData: true, subtree: true });
	check();
	return () => {
		size.disconnect();
		content.disconnect();
	};
}
