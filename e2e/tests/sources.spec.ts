import { expect, test } from './app.ts';

test('a pasted list is read before anything is added', async ({ prism }) => {
	const before = (await prism.devices()).total;
	await prism.open('/sources?add=devices');
	await prism.dialog
		.getByLabel('Addresses')
		.fill(
			'name,address,site\nE2E-SW01,192.0.2.11,Test lab\nE2E-SW02,192.0.2.12,Test lab\nE2E-SW03,not an address,Test lab'
		);
	await expect(prism.dialog).toContainText('2 switches to add, 1 line skipped');
	await expect(prism.dialog.getByRole('row', { name: /E2E-SW01/ })).toContainText('Test lab');
	expect((await prism.devices()).total, 'nothing is added yet').toBe(before);
	await prism.button('Cancel', prism.dialog).click();
	expect((await prism.devices()).total).toBe(before);
});

test('a certificate nobody vouches for is looked at again, and compared', async ({ page, prism }) => {
	const DAY = 86_400_000;
	const lab = (await prism.ask('sources.list')).find((s) => s.lab && s.kind === 'catalyst')!;
	const before = (await prism.devices()).total;
	const login = await prism.ask('credentials.save', {
		name: 'E2E controller',
		username: 'prism',
		password: 'lab-only'
	});
	const id = await prism.ask('sources.save', {
		name: 'E2E campus',
		kind: 'catalyst',
		url: lab.url,
		// The controller has another certificate by now.
		tls: { kind: 'pinned', sha256: '0'.repeat(64), until: new Date(Date.now() + 9 * DAY).toISOString() },
		apiCredential: login
	});
	const source = async () => (await prism.ask('sources.list')).find((s) => s.id === id)!;
	try {
		await prism.open('/sources');
		await expect(page.getByText('The trust in its certificate ends on')).toBeVisible();
		const row = page.getByRole('row', { name: /E2E campus/ });
		await prism.button('Synchronize', row).click();
		await expect(page.getByText('certificate is not trusted')).toBeVisible();

		await prism.button('Look at the certificate').click();
		await expect(prism.dialog).toContainText('It is not the certificate PRISM has trusted so far.');
		expect((await source()).tls, 'looking changes nothing').toMatchObject({ sha256: '0'.repeat(64) });
		await prism.button('Trust and connect', prism.dialog).click();
		await expect(prism.dialog).toHaveCount(0);

		// It is tried again without another click.
		await expect.poll(async () => (await source()).lastSync).not.toBeNull();
		await expect(prism.button('Look at the certificate')).toHaveCount(0);
		const { tls, confirmBy, lastError } = await source();
		expect({ confirmBy, lastError }).toEqual({ confirmBy: null, lastError: null });
		expect(tls.kind === 'pinned' && Date.parse(tls.until!)).toBeGreaterThan(Date.now() + 360 * DAY);
	} finally {
		await prism.ask('sources.remove', { id });
		await prism.ask('credentials.remove', { id: login });
	}
	expect((await prism.devices()).total).toBe(before);
});
