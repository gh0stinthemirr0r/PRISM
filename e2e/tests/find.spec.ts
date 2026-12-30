import { expect, test } from './app.ts';

test('a search in the ports list means what it says', async ({ page, prism }) => {
	await prism.open('/ports');
	const search = page.getByRole('combobox', { name: 'Search' });
	await search.fill('device:HQ-ASW01 status:connected');
	await search.press('Escape');
	const { total } = await prism.ports('device:HQ-ASW01 status:connected');
	expect(total).toBeGreaterThan(20);
	await expect(page.locator('main')).toContainText(`${total}`);
	// The address holds the search, so it can be sent to a colleague.
	await expect(page).toHaveURL(
		/q=device%3AHQ-ASW01\+status%3Aconnected|q=device%3AHQ-ASW01%20status%3Aconnected/
	);
	await page.reload();
	await expect(search).toHaveValue('device:HQ-ASW01 status:connected');
});

test('a mistake in a search is pointed out and nothing is hidden', async ({ page, prism }) => {
	await prism.open('/ports');
	const search = page.getByRole('combobox', { name: 'Search' });
	await search.fill('idel:>90');
	await expect(search).toHaveAttribute('aria-invalid', 'true');
	await expect(page.locator('.query')).toContainText('idel');
});

test('everything can be reached from the keyboard', async ({ page, prism }) => {
	await prism.open('/devices');
	await page.keyboard.press('/');
	await expect(page.getByRole('combobox', { name: 'Search' })).toBeFocused();
	await page.keyboard.press('Control+k');
	const find = page.getByRole('combobox', { name: 'Find' });
	await expect(find).toBeFocused();
	await find.fill('HQ-ASW01');
	await expect(page.getByRole('option', { name: /HQ-ASW01/ }).first()).toHaveAttribute(
		'aria-selected',
		'true'
	);
	await page.keyboard.press('Enter');
	await expect(page.getByRole('heading', { name: 'HQ-ASW01', level: 1 })).toBeVisible();
});

test('a port opens beside the list and closes again', async ({ page, prism }) => {
	const device = await prism.device('HQ-ASW01');
	await prism.open('/ports?q=device:HQ-ASW01');
	await page
		.getByRole('row', { name: /Gi1\/0\/1\b/ })
		.first()
		.click();
	await expect(page).toHaveURL(new RegExp(`port=${device.id}%3A`));
	const panel = page.getByRole('complementary').filter({ hasText: 'HQ-ASW01' });
	await expect(panel).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(panel).toHaveCount(0);
	await expect(page).not.toHaveURL(/port=/);
});
