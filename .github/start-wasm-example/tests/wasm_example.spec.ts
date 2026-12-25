import { test, expect } from '@playwright/test';
import { runExample } from '../run_example';

test.describe('Wasm example', () => {
  // The limit for the whole test is `timeout` in `playwright.config.ts`
  test('Wait for success', async ({ page }, testInfo) => {
    expect(await runExample(page, 'http://localhost:8000/')).toEqual([]);

    const prefix = process.env.SCREENSHOT_PREFIX ?? 'screenshot';
    await page.screenshot({ path: `${prefix}-${testInfo.project.name}.png`, fullPage: true });
  });

});
