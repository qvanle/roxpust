import { expect, test, type Page } from '@playwright/test';
import { me, p, signIn } from '../fixtures/accounts';
import { advance, bearer, call, expectProblem, resetClock, runJob, timeToken, unique } from '../fixtures/api';

// AC-1.7: personal API tokens. Fixtures: alpha (owner1, admin1 Admin, member1 Member, guest1), beta (admin1 Owner).

async function token(page: Page, body: Record<string, unknown>) {
  const r = await call(page, 'POST', '/v1/me/tokens', { name: unique('t'), access: 'read', allProjects: true, ...body });
  expectProblem(r, 201);
  return r.body as { secret: string; token: { id: string; name: string; prefix: string } };
}

test('AC-1.7.1 member1 creates token "ci" and sees it once', async ({ page }) => {
  await signIn(page, 'member1', '/settings/profile');
  const name = unique('ci');
  await page.getByRole('button', { name: 'New token' }).click();
  const dialog = page.getByRole('dialog', { name: 'New API token' });
  await dialog.getByLabel('Name').fill(name);
  await dialog.getByRole('button', { name: 'Create token' }).click();
  const secret = (await page.getByTestId('token-secret').innerText()).trim();
  expect(secret).toMatch(/^rox_[a-z2-9]{8}_[A-Za-z0-9_-]{43}$/);
  await page.getByRole('button', { name: 'Done' }).click();
  await expect(page.getByText(secret)).toHaveCount(0);
  await expect(page.getByRole('row', { name: new RegExp(name) })).toContainText(secret.slice(0, 12));
  expectProblem(await bearer(page, secret, 'GET', '/v1/projects'), 200);
});

test('AC-1.7.2 a read-only token scoped to beta reads beta only and writes nothing', async ({ page }) => {
  await signIn(page, 'admin1');
  const t = (await token(page, { allProjects: false, projects: ['beta'] })).secret;
  expectProblem(await bearer(page, t, 'GET', '/v1/projects/beta'), 200);
  expectProblem(await bearer(page, t, 'GET', '/v1/projects/alpha'), 404);
  expectProblem(await bearer(page, t, 'PATCH', '/v1/projects/beta', { name: 'Beta' }), 403, 'token.scope');
  expectProblem(await bearer(page, t, 'PATCH', '/v1/projects/alpha', { name: 'Alpha' }), 404);
});

test('AC-1.7.3 a token acts with its user\'s role now (rule; content half carried to M3/M4)', async ({ browser }) => {
  // M2's nearest role-bound write is renaming, an Admin's right: admin1's token loses it when admin1 is demoted
  const owner = await browser.newPage();
  await signIn(owner, 'owner1');
  const admin = await browser.newPage();
  await signIn(admin, 'admin1');
  const key = unique('t');
  expectProblem(await call(owner, 'POST', '/v1/projects', { name: 'Tokens', key }), 201);
  expectProblem(await call(owner, 'POST', `/v1/projects/${key}/members`, { handle: 'admin1', role: 'admin' }), 201);
  const t = (await token(admin, { access: 'read_write' })).secret;
  expectProblem(await bearer(admin, t, 'PATCH', `/v1/projects/${key}`, { name: 'By admin' }), 200);
  expectProblem(await call(owner, 'PATCH', `/v1/projects/${key}/members/${(await me(admin)).id}`, { role: 'guest' }), 200);
  expectProblem(await bearer(admin, t, 'PATCH', `/v1/projects/${key}`, { name: 'By guest' }), 403, 'role.forbidden');
});

test('AC-1.7.4 expiry choices are 30, 90, 365 days and no expiry', async ({ page }) => {
  await signIn(page, 'member1', '/settings/profile');
  await page.getByRole('button', { name: 'New token' }).click();
  const options = await page.getByRole('dialog').getByLabel('Expires').locator('option').allInnerTexts();
  expect(options).toEqual(['In 30 days', 'In 90 days', 'In 365 days', 'No expiry']);
  await expect(page.getByRole('dialog').getByLabel('Expires')).toHaveValue('90');
  expectProblem(await call(page, 'POST', '/v1/me/tokens', { name: unique('t'), access: 'read', allProjects: true, expiresInDays: 45 }), 400);
});

