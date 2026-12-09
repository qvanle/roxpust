import { expect, test } from '@playwright/test';
import { createKcUser, findKcUser, me, p, signIn, signInWith, updateKcUser } from '../fixtures/accounts';
import { bearer, call, expectProblem, unique } from '../fixtures/api';

// AC-1.2: accounts, profile, disabling and invites. Fixture projects: alpha (owner1, admin1, member1, guest1).

test('AC-1.2.1 a first sign-in makes an account with name, email and handle, in no project', async ({ page }) => {
  const u = await createKcUser('test', unique('first'), `${unique('first')}@example.test`);
  await signInWith(page, u.username, u.password);
  const who = await me(page);
  expect(who.email).toBe(u.email);
  expect(who.displayName).toContain(u.username);
  expect(who.handle).toBe(u.email.split('@')[0]);
  await expect(page.getByText(/not in any project yet/)).toBeVisible();
});

test('AC-1.2.2 a name changed at the provider is taken at the next sign-in', async ({ browser }) => {
  const u = await createKcUser('test', unique('rename'), `${unique('rename')}@example.test`);
  const first = await browser.newPage();
  await signInWith(first, u.username, u.password);
  const before = await me(first);
  await first.close();
  const kcUser = await findKcUser('test', u.username);
  await updateKcUser('test', kcUser.id, { firstName: 'Renamed' });
  const again = await browser.newPage();
  await signInWith(again, u.username, u.password);
  const after = await me(again);
  expect(after.id).toBe(before.id);
  expect(after.displayName).toContain('Renamed');
});

test('AC-1.2.3 a newcomer whose email local part is a taken handle gets another handle', async ({ page }) => {
  const u = await createKcUser('test', unique('samuser'), 'sam@example.test');
  await signInWith(page, u.username, u.password);
  expect((await me(page)).handle).toMatch(/^sam\d+$/);
});

test('AC-1.2.4 member1 changes handle, theme and time zone in Profile', async ({ page }) => {
  await signIn(page, 'member1', '/settings/profile');
  const handle = unique('mai.');
  await page.getByLabel('Handle').fill(handle);
  await page.getByLabel('Theme', { exact: true }).selectOption('dark');
  await page.getByLabel('Time zone').selectOption('Asia/Tokyo');
  await page.getByRole('button', { name: 'Save profile' }).click();
  await expect(page.getByText('Profile saved')).toBeVisible();
  await page.reload();
  await expect(page.getByLabel('Handle')).toHaveValue(handle);
  await expect(page.getByLabel('Theme', { exact: true })).toHaveValue('dark');
  await expect(page.getByLabel('Time zone')).toHaveValue('Asia/Tokyo');
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  // put the fixture back for the other suites
  expectProblem(await call(page, 'PATCH', '/v1/me', { handle: 'member1', theme: 'system' }), 200);
});

test('AC-1.2.5 and AC-1.2.6 a disabled user loses session and tokens at once; their membership shows deactivated', async ({ browser }) => {
  const mem = await browser.newPage();
  await signIn(mem, 'member1');
  const memberId = (await me(mem)).id;
  const created = await call(mem, 'POST', '/v1/me/tokens', { name: unique('t'), access: 'read', allProjects: true });
  expectProblem(created, 201);
  const token = created.body.secret as string;
  expectProblem(await bearer(mem, token, 'GET', '/v1/me'), 200);

  const admin = await browser.newPage();
  await signIn(admin, 'siteadmin');
  try {
    expectProblem(await call(admin, 'PATCH', `/v1/admin/users/${memberId}`, { disabled: true }), 200);
    expectProblem(await bearer(mem, token, 'GET', '/v1/me'), 401, 'user.disabled');
    // the session was ended outright (auth.required); either way the browser is signed out
    expectProblem(await call(mem, 'GET', '/v1/projects'), 401);

    // FR-1.2.6, rule half: the account stays in alpha's member list, marked deactivated (content: M3/M4)
    const owner = await browser.newPage();
    await signIn(owner, 'owner1');
    const members = (await call(owner, 'GET', '/v1/projects/alpha/members')).body.items as { user: { id: string; deactivated?: boolean } }[];
    expect(members.find((m) => m.user.id === memberId)?.user.deactivated).toBe(true);
  } finally {
    expectProblem(await call(admin, 'PATCH', `/v1/admin/users/${memberId}`, { disabled: false }), 200);
  }
});

