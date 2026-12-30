import { test as base, expect, type Locator, type Page } from '@playwright/test';
import type { Api, Plan } from '../../ui/src/lib/api/types.ts';
import { TOKEN } from '../playwright.config.ts';

export { expect };

type Method = keyof Api;

/** What tests do with PRISM, in the words a person would use. */
export class Prism {
	constructor(readonly page: Page) {}

	/** Open a page and wait until it says what it is. */
	async open(path: string) {
		await this.page.goto(path);
		await expect(this.page.locator('main h1').first()).toBeVisible();
	}

	button(name: string | RegExp, within: Page | Locator = this.page.locator('main')) {
		return within.getByRole('button', {
			name,
			exact: typeof name === 'string'
		});
	}

	get dialog() {
		return this.page.locator('dialog[open]');
	}

	/** Ask the engine directly, to set something up or to check what is really stored. */
	async ask<M extends Method>(method: M, ...[input]: Api[M]['in'] extends null ? [] : [Api[M]['in']]) {
		const response = await this.page.request.post(`/rpc/${method}`, {
			headers: { 'x-prism-token': TOKEN },
			data: JSON.stringify(input ?? null)
		});
		const body: unknown = await response.json();
		if (!response.ok()) throw new Error(`${method}: ${JSON.stringify(body)}`);
		return body as Api[M]['out'];
	}

	/** Nothing is being read or changed any more. */
	async idle() {
		await expect
			.poll(async () => (await this.ask('jobs.list', { limit: 20 })).filter((j) => j.state === 'running'), {
				timeout: 60_000
			})
			.toEqual([]);
	}

	/** Every port that a search finds. */
	ports(query: string) {
		return this.ask('ports.list', {
			query,
			descending: false,
			offset: 0,
			limit: 5000
		});
	}

	devices(query = '') {
		return this.ask('devices.list', {
			query,
			descending: false,
			offset: 0,
			limit: 5000
		});
	}

	async device(hostname: string) {
		const { rows } = await this.devices(`device:${hostname}`);
		expect(rows.map((r) => r.hostname)).toEqual([hostname]);
		return rows[0]!;
	}

	/** Rehearse, approve and carry out the plan that is on screen, then wait for the outcome. */
	async carryOut(id: number): Promise<Plan> {
		await this.button('Rehearse').click();
		await expect(this.page.getByText('Rehearsed there and back').first()).toBeVisible({ timeout: 45_000 });
		await this.approve();
		await this.button(/^Carry out/).click();
		await this.button(/^Carry out/, this.dialog).click();
		await expect(this.dialog).toHaveCount(0);
		await expect
			.poll(async () => (await this.ask('plans.get', { id })).state, {
				timeout: 45_000
			})
			.not.toBe('running');
		return this.ask('plans.get', { id });
	}

	async approve() {
		await this.button(/^Approve/).click();
		await this.button('Approve', this.dialog).click();
		await expect(this.dialog).toHaveCount(0);
	}
}

/** Every test ends with a look at the browser's console: whatever failed there is a defect. */
export const test = base.extend<{ prism: Prism }>({
	page: async ({ page }, use) => {
		const errors: string[] = [];
		page.on('pageerror', (e) => errors.push(`${e.name}: ${e.message}`));
		page.on('console', (m) => {
			// Refusals that a test provokes are answers with a status of 4xx.
			if (m.type() === 'error' && !m.text().startsWith('Failed to load resource')) errors.push(m.text());
		});
		await page.addInitScript((token) => localStorage.setItem('prism-token', token), TOKEN);
		await use(page);
		expect(errors, 'the browser reported errors').toEqual([]);
	},
	prism: async ({ page }, use) => {
		const prism = new Prism(page);
		await prism.idle();
		await use(prism);
	}
});
