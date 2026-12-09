import { expect, test } from '@playwright/test';
import { me, p, signIn } from '../fixtures/accounts';

// Scenarios that need a config change or a stopped provider. tools/ops-checks.sh sets ROX_E2E_CONFIG and restarts
// the stack before each; a normal `make e2e` skips them.
const mode = process.env.ROX_E2E_CONFIG ?? '';

test('AC-1.1.2 after switching the issuer, member1 from the second provider signs in', async ({ page }) => {
  test.skip(mode !== 'issuer-test2', 'run by tools/ops-checks.sh');
  await signIn(page, 'member1', '/', 'realm-test2.json');
  expect((await me(page)).handle).toMatch(/^member1/);
});

test('AC-1.1.4 the display name follows a remapped claim', async ({ page }) => {
  test.skip(mode !== 'claim-preferred-username', 'run by tools/ops-checks.sh');
  await signIn(page, 'member1');
  expect((await me(page)).displayName).toBe('member1');   // preferred_username, not "Mai Member"
});

test('AC-1.1.9 a domain outside the allow-list is refused with a reason', async ({ page }) => {
  test.skip(mode !== 'allow-example-test', 'run by tools/ops-checks.sh');
  await page.goto(p('/auth/login'));
  await page.fill('#username', 'other1');
  const { account } = await import('../fixtures/accounts');
  await page.fill('#password', account('other1').password);
  await page.click('#kc-login');
  await page.waitForURL(/\/auth\/error\?reason=domain_not_allowed/);
  await expect(page.getByText('email domain is not allowed')).toBeVisible();
});

test('AC-1.1.10 with the provider unreachable, sign-in shows an error page with retry', async ({ page }) => {
  test.skip(mode !== 'provider-down', 'run by tools/ops-checks.sh');
  const r = await page.goto(p('/auth/login'));
  expect(r?.status()).toBe(503);
  await expect(page.getByRole('link', { name: 'Try again' })).toBeVisible();
  await expect(page.locator('body')).not.toContainText(/Exception|at com\./);
});
