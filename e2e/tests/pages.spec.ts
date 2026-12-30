import AxeBuilder from '@axe-core/playwright';
import { expect, test } from './app.ts';

/** Every page, in both themes: usable without a mouse or perfect sight, and nothing cut off. */
const PAGES = [
	'/',
	'/devices',
	'/devices/{device}',
	'/devices/{device}?tab=policy',
	'/devices/{device}?tab=config',
	'/devices/{device}?tab=access',
	'/devices/{device}?tab=data',
	'/ports',
	'/ports?port={device}:GigabitEthernet1/0/1',
	'/topology',
	'/capacity',
	'/compliance',
	'/compliance?tab=packs',
	'/compliance?tab=exceptions',
	'/compliance/packs/access-layer',
	'/compliance/packs/new?from=vty-timeout',
	'/configs',
	'/audit',
	'/reclaim',
	'/changes',
	'/changes/new',
	'/changes/new?kind=custom',
	'/changes/{plan}',
	'/terminal',
	'/automation',
	'/sources',
	'/sources?add=devices',
	'/activity',
	'/settings'
];

/** Runs in the page: what reaches out of the window, and fields that lie on top of each other. */
function misplaced(): string[] {
	const fields = [...document.querySelectorAll('main :is(input, select, textarea)')]
		.map((e) => ({ e, box: e.getBoundingClientRect() }))
		.filter(({ box }) => box.width > 1 && box.height > 1);
	const name = (e: Element) =>
		e.getAttribute('aria-label') ?? e.closest('label')?.textContent?.trim() ?? e.outerHTML;
	const wide = document.documentElement;
	return [
		...(wide.scrollWidth > wide.clientWidth ? [`the page is ${wide.scrollWidth} wide`] : []),
		...fields.flatMap(({ e, box: a }, i) => [
			...(a.right > innerWidth ? [`${name(e)} is cut off`] : []),
			...fields
				.slice(i + 1)
				.filter(
					({ box: b }) =>
						Math.min(a.right, b.right) - Math.max(a.left, b.left) > 1 &&
						Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > 1
				)
				.map((other) => `${name(e)} covers ${name(other.e)}`)
		])
	];
}

for (const theme of ['dark', 'light'] as const)
	test.describe(`in the ${theme} theme`, () => {
		for (const path of PAGES)
			test(path, async ({ page, prism }) => {
				const device = await prism.device('HQ-ASW01');
				const [plan] = path.includes('{plan}') ? await prism.ask('plans.list', { limit: 1 }) : [];
				test.skip(path.includes('{plan}') && !plan, 'needs a plan');
				const settings = await prism.ask('settings.get');
				await prism.ask('settings.save', { ...settings, theme });
				await prism.open(path.replace('{device}', String(device.id)).replace('{plan}', String(plan?.id)));
				await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
				await expect(page.locator('[aria-busy=true]')).toHaveCount(0);
				await expect(page).toHaveTitle(/.+ · PRISM$/);
				const { violations } = await new AxeBuilder({ page })
					.withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
					.analyze();
				const found = violations.flatMap((v) =>
					v.nodes.slice(0, 4).map((n) => `${v.id}: ${n.target.join(' ')} – ${n.failureSummary}`)
				);
				expect(found).toEqual([]);

				for (const width of [1440, 900]) {
					await page.setViewportSize({ width, height: 800 });
					expect(await page.evaluate(misplaced), `${width} pixels wide`).toEqual([]);
				}
			});
	});
