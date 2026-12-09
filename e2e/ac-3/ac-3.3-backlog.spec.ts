import { expect, test, type Locator, type Page } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
import { call, expectProblem, unique } from '../fixtures/api';
import { SPRINT } from '../fixtures/task';

// AC-3.3 the backlog. Rows run in file order on the reseeded stack (workers: 1); AC-3.3.1 reads the seeded order first.

async function backlog(page: Page, user: string): Promise<Locator> {
  // tall enough that a drag's source and target rows are both on screen: a native drag does not scroll
  await page.setViewportSize({ width: 1440, height: 1600 });
  await signIn(page, user, '/alpha/task/-/backlog');
  const table = page.getByRole('table', { name: 'Backlog' });
  await expect(table.locator('tr[data-ref]').first()).toBeVisible();
  return table;
}

const rows = (t: Locator) => t.locator('tr[data-ref]');
const refs = (t: Locator) => rows(t).evaluateAll((trs) => trs.map((tr) => tr.getAttribute('data-ref')!));
const row = (t: Locator, ref: string) => t.locator(`tr[data-ref="${ref}"]`);
const cell = (r: Locator, i: number) => r.locator('td').nth(i);   // 1 ID, 2 title, 3 status, 4 priority, 5 assignee, 6 tactic, 7 labels, 8 due

/** A native drag; Chromium sometimes drops the first one while the list re-renders, so it is retried until `done` holds. */
async function drag(from: Locator, to: Locator, done: () => Promise<boolean>) {
  await expect(async () => {
    if (!(await done())) await from.dragTo(to);
    await expect.poll(done, { timeout: 2_000 }).toBe(true);
  }).toPass({ timeout: 15_000 });
}

async function moveTo(t: Locator, ref: string, item: string) {
  await row(t, ref).getByRole('button', { name: `Move ${ref}` }).click();
  await t.page().getByRole('menuitem', { name: item }).click();
}

test('AC-3.3.1 guest1 sees ALPHA-1 and ALPHA-13 to 40 in rank order with every column, and no sprint stories', async ({ page }) => {
  const t = await backlog(page, 'guest1');
  const expected = ['ALPHA-1', ...Array.from({ length: 28 }, (_, i) => `ALPHA-${i + 13}`)];
  const got = await refs(t);
  expect(got.slice(0, expected.length)).toEqual(expected);
  for (const n of [2, 3, 4, 5, 12]) expect(got).not.toContain(`ALPHA-${n}`);
  await expect(t.getByRole('columnheader')).toHaveText(['', 'ID', 'Title', 'Status', 'Priority', 'Assignee', 'Tactic', 'Labels', 'Due', '']);
  const r15 = row(t, 'ALPHA-15');
  await expect(cell(r15, 2)).toContainText('(15)');
  await expect(cell(r15, 3)).toContainText('Specifying');
  await expect(cell(r15, 3)).toContainText('Overdue');
  await expect(cell(r15, 4)).toHaveText('Low');
  await expect(cell(r15, 5)).toHaveText('Mai Member');
  await expect(cell(r15, 6)).toHaveText('Runbooks');
  await expect(cell(r15, 7)).toHaveText('infra');
  await expect(cell(r15, 8)).not.toBeEmpty();
  await expect(r15.getByRole('button', { name: 'Move ALPHA-15' })).toHaveCount(0);   // guests do not rank
});

test('AC-3.3.2 member1 drags ALPHA-20 above ALPHA-13 and moves ALPHA-1 to the bottom; admin1 sees the same order', async ({ browser }) => {
  const member = await browser.newPage();
  const t = await backlog(member, 'member1');
  await drag(row(t, 'ALPHA-20'), row(t, 'ALPHA-13'), async () => { const r = await refs(t); return r.indexOf('ALPHA-13') - r.indexOf('ALPHA-20') === 1; });
  await moveTo(t, 'ALPHA-1', 'Move to bottom');
  await expect.poll(async () => (await refs(t)).at(-1)).toBe('ALPHA-1');
  const admin = await browser.newPage();
  const a = await backlog(admin, 'admin1');
  const seen = await refs(a);
  expect(seen.indexOf('ALPHA-13') - seen.indexOf('ALPHA-20')).toBe(1);
  expect(seen.at(-1)).toBe('ALPHA-1');
  await member.close();
  await admin.close();
});

