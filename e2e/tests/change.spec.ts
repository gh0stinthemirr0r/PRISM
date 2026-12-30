import { expect, test } from './app.ts';

test('unused ports are taken back, checked, and given back again', async ({ page, prism }) => {
	test.setTimeout(150_000);
	const device = await prism.device('HQ-ASW02');
	const ready = `device:HQ-ASW02 reclaim:ready`;
	const before = await prism.ports(ready);
	expect(before.total).toBeGreaterThan(0);

	await prism.open(`/ports?q=${encodeURIComponent(ready)}`);
	// Everything means every page of the list, so the engine is asked first.
	const all = page.getByRole('checkbox', {
		name: 'Select everything that matches'
	});
	await all.click();
	await expect(all).toBeChecked();
	await page.getByRole('checkbox', { name: 'Select this row' }).first().click();
	await expect(all, 'one is missing now').toBeChecked({ indeterminate: true });
	await page.getByRole('checkbox', { name: 'Select this row' }).first().click();
	await expect(all).toBeChecked();
	const bar = page.getByRole('region', { name: 'Selected ports' });
	await expect(bar).toContainText(`${before.total} port`);
	await prism.button('Take back', bar).click();

	await expect(page).toHaveURL(/\/changes\/new/);
	const plan = prism.button('Work out the change');
	const reason = page.getByLabel('Reason');
	await plan.click();
	await expect(reason, 'a change without a reason is not planned').toBeFocused();
	await reason.fill('Nobody has used them for months.');
	await plan.click();
	await expect(page).toHaveURL(/\/changes\/\d+$/);
	const id = Number(page.url().split('/').at(-1));

	const done = await prism.carryOut(id);
	expect(done.state).toBe('completed');
	await expect(page.getByText('Verified').first()).toBeVisible();
	await prism.idle();
	expect((await prism.ports(ready)).total).toBe(0);
	const parked = await prism.ports('device:HQ-ASW02 reclaim:parked');
	expect(parked.rows.map((p) => p.name)).toEqual(expect.arrayContaining(before.rows.map((p) => p.name)));

	await prism.button('Undo').click();
	await prism.button('Plan the undo', prism.dialog).click();
	await expect(page).not.toHaveURL(new RegExp(`/changes/${id}$`));
	const undo = Number(page.url().split('/').at(-1));
	expect((await prism.carryOut(undo)).state).toBe('completed');
	await prism.idle();
	const after = await prism.ports(ready);
	expect(after.rows.map((p) => p.name)).toEqual(before.rows.map((p) => p.name));
	expect((await prism.ask('plans.get', { id })).undoneBy).toBe(undo);

	// All of it is in the audit log, and nobody has altered that.
	const log = await prism.ask('audit.verify');
	expect(log.intact).toBe(true);
	expect((await prism.ask('devices.get', { id: device.id })).device.hostname).toBe('HQ-ASW02');
});

test('what cannot be undone cannot be approved', async ({ page, prism }) => {
	await prism.open('/changes/new?kind=custom');
	await page
		.getByRole('textbox', { name: 'Search' })
		.or(page.getByRole('combobox', { name: 'Search' }))
		.first()
		.fill('device:HQ-ASW03');
	await page.getByLabel(/^Commands for/).fill('reload');
	await page.getByLabel('Reason').fill('To see what happens.');
	await prism.button('Work out the change').click();
	await expect(page.locator('main')).toContainText(/cannot be (carried out|undone)/);
});
