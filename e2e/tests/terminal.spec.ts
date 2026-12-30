import { expect, test } from './app.ts';

test('a terminal shows what the switch answers', async ({ page, prism }) => {
	const device = await prism.device('HQ-ASW04');
	await prism.open(`/devices/${device.id}`);
	await prism.button('Terminal').click();
	await expect.poll(async () => (await prism.ask('terminals.list')).filter((t) => !t.closed).length).toBe(1);
	const [terminal] = (await prism.ask('terminals.list')).filter((t) => !t.closed);
	await expect(page.locator('.xterm')).toBeVisible();
	const shown = async () => {
		const { data } = await prism.ask('terminals.attach', { id: terminal!.id });
		return Buffer.from(data, 'base64').toString('utf8');
	};
	await expect.poll(shown).toContain('HQ-ASW04');
	await page.keyboard.type('show version\n');
	await expect.poll(shown).toContain('Cisco IOS');

	// Several lines at once are shown before they are sent.
	await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
	await page.evaluate(() => navigator.clipboard.writeText('configure terminal\nreload\n'));
	await page.keyboard.press('Control+Shift+V');
	await expect(prism.dialog).toContainText('Paste 2 lines?');
	await expect(prism.dialog).toContainText('can interrupt service or cannot be undone');
	await prism.button('Cancel', prism.dialog).click();
	expect(await shown()).not.toContain('configure terminal');
	await prism.ask('terminals.close', { id: terminal!.id });
});
