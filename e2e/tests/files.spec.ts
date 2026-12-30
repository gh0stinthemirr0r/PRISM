import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import type { Page } from '@playwright/test';
import { expect, test } from './app.ts';

async function save(page: Page, start: () => Promise<void>) {
	const [download] = await Promise.all([page.waitForEvent('download'), start()]);
	return { name: download.suggestedFilename(), path: await download.path() };
}

test('a list can be taken along as a spreadsheet', async ({ page, prism }) => {
	await prism.open('/ports?q=device:HQ-ASW01');
	const { total } = await prism.ports('device:HQ-ASW01');
	for (const [format, check] of [
		['CSV', (b: Buffer) => expect(b.toString('utf8').trim().split(/\r?\n/)).toHaveLength(total + 1)],
		['Excel', (b: Buffer) => expect(b.subarray(0, 4).toString('latin1')).toBe('PK\u0003\u0004')]
	] as const) {
		await prism.button('Export').click();
		const file = await save(page, () => page.getByRole('button', { name: new RegExp(format) }).click());
		check(readFileSync(file.path));
	}
});

test('a backup is one file that says nothing about the network', async ({ page, prism }) => {
	await prism.open('/settings#computer');
	await prism.button('Back up').click();
	await prism.dialog.getByLabel('Passphrase for the backup').fill('a long walk by the sea');
	await prism.dialog.getByLabel('Once more').fill('a long walk by the lake');
	await prism.button('Back up', prism.dialog).click();
	await expect(prism.dialog, 'two different passphrases are no passphrase').toBeVisible();
	await prism.dialog.getByLabel('Once more').fill('a long walk by the sea');
	const file = await save(page, () => prism.button('Back up', prism.dialog).click());
	expect(file.name).toMatch(/^PRISM \d{4}-\d\d-\d\d\.prism-backup$/);
	const bytes = readFileSync(file.path);
	const first = JSON.parse(bytes.subarray(0, bytes.indexOf(10)).toString('utf8')) as object;
	expect(first).toMatchObject({ format: 'prism-backup/1', protected: false });
	expect(bytes.length).toBeGreaterThan(100_000);
	for (const known of ['HQ-ASW01', 'SQLite format', '10.10.0.11']) expect(bytes.includes(known)).toBe(false);
	await expect(page.locator('#computer')).toContainText('The last one was made just now');
});

test('evidence of a change proves itself, and an altered copy does not', async ({ page, prism }, info) => {
	const plan = await prism.ask('plans.create', {
		title: 'Describe a port',
		reason: 'For the evidence.',
		ticket: '',
		intent: {
			kind: 'custom',
			commands: ['description Meeting room'],
			perPort: true
		},
		options: { includeReview: true, includeInfrastructure: true },
		ports: [
			{
				deviceId: (await prism.device('HQ-ASW05')).id,
				port: 'GigabitEthernet1/0/20'
			}
		],
		devices: []
	});
	await prism.open(`/changes/${plan.id}`);
	await page.getByRole('button', { name: 'More' }).click();
	const file = await save(page, () => page.getByRole('button', { name: 'Save signed evidence' }).click());
	const verify = (path: string) => {
		const [command = 'cargo', ...args] = (process.env.PRISM_BIN ?? 'cargo run -q -p prism-cli --').split(' ');
		try {
			execFileSync(command, [...args, 'verify', path], {
				cwd: '..',
				stdio: 'pipe'
			});
			return true;
		} catch {
			return false;
		}
	};
	expect(file.name).toBe(`prism-plan-${plan.id}-evidence.json`);
	const honest = info.outputPath('evidence.json');
	const text = readFileSync(file.path, 'utf8');
	writeFileSync(honest, text);
	expect(verify(honest)).toBe(true);
	const altered = info.outputPath('altered.json');
	writeFileSync(altered, text.replace('Meeting room', 'Kitchen room'));
	expect(verify(altered)).toBe(false);
});
