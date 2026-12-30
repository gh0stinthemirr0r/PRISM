import { isDesktop, keepToken } from '#lib/api/client.ts';

/** Runs before the first page is shown and before anything reads the address. */
export function init() {
	if (isDesktop) addEventListener('contextmenu', ownMenu);
	else keepToken();
}

/** "Reload" and "Save as" mean nothing in a program. Text keeps its menu for copying and pasting. */
function ownMenu(e: MouseEvent) {
	const target = e.target as HTMLElement;
	if (!target.closest('input, textarea, [contenteditable]') && getSelection()?.isCollapsed !== false)
		e.preventDefault();
}
