import { expect, test } from '@playwright/test';
import { bootstrapAdmin, me, p, signIn, signInBootstrap } from '../fixtures/accounts';
import { advance, call, expectProblem, resetClock, timeToken } from '../fixtures/api';

// AC-1.3: the bootstrap admin `root`. AC-1.3.2 (plain password refused), 1.3.3 (provider down) and 1.3.6 (variables
// removed) need a restart and run in tools/ops-checks.sh; 1.3.7's audit rows are read there too.

test('AC-1.3.1 root signs in with the configured user and bcrypt hash', async ({ page }) => {
  await signInBootstrap(page);
  const who = await me(page);
  expect(who.bootstrap).toBe(true);
  expect(who.handle).toBe(bootstrapAdmin.user);
});

test('AC-1.3.3 with the provider down, root still signs in with username and password', async ({ page }) => {
  test.skip((process.env.ROX_E2E_CONFIG ?? '') !== 'provider-down', 'run by tools/ops-checks.sh');
  await signInBootstrap(page);
  expect((await me(page)).bootstrap).toBe(true);
});

test('AC-1.3.4 root makes a user a site admin from the Admin page, and back', async ({ browser }) => {
  const root = await browser.newPage();
  await signInBootstrap(root);
  await root.goto(p('/admin/users'));
  const box = root.getByRole('checkbox', { name: 'Site admin: Oscar Outsider' });
  await expect(box).not.toBeChecked();
  const users = (await call(root, 'GET', '/v1/admin/users')).body.items as { id: string; handle: string }[];
  const outsiderId = users.find((u) => u.handle === 'outsider')!.id;
  try {
    await box.click();
    await expect(box).toBeChecked();
    await expect(root.getByText('Saved')).toBeVisible();

    const out = await browser.newPage();
    await signIn(out, 'outsider');
    expect((await me(out)).siteAdmin).toBe(true);
    expectProblem(await call(out, 'GET', '/v1/admin/projects'), 200);

    await root.reload();
    await box.click();
    await expect(box).not.toBeChecked();
  } finally {
    // never leave outsider a site admin for the suites that follow
    expectProblem(await call(root, 'PATCH', `/v1/admin/users/${outsiderId}`, { siteAdmin: false }), 200);
  }
});

test('AC-1.3.5 root can neither create a project nor join one', async ({ page }) => {
  await signInBootstrap(page);
  expectProblem(await call(page, 'POST', '/v1/projects', { name: 'Root project', key: 'rootproj' }), 403, 'role.forbidden');
  // root has no account to add, so no project can hold it
  expectProblem(await call(page, 'POST', '/v1/projects/alpha/members', { handle: bootstrapAdmin.user, role: 'member' }), 403);
  const members = (await call(page, 'GET', '/v1/projects/alpha/members')).body.items as { user: { handle: string } }[];
  expect(members.map((m) => m.user.handle)).not.toContain(bootstrapAdmin.user);
  await page.goto(p('/'));
  await expect(page.getByText(/bootstrap admin/)).toBeVisible();
});

test('AC-1.3.7 root disables member1 and enables them again', async ({ page }) => {
  await signInBootstrap(page);
  const users = (await call(page, 'GET', '/v1/admin/users')).body.items as { id: string; handle: string }[];
  const member1 = users.find((u) => u.handle === 'member1')!;
  expectProblem(await call(page, 'PATCH', `/v1/admin/users/${member1.id}`, { disabled: true }), 200);
  expectProblem(await call(page, 'PATCH', `/v1/admin/users/${member1.id}`, { disabled: false }), 200);
  // tools/ops-checks.sh reads the audit rows: root's sign-in and both actions, each with a source IP
});

test('AC-1.3.8 five wrong passwords lock root out for 15 minutes, even with the right one', async ({ browser }) => {
  const page = await browser.newPage();
  for (let i = 0; i < 5; i++) {
    await page.goto(p('/admin/login'));
    await page.fill('input[name=username]', bootstrapAdmin.user);
    await page.fill('input[name=password]', `wrong-${i}`);
    await page.getByRole('button', { name: 'Sign in' }).click();
    await page.waitForLoadState();
  }
  await page.goto(p('/admin/login'));
  await page.fill('input[name=username]', bootstrapAdmin.user);
  await page.fill('input[name=password]', bootstrapAdmin.password);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await page.waitForLoadState();
  expect((await page.request.get(p('/api/v1/me'))).status()).toBe(401);

  // 16 minutes later the right password works again
  const admin = await browser.newPage();
  await signIn(admin, 'siteadmin');
  const t = await timeToken(admin);
  try {
    await advance(admin, t, 'PT16M');
    const again = await browser.newPage();
    await signInBootstrap(again);
    expect((await me(again)).bootstrap).toBe(true);
  } finally {
    await resetClock(admin, t);
  }
});
