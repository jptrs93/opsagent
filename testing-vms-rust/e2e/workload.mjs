// Exercise the installed WASM bundle and query the live Linux worker.
import {chromium, expect} from '@playwright/test';
import {readFileSync} from 'node:fs';
import {signInWithPhrase} from './helpers/ui.js';

// The primary serves a browser at the origin it was installed with alone.
const origin = 'localhost:8080';
const browser = await chromium.launch({
  args: [`--host-resolver-rules=MAP ${origin} 127.0.0.1:${process.argv[2]}`],
});
const page = await browser.newPage();
const errors = [];
page.on('pageerror', error => errors.push(error.message));
try {
  page.setDefaultTimeout(15_000);
  await page.goto('http://' + origin);
  const phrase = readFileSync(new URL('../testdata/systemd-operator.txt', import.meta.url), 'utf8').trim();
  await signInWithPhrase(page, {username: 'Systemd operator', phrase});
  await page.getByTestId('nav-metrics').click();
  const overview = page.getByTestId('metrics-panel-overview');
  const row = overview.getByTestId('metrics-overview-row-loadgen').first();
  await expect.poll(async () => {
    if (await row.isVisible()) return true;
    await overview.getByTestId('metrics-refresh-button').click();
    return false;
  }, {timeout: 30_000, intervals: [1000, 3000]}).toBe(true);
  await expect(row.locator('td').nth(4)).toHaveText(/[0-9].*B/, {timeout: 10_000});
  await page.getByTestId('nav-logs').click();
  await page.getByTestId('logs-deployment-select').click();
  await page.getByTestId('logs-deployment-select-menu').getByRole('menuitemradio')
    .filter({has: page.getByText('loadgen', {exact: true})}).click();
  const record = page.getByTestId('logs-row').filter({hasText: /loadgen (holding|count=)/});
  await expect(record.first()).toBeVisible({timeout: 15_000});
  expect(errors).toEqual([]);
  console.log('Chromium verified live workload memory and container output through the installed WASM client');
} catch (error) {
  console.error(errors);
  console.error(await page.locator('[data-testid="metrics-status"],[data-testid="logs-status"]').allTextContents());
  console.error(await page.locator('[data-testid^="metrics-overview-row-"]').allTextContents());
  throw error;
} finally {
  await browser.close();
}
