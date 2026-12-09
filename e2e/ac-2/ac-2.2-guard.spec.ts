import { expect, test, type Page } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
import { call, expectProblem, unique } from '../fixtures/api';
import { DOC, docRow, expectDocTitle, tree } from '../fixtures/wiki';

// AC-2.2 Guard, templates and ratify, on the alpha fixtures: Gate 0 is owner1, Gate 1 is admin1 (deploy/dev/seed/003-wiki.sql).

/** A new Draft cycle under Plan 4, so each run starts clean. */
async function newCycle(page: Page) {
  const name = `261231-${unique('e2e').toLowerCase()}`;
  const r = await call(page, 'POST', '/v1/projects/alpha/docs', { parentId: DOC.plan4, title: name });
  expectProblem(r, 201);
  return r.body as { id: string; slug: string; title: string };
}

test('AC-2.2.1 a new doc takes the type its parent allows; the guard refuses with the rule named (API)', async ({ page }) => {
  await signIn(page, 'member1');
  const r = await call(page, 'POST', '/v1/projects/alpha/docs', { parentId: DOC.reliability, type: 'cycle', title: '261231-wrong' });
  expectProblem(r, 422, 'guard.parent_type');
  expect(r.body.detail).toBe('A cycle must sit under a plan');
  const s = await call(page, 'POST', '/v1/projects/alpha/docs', { parentId: DOC.reliability, title: unique('Strategy ') });
  expectProblem(s, 201);
  expect(s.body.type).toBe('strategy');
  expect(s.body.status).toBe('draft');
});

test('AC-2.2.2 a new cycle comes with its six sub-docs, in order', async ({ page }) => {
  await signIn(page, 'member1');
  const c = await newCycle(page);
  await page.goto(p(`/alpha/wiki/${c.slug}`));
  await expectDocTitle(page, c.title);
  const t = tree(page, 'Chain');
  const expand = t.getByRole('button', { name: `Expand ${c.title}` });
  if (await expand.isVisible()) await expand.click();
  for (const title of ['Brief', 'Scope', 'Team', 'Risks', 'Kickoff', 'Review']) {
    await expect(t.locator(`[data-doc="${title}"]`).last()).toBeVisible();
  }
});

test('AC-2.2.4 New daily adds Daily 01 before Review', async ({ page }) => {
  await signIn(page, 'member1');
  const c = await newCycle(page);
  await page.goto(p(`/alpha/wiki/${c.slug}`));
  await page.getByRole('button', { name: 'New daily' }).click();
  await expectDocTitle(page, 'Daily 01');
  const tr = await call(page, 'GET', '/v1/projects/alpha/docs/tree');
  const kids = (tr.body.items as { parentId?: string; title: string }[]).filter((n) => n.parentId === c.id).map((n) => n.title);
  expect(kids).toEqual(['Brief', 'Scope', 'Team', 'Risks', 'Kickoff', 'Daily 01', 'Review']);
});

test('AC-2.2.5 fixed sub-docs cannot be renamed or moved on their own (API)', async ({ page }) => {
  await signIn(page, 'member1');
  expectProblem(await call(page, 'PATCH', `/v1/projects/alpha/docs/${DOC.c14brief}`, { title: 'Other' }), 422, 'guard.fixed_subdoc');
  expectProblem(await call(page, 'POST', `/v1/projects/alpha/docs/${DOC.c14brief}/move`, { parentId: DOC.cycle15 }), 422, 'guard.fixed_subdoc');
});

