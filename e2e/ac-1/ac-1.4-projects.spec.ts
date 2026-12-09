import { expect, test } from '@playwright/test';
import { me, p, signIn } from '../fixtures/accounts';
import { call, expectProblem, newProject, unique } from '../fixtures/api';

// AC-1.4: projects, keys and the switcher. Fixtures: alpha (owner1 Owner, admin1 Admin, member1, guest1),
// beta (admin1 Owner), gamma (archived, owner1 Owner).

test('AC-1.4.1 outsider creates a project and becomes its Owner', async ({ page }) => {
  await signIn(page, 'outsider');
  const key = unique('delta');
  await page.getByRole('button', { name: /^Switch project/ }).click();
  await page.getByRole('button', { name: '+ New project' }).click();
  const dialog = page.getByRole('dialog', { name: 'New project' });
  await dialog.getByLabel('Name').fill('Delta');
  await dialog.getByLabel('Key').fill(key);
  await dialog.getByRole('button', { name: 'Create project' }).click();
  await expect(page).toHaveURL(new RegExp(`${p(`/${key}/wiki`)}$`));
  const project = (await call(page, 'GET', `/v1/projects/${key}`)).body;
  expect(project.role).toBe('owner');
  expect((await call(page, 'GET', `/v1/projects/${key}/gates`)).body.items).toHaveLength(7);
});

test('AC-1.4.2 each broken key rule is named', async ({ page }) => {
  await signIn(page, 'member1');
  for (const bad of ['a', '1abc', 'Abc', 'a_b', 'a'.repeat(33)]) {
    const r = await call(page, 'POST', '/v1/projects', { name: 'X', key: bad });
    expectProblem(r, 422, 'key.invalid');
    expect(r.body.detail).toBeTruthy();
  }
  // the dialog names the rule before sending
  await page.goto(p('/'));
  await page.getByRole('button', { name: /^Switch project/ }).click();
  await page.getByRole('button', { name: '+ New project' }).click();
  const dialog = page.getByRole('dialog', { name: 'New project' });
  await dialog.getByLabel('Name').fill('Bad');
  await dialog.getByLabel('Key').fill('1abc');
  await dialog.getByRole('button', { name: 'Create project' }).click();
  await expect(dialog.getByRole('alert')).toHaveText('Start with a letter');
});

test('AC-1.4.3 reserved words are refused as keys', async ({ page }) => {
  await signIn(page, 'member1');
  for (const word of ['admin', 'api', 'login', 'assets', '_']) {
    expectProblem(await call(page, 'POST', '/v1/projects', { name: 'X', key: word }), 422, 'key.reserved');
  }
});

test('AC-1.4.4 /<key> opens the tab used last', async ({ page }) => {
  await signIn(page, 'member1', '/alpha/task');
  await expect(page.getByRole('navigation', { name: 'Task views' })).toBeVisible();
  await page.goto(p('/alpha'));
  await expect(page).toHaveURL(new RegExp(`${p('/alpha/task')}$`));
  await page.goto(p('/alpha/wiki'));
  await expect(page.getByRole('heading', { name: 'Wiki' })).toBeVisible();
});

test('AC-1.4.5 and AC-1.4.6 a renamed key keeps old links working and stays reserved', async ({ browser }) => {
  const owner = await browser.newPage();
  await signIn(owner, 'owner1');
  const oldKey = await newProject(owner, 'old');
  const newKey = unique('core');
  await owner.goto(p(`/${oldKey}/settings/general`));
  await owner.getByLabel('Key').fill(newKey);
  await owner.getByRole('button', { name: 'Save' }).click();
  await expect(owner).toHaveURL(new RegExp(`${p(`/${newKey}/settings/general`)}$`));

  await owner.goto(p(`/${oldKey}/wiki/x`));
  await expect(owner).toHaveURL(new RegExp(`${p(`/${newKey}/wiki/x`)}$`));

  const out = await browser.newPage();
  await signIn(out, 'outsider');
  expectProblem(await call(out, 'POST', '/v1/projects', { name: 'Taker', key: oldKey }), 422, 'key.reserved');
});

test('AC-1.4.7 a stranger sees the same page for a project and for nothing', async ({ page }) => {
  await signIn(page, 'outsider', '/alpha/wiki');
  await expect(page.getByRole('heading', { name: 'Project not found' })).toBeVisible();
  const one = await page.getByRole('main').innerText();
  await page.goto(p('/nosuchkey/wiki'));
  await expect(page.getByRole('heading', { name: 'Project not found' })).toBeVisible();
  expect(await page.getByRole('main').innerText()).toBe(one);
  expectProblem(await call(page, 'GET', '/v1/projects/alpha'), 404, 'not_found');
});

