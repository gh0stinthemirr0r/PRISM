import { expect, test } from './app.ts';

test('a rule leads to a fix, and an accepted deviation counts no more', async ({ page, prism }) => {
	const rules = await prism.ask('policy.rules');
	const rule = rules.find((r) => r.fail > 1 && r.scope === 'device')!;
	await prism.open(`/compliance?rule=${encodeURIComponent(rule.rule)}`);
	const title = page.getByRole('heading', { name: rule.title, level: 2 });
	await expect(title).toBeVisible();
	const failing = page.getByRole('heading', { name: /^Fails on/ });
	const before = await failing.textContent();

	await page.locator('main table').getByRole('button', { name: 'Accept', exact: true }).first().click();
	await prism.dialog
		.getByLabel(/reason|why/i)
		.first()
		.fill('Replaced next quarter.');
	await prism.dialog.getByRole('button', { name: /^Accept/ }).click();
	await expect(prism.dialog).toHaveCount(0);
	await expect(failing).not.toHaveText(before!);
	const [accepted] = await prism.ask('exceptions.list');
	expect(accepted).toMatchObject({
		rule: rule.rule,
		reason: 'Replaced next quarter.'
	});
	await prism.ask('exceptions.remove', { id: accepted!.id });
	await expect(failing).toHaveText(before!);
});
