import { expect, test, type Page } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
const S = '/private/tmp/claude-501/s/753015332687/scratchpad/shots/';
async function shoot(page: Page, name: string) {
  for (const theme of ['light', 'dark']) {
    await page.evaluate((t) => document.documentElement.setAttribute('data-theme', t), theme);
    await page.waitForTimeout(250);
    await page.screenshot({ path: `${S}${name}-${theme}.png` });
  }
}
test('shots', async ({ page }) => {
  test.setTimeout(120_000);
  await page.setViewportSize({ width: 1440, height: 900 });
  await signIn(page, 'owner1', '/alpha/task');
  await expect(page.getByRole('region', { name: 'Active sprints' })).toBeVisible();
  await page.waitForTimeout(1200);
  await shoot(page, '1-overview');
  await page.goto(p('/alpha/task/-/calendar?at=2026-12-08'));
  await page.waitForTimeout(1200);
  await shoot(page, '2-calendar-month');
  await page.goto(p('/alpha/task/-/calendar?view=custom&from=2026-10-01&to=2027-01-31'));
  await page.waitForTimeout(1200);
  await shoot(page, '3-calendar-custom');
  await page.goto(p('/alpha/wiki/runbooks'));
  await expect(page.locator('[role="status"]', { hasText: /^Saved$/ })).toBeVisible();
  await page.waitForTimeout(800);
  await shoot(page, '4-doc');
  await page.getByRole('button', { name: 'More actions' }).click();
  await shoot(page, '5-doc-menu');
});