test('AC-2.2.9 only the gate owner sees Ratify; ratifying saves a "Ratified" version', async ({ browser }) => {
  const member = await browser.newPage();
  await signIn(member, 'member1');
  const c = await newCycle(member);
  await member.goto(p(`/alpha/wiki/${c.slug}`));
  await expectDocTitle(member, c.title);
  await expect(member.getByRole('button', { name: 'Ratify' })).toHaveCount(0);
  expectProblem(await call(member, 'POST', `/v1/projects/alpha/docs/${c.id}/ratify`), 403, 'ratify.not_gate_owner');

  const admin = await browser.newPage();
  await signIn(admin, 'admin1');
  await admin.goto(p(`/alpha/wiki/${c.slug}`));
  const props = admin.getByRole('definition').filter({ hasText: 'Draft' });
  await expect(props).toBeVisible();
  await admin.getByRole('button', { name: 'Ratify' }).click();
  await expect(admin.getByLabel('Properties')).toContainText('Ratified');
  await expect(admin.getByLabel('Properties')).toContainText('by Adam Admin');
  await expect(admin.getByRole('button', { name: 'Ratify' })).toHaveCount(0);

  // AC-2.2.10: an edit by anyone returns it to Draft, and the banner names who
  const renamed = await call(member, 'PATCH', `/v1/projects/alpha/docs/${c.id}`, { title: `${c.title}-b` });
  expectProblem(renamed, 200);
  await admin.goto(p(`/alpha/wiki/${renamed.body.slug}`));
  await expect(admin.getByRole('status').filter({ hasText: 'Back to Draft' })).toContainText('Mai Member');
  await expect(admin.getByRole('button', { name: 'Ratify' })).toBeVisible();
  await member.close();
  await admin.close();
});

test('AC-2.2.7 Owners and Admins edit a template; AC-2.2.8 Reset to built-in', async ({ page }) => {
  await signIn(page, 'admin1');
  await page.goto(p('/alpha/settings/templates'));
  const list = page.getByRole('list', { name: 'Templates' });
  await list.getByRole('button', { name: /^Kickoff/ }).click();
  const md = page.getByLabel('Kickoff template (Markdown)');
  await expect(md).toHaveValue(/## Agenda/);
  const marker = unique('## Our kickoff ');
  await md.fill(`${marker}\n`);
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(list.getByRole('button', { name: /^Kickoff/ })).toContainText('Edited');
  await expect(page.getByText(/Edited by Adam Admin/)).toBeVisible();

  const listed = await call(page, 'GET', '/v1/projects/alpha/templates');
  expect(listed.body.items.find((t: { id: string }) => t.id === 'subdoc-kickoff').markdown).toContain(marker);

  await page.getByRole('button', { name: 'Reset to built-in' }).click();
  await expect(md).toHaveValue(/## Agenda/);
  await expect(list.getByRole('button', { name: /^Kickoff/ })).not.toContainText('Edited');
});

test('AC-2.2.7 Members see templates read-only and cannot save them', async ({ page }) => {
  await signIn(page, 'member1');
  await page.goto(p('/alpha/settings/templates'));
  await expect(page.getByLabel('Pillar template (Markdown)')).toHaveAttribute('readonly', '');
  await expect(page.getByRole('button', { name: 'Save', exact: true })).toHaveCount(0);
  expectProblem(await call(page, 'PUT', '/v1/projects/alpha/templates/pillar', { markdown: 'x' }), 403);
});

test('AC-2.2.3 the new-doc dialog shows the guard\'s refusal', async ({ page }) => {
  await signIn(page, 'member1');
  expectProblem(await call(page, 'POST', '/v1/projects/alpha/docs', { parentId: DOC.cycle15, title: 'Extra' }), 422, 'guard.parent_type');
  await page.goto(p(`/alpha/wiki/${DOC.plan4}`));
  await expectDocTitle(page, 'Plan 4');
  const row = docRow(tree(page, 'Chain'), 'Plan 4');
  await row.hover();
  await page.getByRole('button', { name: 'Actions for Plan 4' }).click();
  await page.getByRole('menuitem', { name: 'New doc here' }).click();
  const dialog = page.getByRole('dialog', { name: 'New doc in Plan 4' });
  await expect(dialog).toContainText('Type: Cycle');
  await dialog.getByLabel('Date').fill('2026-12-14');
  await dialog.getByLabel('Slug').fill('Not a date');
  await dialog.getByRole('button', { name: 'Create' }).click();
  await expect(dialog.getByRole('alert')).toContainText('A cycle is titled "Cycle N: YYMMDD-slug"');
});
