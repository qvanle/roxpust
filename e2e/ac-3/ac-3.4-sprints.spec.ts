import { expect, test, type Locator, type Page } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
import { call, expectProblem, unique } from '../fixtures/api';
import { SPRINT } from '../fixtures/task';

// AC-3.4 sprints, in file order on the reseeded stack (workers: 1). The rows share one seed, so they run in an order
// that keeps each Given true: Cycle 14 is closed late (AC-3.4.11, 3.4.15), after the rows that need it Active.
// AC-3.4.3 starts a new Plan 4 cycle rather than Cycle 15, whose start (AC-3.4.2) would take it out of Planned before
// AC-3.4.11 needs it as the Close default.

const CYCLE15_DOC = '40000000-0000-4000-8000-000000000010';
const sprintUrl = (id: string, view = '') => p(`/alpha/task/-/sprint/${id}${view}`);
const column = (page: Page, label: string) => page.getByRole('region', { name: 'Board' }).getByRole('list', { name: new RegExp(`^${label}, `) });
const card = (page: Page, ref: string) => page.locator(`article[data-ref="${ref}"]`);
const toast = (page: Page, text: string | RegExp) => page.getByRole('status').filter({ hasText: text });

async function open(page: Page, user: string, id: string, view = '') {
  await page.setViewportSize({ width: 1600, height: 1400 });   // a native drag needs source and target on screen
  await signIn(page, user, `/alpha/task/-/sprint/${id}${view}`);
  await expect(page.getByRole('region', { name: 'Sprint' })).toBeVisible();
}

/** The same, for a page that is already signed in. */
async function show(page: Page, id: string, view = '') {
  await page.setViewportSize({ width: 1600, height: 1400 });
  await page.goto(sprintUrl(id, view));
  await expect(page.getByRole('region', { name: 'Sprint' })).toBeVisible();
}

async function story(page: Page, ref: string) {
  const r = await call(page, 'GET', `/v1/projects/alpha/stories/${ref}`);
  expectProblem(r, 200);
  return r.body as { ref: string; status: string; sprintId?: string; version: number };
}

async function drag(from: Locator, to: Locator, done: () => Promise<boolean>) {
  await expect(async () => {
    if (!(await done())) await from.dragTo(to);
    await expect.poll(done, { timeout: 2_000 }).toBe(true);
  }).toPass({ timeout: 15_000 });
}

/** Opens a Move to… menu and picks an item by keyboard only. */
async function byKeyboard(page: Page, menu: Locator, item: string) {
  await menu.focus();
  await page.keyboard.press('Enter');
  const items = page.getByRole('menuitem');
  await expect(items.first()).toBeFocused();
  const names = await items.allTextContents();
  const i = names.indexOf(item);
  expect(i, `menu has ${item}`).toBeGreaterThanOrEqual(0);
  for (let k = 0; k < i; k++) await page.keyboard.press('ArrowDown');
  await expect(items.nth(i)).toBeFocused();
  await page.keyboard.press('Enter');
}

test('AC-3.4.1 Cycle 14\'s name, dates and goal are read-only on the Task page and link to the cycle doc', async ({ page }) => {
  await open(page, 'member1', SPRINT.cycle14);
  const head = page.getByRole('region', { name: 'Sprint' });
  await expect(head.getByRole('heading', { level: 1 })).toHaveText(/^Cycle 14: /);
  await expect(head.getByRole('textbox')).toHaveCount(0);
  await expect(head.locator('input, textarea, select')).toHaveCount(0);
  await head.getByRole('link', { name: /^Cycle 14: / }).click();
  await expect(page).toHaveURL(/\/alpha\/wiki\/cycle-14-/);
});

test('AC-3.4.6 the header shows name, dates, "5 days left", goal, "8 of 11 done" and the cycle doc link', async ({ page }) => {
  await open(page, 'member1', SPRINT.cycle14);
  const head = page.getByRole('region', { name: 'Sprint' });
  await expect(head).toContainText('5 days left');
  await expect(head).toContainText('8 of 11 done');
  await expect(head).toContainText('Goal: Runbooks for every service');
  await expect(head).toContainText(/[A-Z][a-z]{2} \d{1,2} – [A-Z][a-z]{2} \d{1,2}|\d{1,2} [A-Z][a-z]{2} – \d{1,2} [A-Z][a-z]{2}/);
  await expect(head.getByRole('link', { name: /^Cycle 14: / })).toBeVisible();
  await expect(head).toContainText('Active');
});

