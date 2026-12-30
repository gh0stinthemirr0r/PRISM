/** Where every port sits on the front of a switch, and how it is drawn. */
import type { WallPort } from '#lib/api/types.ts';
import type { Lens, Shape } from './lenses.ts';

export interface Cell {
	/** Index into the device's ports. */
	at: number;
	x: number;
	y: number;
}

export interface Plate {
	cells: Cell[];
	width: number;
	height: number;
}

export interface Size {
	cell: number;
	gap: number;
}

/** `Gi1/0/12` → member 1, block `Gi0`, number 12. */
export function place(name: string): { row: number; block: string; number: number } {
	const m = /^([A-Za-z-]+)([\d/.]+)$/.exec(name);
	const path = (m?.[2] ?? '').split('/').map(Number);
	const number = path.at(-1) ?? 0;
	const row = path.length > 1 ? (path[0] ?? 0) : 0;
	// Ports of one module belong together, whatever speed their names promise.
	return { row, block: path.slice(1, -1).join('/'), number };
}

/** Odd ports on top, even ones below, a member of a stack or a line card per row. */
export function layout(ports: readonly WallPort[], { cell, gap }: Size): Plate {
	const rows = new Map<number, Map<string, { at: number; number: number }[]>>();
	ports.forEach((p, at) => {
		const { row, block, number } = place(p[0]);
		const blocks = rows.get(row) ?? rows.set(row, new Map()).get(row)!;
		(blocks.get(block) ?? blocks.set(block, []).get(block)!).push({ at, number });
	});
	// A management port on its own sits at the end of the first row, as on the real thing.
	const [first = 0, ...others] = [...rows.keys()].sort((a, b) => a - b);
	if (first === 0 && others.length) {
		const target = rows.get(others[0]!)!;
		for (const [block, members] of rows.get(0)!) target.set(`zz${block}`, members);
		rows.delete(0);
	}
	const pitch = cell + gap;
	const cells: Cell[] = [];
	let width = 0;
	let y = 0;
	for (const [, blocks] of [...rows].sort((a, b) => a[0] - b[0])) {
		let x = 0;
		for (const [, block] of [...blocks].sort((a, b) =>
			a[0].localeCompare(b[0], undefined, { numeric: true })
		)) {
			block.sort((a, b) => a.number - b.number);
			// Some modules start at 0, some at 1.
			const first = block[0]?.number === 0 ? 0 : 1;
			// Two modules can share a block, such as Gi1/1/1 and Te1/1/1.
			const seen = new Map<number, number>();
			let columns = 0;
			for (const p of block) {
				const again = seen.get(p.number) ?? 0;
				seen.set(p.number, again + 1);
				const column = Math.floor((p.number - first) / 2) + again * Math.ceil(block.length / 2);
				cells.push({ at: p.at, x: x + column * pitch, y: y + ((p.number - first) % 2) * pitch });
				columns = Math.max(columns, column + 1);
			}
			x += columns * pitch + gap + 2;
		}
		width = Math.max(width, x - gap * 2 - 2);
		y += 2 * pitch + 3;
	}
	return { cells, width: Math.max(width, 1), height: Math.max(y - gap - 3, 1) };
}

/** How wide a plate is in ports, and how many gaps between blocks it has. */
export function extent(ports: readonly WallPort[]): { ports: number; gaps: number } {
	const one = layout(ports, { cell: 1, gap: 0 }).width;
	const across = layout(ports, { cell: 2, gap: 0 }).width - one;
	return { ports: Math.max(1, across), gaps: Math.max(0, (one - across) / 2) };
}

/** As many plates side by side as look right, and ports as large as that allows. */
export function fit(
	width: number,
	widest: { ports: number; gaps: number },
	ports: number
): { size: Size; columns: number } {
	const ideal = ports > 8000 ? 7 : ports > 2500 ? 9 : 12;
	const room = width - 40;
	let best = { size: { cell: 9, gap: 2 }, columns: 1 };
	let off = Infinity;
	for (let columns = 1; columns <= 12; columns++) {
		const each = (room + 26) / columns - 26;
		const pitch = Math.min(16, Math.floor((each - 4 - widest.gaps * 4) / widest.ports));
		if (pitch < 6) break;
		if (Math.abs(pitch - ideal) < off) {
			off = Math.abs(pitch - ideal);
			const gap = pitch > 8 ? 2 : 1;
			best = { size: { cell: pitch - gap, gap }, columns };
		}
	}
	return best;
}