test('AC-3.3.3 guest1 cannot re-rank', async ({ page }) => {
  await signIn(page, 'guest1');
  expectProblem(await call(page, 'POST', '/v1/projects/alpha/stories/ALPHA-14/rank', { to: 'top' }), 403);
  expectProblem(await call(page, 'POST', '/v1/projects/alpha/stories/ALPHA-14/plan', { sprintId: SPRINT.cycle15 }), 403);
});

test('AC-3.3.4 member1 filters by status, tactic, label, assignee, priority and text; clearing restores the order', async ({ page }) => {
  const t = await backlog(page, 'member1');
  const before = await refs(t);
  const each = async (label: string, option: string, col: number, text: string | RegExp) => {
    await page.getByRole('combobox', { name: label }).selectOption({ label: option });
    await expect(rows(t).first()).toBeVisible();
    await expect.poll(async () => (await refs(t)).length).toBeLessThan(before.length);
    for (const r of await rows(t).all()) await expect(cell(r, col)).toContainText(text);
    await page.getByRole('button', { name: 'Clear' }).click();
    await expect.poll(() => refs(t)).toEqual(before);
  };
  await each('Status', 'Ready', 3, 'Ready');
  await each('Tactic', 'Runbooks', 6, 'Runbooks');
  await each('Label', 'infra', 7, 'infra');
  await each('Assignee', 'Mai Member', 5, 'Mai Member');
  await each('Priority', 'Urgent', 4, 'Urgent');
  await page.getByRole('searchbox', { name: 'Search stories' }).fill('restores');
  await expect.poll(async () => (await refs(t)).length).toBeLessThan(before.length);
  for (const r of await rows(t).all()) await expect(cell(r, 2)).toContainText('restores');
  await page.getByRole('button', { name: 'Clear' }).click();
  await expect.poll(() => refs(t)).toEqual(before);
});

test('AC-3.3.5 a drag under the infra filter places the story right above the other in the full order', async ({ page }) => {
  const t = await backlog(page, 'member1');
  await page.getByRole('combobox', { name: 'Label' }).selectOption({ label: 'infra' });
  await expect(row(t, 'ALPHA-14')).toHaveCount(0);
  const shown = await refs(t);
  const [first, , third] = shown;
  await drag(row(t, third), row(t, first), async () => (await refs(t)).slice(0, 2).join() === [third, first].join());
  await page.getByRole('button', { name: 'Clear' }).click();
  await expect(row(t, 'ALPHA-14')).toBeVisible();
  await expect.poll(async () => { const all = await refs(t); return all.indexOf(first) - all.indexOf(third); }).toBe(1);
});

test('AC-3.3.6 member1 drags ALPHA-13 onto Cycle 15\'s sprint: it leaves the backlog and is in that sprint', async ({ page }) => {
  const t = await backlog(page, 'member1');
  await drag(row(t, 'ALPHA-13'), page.locator('[data-sprint^="Cycle 15"]'), async () => (await row(t, 'ALPHA-13').count()) === 0);
  const r = await call(page, 'GET', `/v1/projects/alpha/stories?sprint=${SPRINT.cycle15}`);
  expect(r.body.items.map((s: { ref: string }) => s.ref)).toContain('ALPHA-13');
});