test('AC-1.4.8 a site admin outside alpha reads it with a banner, and the visit is audited', async ({ browser }) => {
  const admin = await browser.newPage();
  await signIn(admin, 'siteadmin', '/alpha/wiki');
  await expect(admin.getByText(/viewing this project as a site admin/)).toBeVisible();
  const owner = await browser.newPage();
  await signIn(owner, 'owner1');
  const audit = (await call(owner, 'GET', '/v1/projects/alpha/audit?limit=20')).body.items as { action: string }[];
  expect(audit.map((a) => a.action)).toContain('project.visited_by_site_admin');
});

test('AC-1.4.9 the switcher lists the project visited last first', async ({ page }) => {
  await signIn(page, 'admin1', '/beta/wiki');
  await page.goto(p('/alpha/wiki'));
  await page.getByRole('button', { name: /^Switch project, current: Alpha/ }).click();
  const names = await page.getByRole('listbox', { name: 'Projects', exact: true }).getByRole('option').allInnerTexts();
  expect(names[0]).toContain('Alpha');
  expect(names[1]).toContain('Beta');
});

test('AC-1.4.10 <base>/ opens the project visited last; someone in none sees the empty state', async ({ browser }) => {
  const mem = await browser.newPage();
  await signIn(mem, 'member1', '/alpha/wiki');
  await mem.goto(p('/'));
  await expect(mem).toHaveURL(new RegExp(`${p('/alpha/')}`));

  const { createKcUser, signInWith } = await import('../fixtures/accounts');
  const u = await createKcUser('test', unique('empty'), `${unique('empty')}@example.test`);
  const fresh = await browser.newPage();
  await signInWith(fresh, u.username, u.password);
  await expect(fresh.getByText(/not in any project yet/)).toBeVisible();
  await expect(fresh.getByRole('button', { name: 'New project' })).toBeVisible();
});

test('AC-1.4.11 typing in the switcher finds an archived project in its own group', async ({ page }) => {
  await signIn(page, 'owner1', '/alpha/wiki');
  await page.getByRole('button', { name: /^Switch project, current: Alpha/ }).click();
  await expect(page.getByRole('button', { name: /Archived \(1\)/ })).toHaveAttribute('aria-expanded', 'false');
  await page.getByRole('combobox', { name: 'Find a project' }).fill('gam');
  await expect(page.getByRole('listbox', { name: 'Projects', exact: true }).getByRole('option')).toHaveCount(0);
  await expect(page.getByRole('listbox', { name: 'Archived projects' }).getByRole('option')).toHaveText(/Gamma/);
  await page.keyboard.press('Enter');
  await expect(page).toHaveURL(new RegExp(`${p('/gamma/')}`));
  await expect(page.getByText('This project is archived and read-only.')).toBeVisible();
});

test('AC-1.4.12 the Agent tab says In development and there is no Plugin tab', async ({ page }) => {
  await signIn(page, 'member1', '/alpha/agent');
  await expect(page.getByText('In development')).toBeVisible();
  await expect(page.getByRole('link', { name: 'Plugin' })).toHaveCount(0);
  expect((await me(page)).handle).toBe('member1');
});

test('FR-3.2.3 an Admin sets gate owners in Settings → Gates; owners must be members', async ({ page }) => {
  await signIn(page, 'owner1');
  const key = await newProject(page, 'g');
  expectProblem(await call(page, 'POST', `/v1/projects/${key}/members`, { handle: 'member1', role: 'member' }), 201);
  await page.goto(p(`/${key}/settings/gates`));
  await page.getByLabel('Owner of gate 3').selectOption({ label: 'Mai Member (@member1)' });
  await expect(page.getByLabel('Owner of gate 3')).toHaveValue(/.+/);
  await page.reload();
  await expect(page.getByLabel('Owner of gate 3').locator('option:checked')).toHaveText('Mai Member (@member1)');
  const outsider = (await call(page, 'GET', '/v1/admin/users')).status;   // owner1 is no site admin
  expect(outsider).toBe(403);
  const r = await call(page, 'PUT', `/v1/projects/${key}/gates/4`, { ownerUserId: '00000000-0000-4000-8000-000000000000' });
  expectProblem(r, 422, 'gate.owner_not_member');
});