test('AC-3.4.7 the board has one column per status in order, and a drag follows the gate rules', async ({ page }) => {
  await open(page, 'member1', SPRINT.cycle14);
  const titles = page.getByRole('region', { name: 'Board' }).getByRole('heading', { level: 3 });
  await expect(titles).toHaveText([/^Idea/, /^Refining/, /^Ready/, /^Specifying/, /^Implementing/, /^Review/, /^Done/]);
  // two steps at once is refused
  await drag(card(page, 'ALPHA-3'), column(page, 'Review'), async () => (await toast(page, 'Move one step at a time').count()) > 0);
  await expect(column(page, 'Ready').locator('article[data-ref="ALPHA-3"]')).toBeVisible();
  // one step into Gate 4, owned by admin1: it waits, and the card says so
  await drag(card(page, 'ALPHA-3'), column(page, 'Specifying'), async () => (await card(page, 'ALPHA-3').textContent())?.includes('Waiting for Adam Admin') ?? false);
  await expect(column(page, 'Ready').locator('article[data-ref="ALPHA-3"]')).toBeVisible();
  expect((await story(page, 'ALPHA-3')).status).toBe('ready');
});

test('AC-3.4.8 swimlanes by assignee stay on after a reload for member1 and are off for admin1', async ({ browser }) => {
  const member = await browser.newPage();
  await open(member, 'member1', SPRINT.cycle14);
  await member.getByRole('checkbox', { name: 'Swimlanes by assignee' }).check();
  await expect(member.getByRole('region', { name: 'Lane Mai Member' })).toBeVisible();
  await expect(member.getByRole('region', { name: 'Lane Unassigned' })).toBeVisible();
  await member.reload();
  await expect(member.getByRole('checkbox', { name: 'Swimlanes by assignee' })).toBeChecked();
  await expect(member.getByRole('region', { name: 'Lane Mai Member' })).toBeVisible();
  const admin = await browser.newPage();
  await open(admin, 'admin1', SPRINT.cycle14);
  await expect(admin.getByRole('checkbox', { name: 'Swimlanes by assignee' })).not.toBeChecked();
  await expect(admin.getByRole('region', { name: /^Lane / })).toHaveCount(0);
  await member.getByRole('checkbox', { name: 'Swimlanes by assignee' }).uncheck();
  await member.close();
  await admin.close();
});

test('AC-3.4.9 the list view is in rank order; dragging ALPHA-4 to the top puts it first for everyone', async ({ browser }) => {
  const member = await browser.newPage();
  await open(member, 'member1', SPRINT.cycle14, '/list');
  const rows = member.getByRole('table', { name: 'Sprint stories' }).locator('tr[data-ref]');
  const refs = () => rows.evaluateAll((trs) => trs.map((t) => t.getAttribute('data-ref')));
  expect((await refs())[0]).toBe('ALPHA-2');
  await drag(member.locator('tr[data-ref="ALPHA-4"]'), rows.first(), async () => (await refs())[0] === 'ALPHA-4');
  const admin = await browser.newPage();
  await signIn(admin, 'admin1');
  const list = await call(admin, 'GET', `/v1/projects/alpha/stories?sprint=${SPRINT.cycle14}`);
  expect(list.body.items[0].ref).toBe('ALPHA-4');
  await member.close();
  await admin.close();
});

test('AC-3.4.10 by keyboard only, member1 moves stories to another status, sprint and rank through Move to…', async ({ page }) => {
  await open(page, 'member1', SPRINT.cycle14, '/list');
  // status: ALPHA-4 Implementing → Review (Gate 5 is member1's, so it applies)
  await byKeyboard(page, page.getByRole('button', { name: 'Move ALPHA-4' }), 'Status: Review');
  await expect.poll(async () => (await story(page, 'ALPHA-4')).status).toBe('review');
  // the menu quotes the row's version, so the rank waits for the list to show the move
  await expect(page.locator('tr[data-ref="ALPHA-4"]')).toContainText('Review');
  // rank: ALPHA-4 to the bottom of the sprint
  await byKeyboard(page, page.getByRole('button', { name: 'Move ALPHA-4' }), 'Rank: bottom');
  const rows = page.getByRole('table', { name: 'Sprint stories' }).locator('tr[data-ref]');
  await expect.poll(async () => rows.last().getAttribute('data-ref')).toBe('ALPHA-4');
  // sprint: a story of Cycle 20 to Cycle 15
  const r = await call(page, 'POST', '/v1/projects/alpha/stories', { title: unique('Keyboard '), sprintId: SPRINT.cycle20 });
  expectProblem(r, 201);
  const cycle15 = (await call(page, 'GET', `/v1/projects/alpha/sprints/${SPRINT.cycle15}`)).body.title;
  await page.goto(sprintUrl(SPRINT.cycle20, '/list'));
  await byKeyboard(page, page.getByRole('button', { name: `Move ${r.body.ref}` }), `Sprint: ${cycle15}`);
  await expect.poll(async () => (await story(page, r.body.ref)).sprintId).toBe(SPRINT.cycle15);
});