test('AC-3.3.7 member1 saves "Urgent infra"; guest1 sees it and a wiki Task list block can pick it', async ({ browser }) => {
  const member = await browser.newPage();
  const t = await backlog(member, 'member1');
  const name = unique('Urgent infra ');
  await member.getByRole('combobox', { name: 'Priority' }).selectOption({ label: 'Urgent' });
  await member.getByRole('combobox', { name: 'Label' }).selectOption({ label: 'infra' });
  await expect.poll(async () => (await refs(t)).length).toBeGreaterThan(0);
  const narrowed = await refs(t);
  await member.getByRole('button', { name: 'Save filter' }).click();
  await member.getByRole('dialog', { name: 'Save filter' }).getByRole('textbox', { name: 'Name' }).fill(name);
  await member.getByRole('dialog', { name: 'Save filter' }).getByRole('button', { name: 'Save' }).click();
  await expect(member.getByRole('combobox', { name: 'Saved filter' })).toHaveValue(/.+/);
  await expect.poll(() => refs(t)).toEqual(narrowed);

  const guest = await browser.newPage();
  await backlog(guest, 'guest1');
  await expect(guest.getByRole('combobox', { name: 'Saved filter' }).getByRole('option', { name })).toHaveCount(1);

  const d = await call(member, 'POST', '/v1/projects/alpha/docs', { root: 'free', title: unique('Task list ') });
  expectProblem(d, 201);
  await member.goto(p(`/alpha/wiki/${d.body.slug}`));
  const ed = member.getByRole('textbox', { name: 'Doc content' });
  await expect(ed).toHaveAttribute('contenteditable', 'true');
  await ed.click();
  await member.keyboard.type('/Task list');
  await member.keyboard.press('Enter');
  const pick = ed.getByRole('combobox', { name: 'Saved filter for this list' });
  await pick.selectOption({ label: name });
  const list = ed.getByRole('table', { name: `Task list: ${name}` });
  await expect(list.locator('tbody tr')).toHaveCount(narrowed.length);
  for (const ref of narrowed) await expect(list).toContainText(ref);
  await member.close();
  await guest.close();
});

test('AC-3.3.8 member1 groups the backlog by tactic: Runbooks and No tactic, each with a count', async ({ page }) => {
  const t = await backlog(page, 'member1');
  await page.getByRole('checkbox', { name: 'Group by tactic' }).check();
  const runbooks = t.locator('tbody[aria-label^="Runbooks, "]');
  const none = t.locator('tbody[aria-label^="No tactic, "]');
  await expect(runbooks).toBeVisible();
  await expect(none).toBeVisible();
  for (const g of [runbooks, none]) {
    const n = await g.locator('tr[data-ref]').count();
    await expect(g.locator('tr').first()).toContainText(String(n));
    await expect(g).toHaveAttribute('aria-label', new RegExp(`, ${n}$`));
  }
  await expect(none.locator('tr[data-ref="ALPHA-1"]')).toHaveCount(1);
  for (const r of await runbooks.locator('tr[data-ref]').all()) await expect(cell(r, 6)).toHaveText('Runbooks');
});

test('AC-3.3.9 a story from the header lands at the bottom; one from the row under ALPHA-15 lands right under it', async ({ page }) => {
  const t = await backlog(page, 'member1');
  const first = unique('From the header ');
  await page.getByRole('textbox', { name: 'New story', exact: true }).fill(first);
  await page.getByRole('button', { name: 'Add', exact: true }).click();
  await expect.poll(async () => cell(rows(t).last(), 2).textContent()).toBe(first);
  const second = unique('Under 15 ');
  await moveTo(t, 'ALPHA-15', 'Add a story below');
  await page.getByRole('textbox', { name: 'New story under ALPHA-15' }).fill(second);
  await page.getByRole('textbox', { name: 'New story under ALPHA-15' }).press('Enter');
  await expect.poll(async () => {
    const all = rows(t);
    const i = (await refs(t)).indexOf('ALPHA-15');
    return cell(all.nth(i + 1), 2).textContent();
  }).toBe(second);
});
