import { EMPTY, TOKEN } from '../playwright.config.ts';
import { expect, test } from './app.ts';

test('a passphrase keeps others out', async ({ page }) => {
	const dialog = page.locator('dialog[open]');
	await page.goto(`http://127.0.0.1:${EMPTY}/settings#token=${TOKEN}`);
	await page.goto(`http://127.0.0.1:${EMPTY}/settings#computer`);
	await page.getByRole('button', { name: 'Set a passphrase' }).click();
	const word = 'four sensible words here';
	for (const field of await dialog.locator('input[type=password]').all()) await field.fill(word);
	await dialog.getByRole('button', { name: 'Set', exact: true }).click();
	await expect(dialog).toHaveCount(0);

	await page.getByRole('button', { name: /^Lock/ }).first().click();
	await expect(page.getByRole('heading', { name: 'PRISM is locked' })).toBeVisible();
	await expect(page.locator('nav')).toHaveCount(0);
	// The lock is in the engine, not on the screen.
	const answer = await page.request.post(`http://127.0.0.1:${EMPTY}/rpc/devices.list`, {
		headers: { 'x-prism-token': TOKEN },
		data: '{}'
	});
	expect(answer.ok()).toBe(false);
	expect(await answer.json()).toMatchObject({ code: 'locked' });

	const field = page.getByLabel('Passphrase');
	await field.fill('wrong');
	await page.getByRole('button', { name: 'Unlock' }).click();
	await expect(field).toHaveAttribute('aria-invalid', 'true');
	await field.fill(word);
	await page.getByRole('button', { name: 'Unlock' }).click();
	await expect(page.locator('main h1').first()).toBeVisible();

	await page.goto(`http://127.0.0.1:${EMPTY}/settings#computer`);
	await page.getByRole('button', { name: 'Remove', exact: true }).click();
	await dialog.locator('input[type=password]').first().fill(word);
	await dialog.getByRole('button', { name: /^Remove/ }).click();
	await expect(page.getByRole('button', { name: 'Set a passphrase' })).toBeVisible();
});
