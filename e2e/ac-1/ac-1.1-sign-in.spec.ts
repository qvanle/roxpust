import { expect, test } from '@playwright/test';
import { account, me, p, signIn, updateKcUser } from '../fixtures/accounts';

// AC-1.1 Sign-in with OIDC. AC-1.1.1, 1.1.2, 1.1.4, 1.1.9 and 1.1.10 change config or stop the provider:
// tools/ops-checks.sh restarts the stack for them and runs ac-1.1-config.spec.ts.

test('AC-1.1.3 the code flow uses PKCE and no token reaches page JavaScript', async ({ page }) => {
  const authUrls: string[] = [];
  page.on('request', (r) => { if (r.url().includes('/protocol/openid-connect/auth')) authUrls.push(r.url()); });
  await signIn(page, 'member1', '/alpha/wiki');
  const auth = new URL(authUrls[0]);
  expect(auth.searchParams.get('response_type')).toBe('code');
  expect(auth.searchParams.get('code_challenge_method')).toBe('S256');
  expect(auth.searchParams.get('code_challenge')).toBeTruthy();
  const visible = await page.evaluate(() => JSON.stringify({ ls: { ...localStorage }, ss: { ...sessionStorage }, c: document.cookie }));
  expect(visible).not.toMatch(/eyJ[\w-]+\.[\w-]+\./);   // no JWT anywhere page JavaScript can read
  expect(visible).not.toContain('ROXSESSION');
  await expect(page.getByText('@member1')).toBeVisible();
});

test('AC-1.1.5 an email change at the provider keeps the same account', async ({ page }) => {
  const m = account('member1');
  const before = await (async () => { await signIn(page, 'member1'); return me(page); })();
  await updateKcUser('test', m.subject, { email: 'member1.new@example.test' });
  try {
    await page.context().clearCookies();
    await signIn(page, 'member1');
    const after = await me(page);
    expect(after.id).toBe(before.id);
    expect(after.email).toBe('member1.new@example.test');
  } finally {
    await updateKcUser('test', m.subject, { email: m.email });
  }
});

test('AC-1.1.6 a different subject with the same email gets a new, separate account', async ({ page }) => {
  await signIn(page, 'member1');
  const member1 = await me(page);
  await page.context().clearCookies();
  await signIn(page, 'twin1');
  const twin = await me(page);
  expect(twin.email).toBe(member1.email);
  expect(twin.id).not.toBe(member1.id);
  expect(twin.handle).not.toBe(member1.handle);
});

test('AC-1.1.7 a deep link opened signed out lands there after sign-in', async ({ page }) => {
  await signIn(page, 'member1', '/alpha/wiki/some-doc');
  await expect(page).toHaveURL(new RegExp(`${p('/alpha/wiki/some-doc')}$`));
});

test('AC-1.1.8 sign-out ends the app and provider sessions; back shows sign-in', async ({ page }) => {
  await signIn(page, 'member1', '/alpha/wiki');
  const ended: string[] = [];
  page.on('request', (r) => { if (r.url().includes('/protocol/openid-connect/logout')) ended.push(r.url()); });
  await page.getByRole('button', { name: 'Account' }).click();
  await page.getByRole('menuitem', { name: 'Sign out' }).click();
  await page.waitForURL((u) => u.host === 'localhost:8080');
  expect(ended.length).toBeGreaterThan(0);
  expect((await page.request.get(p('/api/v1/me'))).status()).toBe(401);
  // The app page loads, finds no session and moves on to sign-in, which interrupts goBack's own wait
  await page.goBack({ waitUntil: 'commit' }).catch(() => {});
  await page.waitForURL(/\/protocol\/openid-connect\/auth/);
  await expect(page.locator('#kc-login')).toBeVisible();
});

test('AC-1.3.2 the bootstrap admin signs in with a form, not OIDC', async ({ page }) => {
  const { bootstrapAdmin } = await import('../fixtures/accounts');
  await page.goto(p('/admin/login'));
  await page.fill('input[name=username]', bootstrapAdmin.user);
  await page.fill('input[name=password]', bootstrapAdmin.password);
  await page.getByRole('button', { name: 'Sign in' }).click();
  const who = await me(page);
  expect(who.bootstrap).toBe(true);
  expect(who.siteAdmin).toBe(true);
});