test('AC-3.4.14 member1 sees admin1\'s move of ALPHA-4 on the board without a reload', async ({ browser }) => {
  const member = await browser.newPage();
  await open(member, 'member1', SPRINT.cycle14);
  await expect(column(member, 'Review').locator('article[data-ref="ALPHA-4"]')).toBeVisible();
  const admin = await browser.newPage();
  await signIn(admin, 'admin1');
  expectProblem(await call(admin, 'POST', '/v1/projects/alpha/stories/ALPHA-4/move', { toStatus: 'implementing', comment: 'Needs another pass' }), 200);
  await expect(column(member, 'Implementing').locator('article[data-ref="ALPHA-4"]')).toBeVisible();
  await member.close();
  await admin.close();
});

test('AC-3.4.16 two moves of ALPHA-4 at once: the first applies, the other gets 409 and its user sees a notice and the real place', async ({ browser }) => {
  const member = await browser.newPage();
  const admin = await browser.newPage();
  await signIn(admin, 'admin1');
  await signIn(member, 'member1');
  // in parallel requests with the same version: exactly one applies
  const v = (await story(admin, 'ALPHA-4')).version;
  const [a, b] = await Promise.all([
    call(admin, 'POST', '/v1/projects/alpha/stories/ALPHA-4/rank', { to: 'top' }, { 'If-Match': `"${v}"` }),
    call(member, 'POST', '/v1/projects/alpha/stories/ALPHA-4/rank', { to: 'bottom' }, { 'If-Match': `"${v}"` }),
  ]);
  expect([a.status, b.status].sort()).toEqual([200, 409]);
  // on a board that has not heard yet, the loser sees a notice, then ALPHA-4 where it really is
  await member.route('**/events*', (r) => r.abort());
  await show(member, SPRINT.cycle14);
  await expect(column(member, 'Implementing').locator('article[data-ref="ALPHA-4"]')).toBeVisible();
  expectProblem(await call(admin, 'POST', '/v1/projects/alpha/stories/ALPHA-4/move', { toStatus: 'specifying', comment: 'Spec is thin' }), 200);
  await byKeyboard(member, member.getByRole('button', { name: 'Move ALPHA-4' }), 'Status: Review');
  await expect(toast(member, 'Someone else moved it first')).toBeVisible();
  await expect(column(member, 'Specifying').locator('article[data-ref="ALPHA-4"]')).toBeVisible();
  expect((await story(member, 'ALPHA-4')).status).toBe('specifying');
  await member.close();
  await admin.close();
});

test('AC-3.4.4 ALPHA-2 added to Cycle 20 leaves Cycle 14; it is never in both', async ({ page }) => {
  await signIn(page, 'member1');
  expectProblem(await call(page, 'POST', '/v1/projects/alpha/stories/ALPHA-2/plan', { sprintId: SPRINT.cycle20 }), 200);
  const in14 = await call(page, 'GET', `/v1/projects/alpha/stories?sprint=${SPRINT.cycle14}`);
  const in20 = await call(page, 'GET', `/v1/projects/alpha/stories?sprint=${SPRINT.cycle20}`);
  expect(in14.body.items.map((s: { ref: string }) => s.ref)).not.toContain('ALPHA-2');
  expect(in20.body.items.map((s: { ref: string }) => s.ref)).toContain('ALPHA-2');
  // back where the fixtures have it, for the close rows below
  expectProblem(await call(page, 'POST', '/v1/projects/alpha/stories/ALPHA-2/plan', { sprintId: SPRINT.cycle14 }), 200);
});