test('AC-1.2.7 admin1 adds outsider to alpha by handle; outsider sees alpha', async ({ browser }) => {
  const admin = await browser.newPage();
  await signIn(admin, 'admin1', '/alpha/settings/members');
  await admin.getByRole('button', { name: 'Add people' }).click();
  const dialog = admin.getByRole('dialog');
  await dialog.getByLabel('Handle or email').fill('outsider');
  await dialog.getByLabel('Role').selectOption('member');
  await dialog.getByRole('button', { name: 'Add' }).click();
  await expect(admin.getByText('Added Oscar Outsider')).toBeVisible();

  const out = await browser.newPage();
  await signIn(out, 'outsider');
  try {
    const mine = (await call(out, 'GET', '/v1/projects')).body.items as { key: string; role: string }[];
    expect(mine.find((x) => x.key === 'alpha')?.role).toBe('member');
  } finally {
    const outsiderId = (await me(out)).id;
    expectProblem(await call(admin, 'DELETE', `/v1/projects/alpha/members/${outsiderId}`), 204);
  }
});

test('AC-1.2.8 an invite to a new email becomes membership at that person\'s first sign-in', async ({ browser }) => {
  const email = `${unique('invitee')}@example.test`;
  const admin = await browser.newPage();
  await signIn(admin, 'admin1', '/alpha/settings/members');
  await admin.getByRole('button', { name: 'Add people' }).click();
  const dialog = admin.getByRole('dialog');
  await dialog.getByLabel('Handle or email').fill(email);
  await dialog.getByRole('button', { name: 'Add' }).click();
  await expect(admin.getByText(`Invited ${email}`)).toBeVisible();
  await expect(admin.getByRole('cell', { name: email })).toBeVisible();

  const u = await createKcUser('test', unique('invitee'), email);
  const newcomer = await browser.newPage();
  await signInWith(newcomer, u.username, u.password);
  const mine = (await call(newcomer, 'GET', '/v1/projects')).body.items as { key: string; role: string }[];
  expect(mine.find((x) => x.key === 'alpha')?.role).toBe('member');
  expectProblem(await call(admin, 'DELETE', `/v1/projects/alpha/members/${(await me(newcomer)).id}`), 204);
});

test('AC-1.2.9 an invite 15 days old grants nothing and shows Expired', async ({ browser }) => {
  const u = await createKcUser('test', unique('late'), 'late@example.test');
  const late = await browser.newPage();
  await signInWith(late, u.username, u.password);
  const mine = (await call(late, 'GET', '/v1/projects')).body.items as { key: string }[];
  expect(mine.map((x) => x.key)).not.toContain('alpha');

  const admin = await browser.newPage();
  await signIn(admin, 'admin1', '/alpha/settings/members');
  const row = admin.getByRole('row', { name: /late@example\.test/ });
  await expect(row.getByText('Expired')).toBeVisible();
});

test('profile and tokens open from the account menu', async ({ page }) => {
  await signIn(page, 'guest1');
  await page.getByRole('button', { name: 'Account' }).click();
  await page.getByRole('menuitem', { name: 'Profile and API tokens' }).click();
  await expect(page).toHaveURL(new RegExp(`${p('/settings/profile')}$`));
  await expect(page.getByRole('heading', { name: 'API tokens' })).toBeVisible();
});

test('FR-1 Sessions: Sign out everywhere ends every session of the user, tokens untouched', async ({ browser }) => {
  const laptop = await browser.newPage();
  await signIn(laptop, 'guest1');
  const t = (await call(laptop, 'POST', '/v1/me/tokens', { name: unique('t'), access: 'read', allProjects: true })).body.secret as string;
  const phone = await browser.newPage();
  await signIn(phone, 'guest1', '/settings/profile');
  await phone.getByRole('button', { name: 'Sign out everywhere' }).click();
  await expect(phone.getByText('Signed out on every device')).toBeVisible();
  expectProblem(await call(laptop, 'GET', '/v1/me'), 401, 'auth.required');
  expectProblem(await call(phone, 'GET', '/v1/me'), 401, 'auth.required');
  expectProblem(await bearer(laptop, t, 'GET', '/v1/me'), 200);
});