export function hit(plate: Plate, size: Size, x: number, y: number): number {
	// The gap belongs to the port next to it, so there is always something under the pointer.
	const reach = size.gap / 2;
	const c = plate.cells.find(
		(c) => x >= c.x - reach && x < c.x + size.cell + reach && y >= c.y - reach && y < c.y + size.cell + reach
	);
	return c ? c.at : -1;
}

function mark(g: CanvasRenderingContext2D, shape: Shape, x: number, y: number, s: number) {
	switch (shape) {
		case 'full':
			return g.fillRect(x, y, s, s);
		case 'most': {
			const inset = Math.max(1, Math.round(s * 0.16));
			return g.fillRect(x + inset, y + inset, s - 2 * inset, s - 2 * inset);
		}
		case 'small': {
			const inset = Math.round(s * 0.32);
			return g.fillRect(x + inset, y + inset, s - 2 * inset, s - 2 * inset);
		}
		case 'half':
			g.beginPath();
			g.moveTo(x, y);
			g.lineTo(x + s, y + s);
			g.lineTo(x, y + s);
			g.closePath();
			return g.fill();
		case 'ring':
			g.lineWidth = 1;
			return g.strokeRect(x + 0.5, y + 0.5, s - 1, s - 1);
		case 'cross': {
			g.fillRect(x, y, s, s);
			g.save();
			g.globalCompositeOperation = 'destination-out';
			g.lineWidth = Math.max(1.2, s / 6);
			g.beginPath();
			g.moveTo(x + s * 0.25, y + s * 0.25);
			g.lineTo(x + s * 0.75, y + s * 0.75);
			g.moveTo(x + s * 0.75, y + s * 0.25);
			g.lineTo(x + s * 0.25, y + s * 0.75);
			g.stroke();
			g.restore();
		}
	}
}

/** Draw one key of a lens into a legend. */
export function swatch(canvas: HTMLCanvasElement, shape: Shape, color: string) {
	const s = 11;
	const scale = devicePixelRatio || 1;
	canvas.width = canvas.height = Math.round(s * scale);
	canvas.style.width = canvas.style.height = `${s}px`;
	const g = canvas.getContext('2d');
	if (!g) return;
	g.scale(scale, scale);
	g.fillStyle = g.strokeStyle = getComputedStyle(canvas).getPropertyValue(color);
	mark(g, shape, 0, 0, s);
}

export interface Paint {
	lens: Lens;
	/** Only these keys stay bright, or all of them. */
	only: number | null;
	selected: (at: number) => boolean;
	focus: number;
	colors: (name: string) => string;
}

export function draw(
	canvas: HTMLCanvasElement,
	ports: readonly WallPort[],
	plate: Plate,
	size: Size,
	paint: Paint
) {
	const scale = devicePixelRatio || 1;
	const pad = 2;
	const width = plate.width + 2 * pad;
	const height = plate.height + 2 * pad;
	canvas.width = Math.round(width * scale);
	canvas.height = Math.round(height * scale);
	const g = canvas.getContext('2d');
	if (!g) return;
	g.scale(scale, scale);
	g.translate(pad, pad);
	const { cell } = size;
	for (const { at, x, y } of plate.cells) {
		const p = ports[at];
		if (!p) continue;
		const k = paint.lens.of(p);
		const look = paint.lens.keys[k];
		if (!look || (paint.only !== null && paint.only !== k)) {
			g.fillStyle = paint.colors('--p-off');
			g.fillRect(x, y, cell, cell);
		} else {
			g.fillStyle = g.strokeStyle = paint.colors(look.color);
			if (look.shape !== 'full' && look.shape !== 'cross' && look.shape !== 'ring') {
				const ink = g.fillStyle;
				g.fillStyle = paint.colors('--p-off');
				g.fillRect(x, y, cell, cell);
				g.fillStyle = ink;
			}
			mark(g, look.shape, x, y, cell);
		}
		if (paint.selected(at) || paint.focus === at) {
			g.strokeStyle = paint.colors(paint.focus === at ? '--focus' : '--ink');
			g.lineWidth = 1.5;
			g.strokeRect(x - 1, y - 1, cell + 2, cell + 2);
		}
	}
}