test('AC-1.7.5 a token with no expiry is flagged in the list', async ({ page }) => {
  await signIn(page, 'member1');
  const t = await token(page, { noExpiry: true });
  await page.goto(p('/settings/profile'));
  await expect(page.getByRole('row', { name: new RegExp(t.token.name) }).getByText('No expiry')).toBeVisible();
});

test('AC-1.7.6 a 30-day token is refused after 31 days', async ({ page }) => {
  await signIn(page, 'member1');
  const t = (await token(page, { expiresInDays: 30 })).secret;
  const clock = await timeToken(page);
  try {
    await advance(page, clock, 'P31D');
    const r = await bearer(page, t, 'GET', '/v1/me');
    expectProblem(r, 401, 'token.expired');
    expect(r.body.detail).toMatch(/expired/);
  } finally {
    await resetClock(page, clock);
  }
});

test('AC-1.7.7 a revoked token gets 401 on its next call', async ({ page }) => {
  await signIn(page, 'member1', '/settings/profile');
  const t = await token(page, {});
  await page.reload();
  await page.getByRole('row', { name: new RegExp(t.token.name) }).getByRole('button', { name: 'Revoke' }).click();
  await expect(page.getByText('Token revoked')).toBeVisible();
  expectProblem(await bearer(page, t.secret, 'GET', '/v1/me'), 401, 'token.revoked');
});

test('AC-1.7.8 the list shows name, prefix, scope, created, expires and last used', async ({ page }) => {
  await signIn(page, 'member1');
  const t = await token(page, { allProjects: false, projects: ['alpha'] });
  expectProblem(await bearer(page, t.secret, 'GET', '/v1/projects/alpha'), 200);
  await page.goto(p('/settings/profile'));
  const row = page.getByRole('row', { name: new RegExp(t.token.name) });
  await expect(row).toContainText(t.token.prefix);
  await expect(row).toContainText('Read · alpha');
  await expect(row).not.toContainText('Never');
});

test('AC-1.7.9 a change made with a token is recorded as via that token (rule; doc history carried to M3)', async ({ browser }) => {
  const owner = await browser.newPage();
  await signIn(owner, 'owner1');
  const key = unique('v');
  expectProblem(await call(owner, 'POST', '/v1/projects', { name: 'Via', key }), 201);
  const r = await call(owner, 'POST', '/v1/me/tokens', { name: unique('ci'), access: 'read_write', allProjects: true });
  expectProblem(await bearer(owner, r.body.secret, 'PATCH', `/v1/projects/${key}`, { name: 'Changed by CI' }), 200);
  await owner.goto(p(`/${key}/settings/audit`));
  await expect(owner.getByRole('row', { name: new RegExp(`project.renamed`) })).toContainText(`via token ${r.body.token.name}`);
});

test('AC-1.7.10 a token cannot make tokens, change roles or disable users', async ({ page }) => {
  await signIn(page, 'owner1');
  const t = (await token(page, { access: 'read_write' })).secret;
  expectProblem(await bearer(page, t, 'POST', '/v1/me/tokens', { name: 'child', access: 'read', allProjects: true }), 403, 'token.scope');
  const members = (await call(page, 'GET', '/v1/projects/alpha/members')).body.items as { user: { id: string; handle: string } }[];
  const guest = members.find((m) => m.user.handle === 'guest1')!.user.id;
  expectProblem(await bearer(page, t, 'PATCH', `/v1/projects/alpha/members/${guest}`, { role: 'member' }), 403, 'token.scope');
  expectProblem(await bearer(page, t, 'PATCH', `/v1/admin/users/${guest}`, { disabled: true }), 403, 'token.scope');
});

test('AC-1.7.11 a token expiring within 7 days is named in Profile and in a notice', async ({ browser }) => {
  const page = await browser.newPage();
  await signIn(page, 'member1');
  const t = await token(page, { expiresInDays: 30 });
  const clock = await timeToken(page);
  try {
    await advance(page, clock, 'P24D');
    await runJob(page, clock, 'token-warnings');
    const n = (await bearer(page, clock, 'GET', '/v1/me/notifications')).body.items as { text: string }[];
    expect(n.some((x) => x.text.includes(t.token.name))).toBe(true);
    // the moved clock ended the old session; a fresh one sees the warning in Profile
    const fresh = await browser.newPage();
    await signIn(fresh, 'member1', '/settings/profile');
    await expect(fresh.getByRole('alert').filter({ hasText: t.token.name })).toContainText('expires on');
  } finally {
    await resetClock(page, clock);
  }
});