test('AC-3.4.5 the calendar shows each sprint as a bar coloured by plan, with its state by word and shape', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 1000 });
  await signIn(page, 'member1', '/alpha/task/-/calendar');
  const bars = page.getByRole('list', { name: /^Sprints in / }).getByRole('listitem');
  const bar = (name: RegExp) => bars.filter({ hasText: name }).getByRole('link');
  await expect(bar(/Cycle 14: /)).toBeVisible();
  await expect(bar(/Cycle 14: /)).toContainText('Active');
  await expect(bar(/Cycle 14: /)).toHaveAttribute('data-state', 'active');
  const plan4 = await bar(/Cycle 14: /).evaluate((e) => getComputedStyle(e).borderTopColor);
  const plan5 = await bar(/Cycle 20: /).evaluate((e) => getComputedStyle(e).borderTopColor);
  expect(plan4).not.toBe(plan5);
  await page.getByRole('button', { name: 'Quarter' }).click();
  await expect(bar(/Cycle 15: /)).toContainText('Planned');
  await expect(bar(/Cycle 15: /)).toHaveCSS('border-top-style', 'dashed');
  const closed = bars.filter({ hasText: 'Closed' }).first().getByRole('link');
  await expect(closed).toHaveAttribute('data-state', 'closed');
  await expect(closed).toHaveCSS('border-top-style', 'dotted');
  expect(await bar(/Cycle 15: /).evaluate((e) => getComputedStyle(e).borderTopColor)).toBe(plan4);
});

test('AC-3.4.3 with Cycle 14 and Cycle 20 Active, admin1 starts another Plan 4 sprint: three are Active, each with its own board', async ({ page }) => {
  await signIn(page, 'admin1');
  const plan4 = (await call(page, 'GET', `/v1/projects/alpha/sprints/${SPRINT.cycle14}`)).body.planId;
  const today = new Date().toISOString().slice(0, 10);
  const c = await call(page, 'POST', '/v1/projects/alpha/docs', { parentId: plan4, title: `${today.slice(2).replaceAll('-', '')}-extra`, cycle: { start: today, end: today } });
  expectProblem(c, 201);
  expectProblem(await call(page, 'POST', `/v1/projects/alpha/docs/${c.body.id}/ratify`), 200);
  const sp = (await call(page, 'GET', '/v1/projects/alpha/sprints')).body.items.find((x: { cycleId: string }) => x.cycleId === c.body.id);
  await page.goto(sprintUrl(sp.id));
  await page.getByRole('region', { name: 'Sprint' }).getByRole('button', { name: 'Start' }).click();
  await expect(page.getByRole('region', { name: 'Sprint' })).toContainText('Active');
  const tabs = page.getByRole('navigation', { name: 'Task views' }).getByRole('link');
  for (const name of ['Cycle 14', 'Cycle 20', c.body.title.split(':')[0]]) {
    await tabs.filter({ hasText: new RegExp(`^${name}$`) }).click();
    await expect(page.getByRole('region', { name: 'Board' })).toBeVisible();
  }
  const active = await call(page, 'GET', '/v1/projects/alpha/sprints?state=active');
  expect(active.body.items.length).toBe(3);
});

// AC-3.5.3 runs here: once AC-3.4.15 closes Cycle 14, Plan 4's last six closed sprints are no longer the seeded six
test('AC-3.5.3 member1 opens velocity: six bars for Plan 4 in date order, 7 9 8 10 6 9, average 8.2', async ({ page }) => {
  await open(page, 'member1', SPRINT.cycle14, '/report');
  const chart = page.getByRole('region', { name: 'Velocity' });
  await expect(chart.getByRole('img')).toHaveAttribute('aria-label', /Velocity: .*; average 8\.2$/);
  const bars = chart.locator('rect[data-done]');
  await expect(bars).toHaveCount(6);
  expect(await bars.evaluateAll((rs) => rs.map((r) => Number(r.getAttribute('data-done'))))).toEqual([7, 9, 8, 10, 6, 9]);
  await expect(chart).toContainText('Average 8.2 a sprint');
  await chart.getByRole('button', { name: 'Table view' }).click();
  await expect(chart.getByRole('table', { name: 'Velocity' }).locator('tbody tr')).toHaveCount(6);
});

