import { expect, test } from '@playwright/test';
import { EMPTY, TOKEN } from '../playwright.config.ts';

test('without the token nobody gets in', async ({ page }) => {
	await page.goto('/');
	await expect(page.getByRole('heading', { name: 'No access' })).toBeVisible();
	await expect(page.locator('nav')).toHaveCount(0);
});

test('the token does not stay in the address', async ({ page }) => {
	await page.goto(`/#token=${TOKEN}`);
	await expect(page.getByRole('link', { name: 'Devices' })).toBeVisible();
	expect(page.url()).not.toContain(TOKEN);
	await page.reload();
	await expect(page.getByRole('link', { name: 'Devices' })).toBeVisible();
});

test('somebody new can try PRISM without having a network', async ({ page }) => {
	await page.goto(`http://127.0.0.1:${EMPTY}/#token=${TOKEN}`);
	await expect(page.getByRole('heading', { name: 'See every port of your network' })).toBeVisible();
	await page.getByRole('button', { name: /Try it on a simulated network/ }).click();
	await expect(page.getByRole('link', { name: 'Simulated network' })).toBeVisible();
	// What the simulated network is about: three of its switches have faults that PRISM explains.
	await expect(page.locator('main')).toContainText('rejected the login', {
		timeout: 30_000
	});
});
