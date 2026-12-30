/** The one tooltip for things drawn on a canvas or an SVG. */
class Tip {
	at = $state.raw<{ x: number; y: number; title: string; lines: string[] }>();
	show(e: { clientX: number; clientY: number }, title: string, lines: string[]) {
		this.at = { x: e.clientX, y: e.clientY, title, lines };
	}
	hide() {
		this.at = undefined;
	}
}
export const tip = new Tip();
