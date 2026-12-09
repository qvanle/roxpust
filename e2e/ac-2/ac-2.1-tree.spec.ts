import { expect, test, type Page } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
import { call, expectProblem, unique } from '../fixtures/api';
import { DOC, docRow, openWiki, tree } from '../fixtures/wiki';

// AC-2.1 Tree and navigation, on the alpha fixtures (AC-2 "Test fixtures"; deploy/dev/seed/003-wiki.sql).

test('AC-2.1.1 the sidebar shows Chain and Free area, and nodes expand and collapse', async ({ page }) => {
  await signIn(page, 'member1');
  await openWiki(page);
  await expect(page.getByRole('tree', { name: 'Chain' })).toBeVisible();
  await expect(page.getByRole('tree', { name: 'Free area' })).toBeVisible();
  const t = tree(page, 'Chain');
  await expect(docRow(t, 'Reliability')).toBeVisible();
  await t.getByRole('button', { name: 'Expand Reliability' }).click();
  await expect(docRow(t, 'Self-serve ops')).toBeVisible();
  await t.getByRole('button', { name: 'Collapse Reliability' }).click();
  await expect(docRow(t, 'Self-serve ops')).toBeHidden();
});

test('AC-2.1.2 renaming changes the slug and the old URL returns 301 (API)', async ({ page }) => {
  await signIn(page, 'member1');
  const title = unique('Q1 strategy ');
  const created = await call(page, 'POST', '/v1/projects/alpha/docs', { root: 'free', title });
  expectProblem(created, 201);
  const oldSlug = created.body.slug;
  const renamed = await call(page, 'PATCH', `/v1/projects/alpha/docs/${created.body.id}`, { title: title.replace('Q1', '2027') });
  expectProblem(renamed, 200);
  expect(renamed.body.slug).not.toBe(oldSlug);
  const r = await page.request.get(p(`/alpha/wiki/${oldSlug}`), { maxRedirects: 0, headers: { Accept: 'text/html' } });
  expect(r.status()).toBe(301);
  expect(r.headers()['location']).toContain(`/alpha/wiki/${renamed.body.slug}`);
});

test('AC-2.1.3 a second doc titled the same gets its own slug (API)', async ({ page }) => {
  await signIn(page, 'member1');
  const title = unique('Notes ');
  const a = await call(page, 'POST', '/v1/projects/alpha/docs', { root: 'free', title });
  const b = await call(page, 'POST', '/v1/projects/alpha/docs', { root: 'free', title });
  expectProblem(a, 201);
  expectProblem(b, 201);
  expect(b.body.slug).not.toBe(a.body.slug);
});

test('AC-2.1.4 the breadcrumb of Cycle 14 Scope names every ancestor, each a link', async ({ page }) => {
  await signIn(page, 'member1');
  await page.goto(p('/alpha/wiki/scope'));
  const crumbs = page.getByRole('navigation', { name: 'Breadcrumb' });
  await expect(crumbs.getByRole('listitem')).toHaveText(['Reliability', 'Self-serve ops', 'Runbooks', 'Plan 4', 'Cycle 14: 261130-runbooks', 'Scope']);
  await crumbs.getByRole('link', { name: 'Plan 4' }).click();
  await expect(page).toHaveURL(/\/alpha\/wiki\/plan-4$/);
});

test('AC-2.1.5 the filter shows only Scope docs with their ancestors open', async ({ page }) => {
  await signIn(page, 'member1');
  await openWiki(page);
  await page.getByRole('searchbox', { name: 'Filter docs by title' }).fill('scope');
  const t = tree(page, 'Chain');
  // AC-3's fixtures add Plan 5 with Cycle 20, which has its own Scope
  await expect(t.getByRole('link')).toHaveText(['Reliability', 'Self-serve ops', 'Runbooks', 'Plan 4', 'Cycle 14: 261130-runbooks', 'Scope',
    'Cycle 15: 261214-runbooks', 'Scope', 'Plan 5', 'Cycle 20: 261204-alerts', 'Scope']);
  await expect(tree(page, 'Free area').getByRole('link')).toHaveCount(0);
});

test('AC-2.1.6 dragging Meeting 1 to the Free area root moves it, and the move is in its activity', async ({ page }) => {
  await signIn(page, 'member1');
  await openWiki(page);
  const free = tree(page, 'Free area');
  await free.getByRole('button', { name: 'Expand Notes' }).click();
  try {
    await docRow(free, 'Meeting 1').dragTo(page.getByRole('region', { name: 'Free area' }).getByText('Free area', { exact: true }));
    await expect.poll(async () => (await call(page, 'GET', `/v1/projects/alpha/docs/${DOC.meeting1}`)).body.parentId ?? null).toBeNull();
    await page.goto(p('/alpha/wiki/meeting-1'));
    await page.getByRole('button', { name: 'More actions' }).click();
  await page.getByRole('menuitem', { name: 'Activity' }).click();
    await expect(page.getByRole('list', { name: 'Activity' }).getByRole('listitem').first()).toContainText('Mai Member moved it');
  } finally {
    // put the fixture back under Notes
    expectProblem(await call(page, 'POST', `/v1/projects/alpha/docs/${DOC.meeting1}/move`, { parentId: DOC.notes }), 200);
  }
});