test('AC-3.4.15 ALPHA-2 waits at Gate 6; at close it is carried to Cycle 15, where owner1 approves it to Done', async ({ browser }) => {
  // the Given: ALPHA-2 waits at Gate 6 in Cycle 14
  const member = await browser.newPage();
  await signIn(member, 'member1');
  expectProblem(await call(member, 'POST', '/v1/projects/alpha/stories/ALPHA-2/move', { toStatus: 'done' }), 202);
  await member.close();
  // AC-3.4.11 is the same close: two of three open stories to Cycle 15, the default, and one to the backlog
  const admin = await browser.newPage();
  await open(admin, 'admin1', SPRINT.cycle14);
  await admin.getByRole('region', { name: 'Sprint' }).getByRole('button', { name: 'Close' }).click();
  const dialog = admin.getByRole('dialog', { name: /^Close Cycle 14/ });
  const where = (ref: string) => dialog.getByRole('combobox', { name: `Where ${ref} goes` });
  await expect(dialog.getByRole('table', { name: 'Open stories' }).locator('tbody tr')).toHaveCount(3);
  for (const ref of ['ALPHA-2', 'ALPHA-3', 'ALPHA-4']) await expect(where(ref)).toHaveValue(SPRINT.cycle15);
  await where('ALPHA-3').selectOption({ label: 'Backlog' });
  await dialog.getByRole('button', { name: 'Close sprint' }).click();
  await expect(admin.getByRole('region', { name: 'Sprint' })).toContainText('Closed');
  expect((await story(admin, 'ALPHA-2')).sprintId).toBe(SPRINT.cycle15);
  expect((await story(admin, 'ALPHA-4')).sprintId).toBe(SPRINT.cycle15);
  expect((await story(admin, 'ALPHA-3')).sprintId ?? null).toBeNull();
  await admin.close();

  const owner = await browser.newPage();
  await signIn(owner, 'owner1', '/alpha/task/-/waiting');
  const row = owner.getByRole('row').filter({ hasText: 'ALPHA-2' });
  await expect(row).toContainText('Gate 6');
  await row.getByRole('button', { name: 'Approve ALPHA-2 to Done' }).click();
  await expect(row).toHaveCount(0);
  await expect.poll(async () => (await story(owner, 'ALPHA-2')).status, { timeout: 15_000 }).toBe('done');
  expect((await story(owner, 'ALPHA-2')).sprintId).toBe(SPRINT.cycle15);
  await owner.close();
});

test('AC-3.4.13 in closed Cycle 14 member1 cannot move a story; its stories and counts still show', async ({ page }) => {
  await open(page, 'member1', SPRINT.cycle14);
  const head = page.getByRole('region', { name: 'Sprint' });
  await expect(head).toContainText('Closed');
  await expect(head).toContainText('8 of 11 done');
  await expect(column(page, 'Done').getByRole('listitem')).toHaveCount(8);
  await expect(page.getByRole('button', { name: /^Move ALPHA-/ })).toHaveCount(0);
  await expect(card(page, 'ALPHA-5')).toHaveAttribute('draggable', 'false');
  expectProblem(await call(page, 'POST', '/v1/projects/alpha/stories/ALPHA-5/move', { toStatus: 'review', comment: 'Again' }), 409, 'sprint.closed');
});

test('AC-3.4.2 Start on Draft Cycle 15 is refused; member1 has neither button and the API refuses both; ratified, it starts', async ({ browser }) => {
  const member = await browser.newPage();
  await open(member, 'member1', SPRINT.cycle15);
  await expect(member.getByRole('button', { name: 'Start' })).toHaveCount(0);
  await expect(member.getByRole('button', { name: 'Close' })).toHaveCount(0);
  expectProblem(await call(member, 'POST', `/v1/projects/alpha/sprints/${SPRINT.cycle15}/start`), 403);
  expectProblem(await call(member, 'POST', `/v1/projects/alpha/sprints/${SPRINT.cycle15}/close`, { placements: [] }), 403);
  const admin = await browser.newPage();
  await open(admin, 'admin1', SPRINT.cycle15);
  await admin.getByRole('button', { name: 'Start' }).click();
  await expect(toast(admin, 'Ratify the cycle doc before starting its sprint')).toBeVisible();
  await expect(admin.getByRole('region', { name: 'Sprint' })).toContainText('Planned');
  expectProblem(await call(admin, 'POST', `/v1/projects/alpha/docs/${CYCLE15_DOC}/ratify`), 200);
  await admin.reload();
  await admin.getByRole('button', { name: 'Start' }).click();
  await expect(admin.getByRole('region', { name: 'Sprint' })).toContainText('Active');
  await member.close();
  await admin.close();
});

test('AC-3.4.12 with no Planned sprint in Plan 5, closing Cycle 20 defaults every open story to the backlog', async ({ page }) => {
  await signIn(page, 'admin1');
  const r = await call(page, 'POST', '/v1/projects/alpha/stories', { title: unique('Open in 20 '), sprintId: SPRINT.cycle20 });
  expectProblem(r, 201);
  await show(page, SPRINT.cycle20);
  await page.getByRole('region', { name: 'Sprint' }).getByRole('button', { name: 'Close' }).click();
  const dialog = page.getByRole('dialog', { name: /^Close Cycle 20/ });
  const selects = dialog.getByRole('combobox');
  await expect(selects.first()).toBeVisible();
  for (const s of await selects.all()) await expect(s).toHaveValue('');
  await expect(selects.first().locator('option:checked')).toHaveText('Backlog');
  await dialog.getByRole('button', { name: 'Cancel' }).click();
});