test('AC-2.1.7 Move to… under Reliability refuses Cycle 14 with the rule', async ({ page }) => {
  await signIn(page, 'member1');
  await openWiki(page);
  const chain = tree(page, 'Chain');
  for (const n of ['Reliability', 'Self-serve ops', 'Runbooks', 'Plan 4']) await chain.getByRole('button', { name: `Expand ${n}` }).click();
  await docRow(chain, 'Cycle 14: 261130-runbooks').hover();
  await chain.getByRole('button', { name: 'Actions for Cycle 14: 261130-runbooks' }).click();
  await page.getByRole('menuitem', { name: 'Move to…' }).click();
  const dialog = page.getByRole('dialog', { name: /Move/ });
  await dialog.getByRole('button', { name: 'Reliability', exact: true }).click();
  await dialog.getByRole('button', { name: 'Move', exact: true }).click();
  await expect(dialog.getByRole('alert')).toHaveText('A cycle must sit under a plan');
});

test('AC-2.1.8 a reorder by member1 is the order guest1 sees', async ({ browser }) => {
  const member = await (await browser.newContext()).newPage();
  await signIn(member, 'member1');
  const a = unique('Order A ');
  const b = unique('Order B ');
  const ra = await call(member, 'POST', '/v1/projects/alpha/docs', { root: 'free', title: a });
  const rb = await call(member, 'POST', '/v1/projects/alpha/docs', { root: 'free', title: b });
  await openWiki(member);
  const free = tree(member, 'Free area');
  // drag B above A
  await docRow(free, b).dragTo(docRow(free, a), { targetPosition: { x: 20, y: 2 } });
  await expect.poll(async () => order(member, [ra.body.id, rb.body.id])).toEqual([rb.body.id, ra.body.id]);

  const guest = await (await browser.newContext()).newPage();
  await signIn(guest, 'guest1');
  await openWiki(guest);
  const titles = await tree(guest, 'Free area').getByRole('link').allTextContents();
  expect(titles.indexOf(b)).toBeLessThan(titles.indexOf(a));
});

async function order(page: Page, ids: string[]) {
  const r = await call(page, 'GET', '/v1/projects/alpha/docs/tree');
  return r.body.items.filter((n: { id: string }) => ids.includes(n.id))
    .sort((x: { sortKey: string }, y: { sortKey: string }) => (x.sortKey < y.sortKey ? -1 : 1)).map((n: { id: string }) => n.id);
}

test('AC-2.1.9 Plan 4 stays expanded for member1 after a reload, and collapsed for admin1', async ({ browser }) => {
  const member = await (await browser.newContext()).newPage();
  await signIn(member, 'member1');
  await openWiki(member);
  const chain = tree(member, 'Chain');
  for (const n of ['Reliability', 'Self-serve ops', 'Runbooks', 'Plan 4']) {
    const expand = chain.getByRole('button', { name: `Expand ${n}` });
    if (await expand.isVisible()) await expand.click();
  }
  await expect(chain.getByRole('treeitem', { name: /Plan 4/ }).first()).toHaveAttribute('aria-expanded', 'true');
  await member.waitForTimeout(800);   // the open nodes are saved shortly after a toggle
  await member.reload();
  await expect(tree(member, 'Chain').getByRole('button', { name: 'Collapse Plan 4' })).toBeVisible();

  const admin = await (await browser.newContext()).newPage();
  await signIn(admin, 'admin1');
  await openWiki(admin);
  await expect(tree(admin, 'Chain').getByRole('button', { name: 'Collapse Plan 4' })).toHaveCount(0);
});

test('AC-2.1.10 Recent lists the last 10 opened, newest first', async ({ page }) => {
  await signIn(page, 'member1');
  const slugs = ['reliability', 'self-serve-ops', 'runbooks', 'plan-4', 'cycle-14-261130-runbooks', 'cycle-15-261214-runbooks',
    'brief', 'scope', 'team', 'daily-01', 'daily-02', 'notes'];
  for (const s of slugs) {
    await page.goto(p(`/alpha/wiki/${s}`));
    await expect(page.locator('h1#doc-h')).toBeVisible();
  }
  await page.getByRole('button', { name: 'Recent' }).click();
  const recent = page.getByRole('region', { name: 'Recent docs' }).getByRole('link');
  await expect(recent).toHaveCount(10);
  await expect(recent.first()).toHaveText('Notes');
  await expect(recent.nth(9)).toHaveText('Runbooks');
});

test('AC-2.1.11 Runbooks shows type Tactic, status Ratified, owner and last editor', async ({ page }) => {
  await signIn(page, 'member1');
  await page.goto(p('/alpha/wiki/runbooks'));
  // the type is the tag above the title; status, owner and last editor are the line under it
  await expect(page.locator('article header').first()).toContainText('Tactic');
  const bar = page.locator('dl[aria-label="Properties"]');
  await expect(bar).toContainText('Ratified');
  await expect(bar).toContainText('Olivia Owner');
  await expect(bar).toContainText('Mai Member');
});
