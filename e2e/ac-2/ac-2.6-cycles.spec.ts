import { expect, test, type Browser, type Page } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
import { call, expectProblem, newProject } from '../fixtures/api';

// AC-2.6 the cycle doc drives its sprint (FR-2.6). The rows name alpha's Plan 4, Cycle 14 and Cycle 15; those sprints
// carry the AC-3 board fixtures, so every row here runs in a project of its own with the same cast: owner1 owns it,
// admin1 owns Gate 1 (as in alpha) and member1 writes. A closed or started sprint here touches nothing in alpha.

test.describe.configure({ mode: 'serial' });

let key = '';
let plan = '';
let n = 0;
const pages: Record<string, Page> = {};

async function as(browser: Browser, user: string) {
  const page = await (await browser.newContext()).newPage();
  await page.setViewportSize({ width: 1600, height: 1200 });
  await signIn(page, user, '/');
  return page;
}

const base = () => `/v1/projects/${key}`;
const name = (word: string) => `261214-${word}${Date.now().toString(36)}${n++}`;

async function ok(page: Page, method: string, path: string, body?: unknown, status = 200) {
  const r = await call(page, method, path, body);
  expectProblem(r, status);
  return r.body;
}

/** A sprint made with its cycle doc through the API. */
async function sprint(word: string, extra: Record<string, unknown> = {}) {
  return ok(pages.member1, 'POST', `${base()}/sprints`, { planId: plan, name: name(word), ...extra }, 201);
}

async function startIt(s: { id: string; cycleId: string }) {
  await ok(pages.admin1, 'POST', `${base()}/docs/${s.cycleId}/ratify`);
  await ok(pages.admin1, 'POST', `${base()}/sprints/${s.id}/start`);
}

test.beforeAll(async ({ browser }) => {
  for (const u of ['owner1', 'admin1', 'member1']) pages[u] = await as(browser, u);
  key = await newProject(pages.owner1, 'cyc');
  await ok(pages.owner1, 'POST', `${base()}/members`, { handle: 'admin1', role: 'admin' }, 201);
  await ok(pages.owner1, 'POST', `${base()}/members`, { handle: 'member1', role: 'member' }, 201);
  const admin = await ok(pages.admin1, 'GET', '/v1/me');
  await ok(pages.owner1, 'PUT', `${base()}/gates/1`, { ownerUserId: admin.id });
  const pillar = await ok(pages.member1, 'POST', `${base()}/docs`, { root: 'chain', title: 'Reliability' }, 201);
  const strategy = await ok(pages.member1, 'POST', `${base()}/docs`, { parentId: pillar.id, title: 'Self-serve ops' }, 201);
  const tactic = await ok(pages.member1, 'POST', `${base()}/docs`, { parentId: strategy.id, title: 'Runbooks' }, 201);
  plan = (await ok(pages.member1, 'POST', `${base()}/docs`, { parentId: tactic.id, title: '' }, 201)).id;
});

test.afterAll(async () => {
  for (const page of Object.values(pages)) await page.context().close();
});

test('AC-2.6.1 member1 creates a cycle under the plan in the wiki: a Planned sprint with its number, dates and goal is on the Task page', async () => {
  const title = name('wiki');
  const c = await ok(pages.member1, 'POST', `${base()}/docs`, {
    parentId: plan, title, cycle: { start: '2026-12-14', end: '2026-12-27', goal: 'Runbooks for every alert' },
  }, 201);
  const sprints = (await ok(pages.member1, 'GET', `${base()}/sprints`)).items as { id: string; cycleId: string; state: string; number: number }[];
  const s = sprints.find((x) => x.cycleId === c.id)!;
  expect(s.state).toBe('planned');
  const page = pages.member1;
  await page.goto(p(`/${key}/task/-/sprint/${s.id}`));
  const head = page.getByRole('region', { name: 'Sprint' });
  await expect(head.getByRole('heading', { name: c.title })).toBeVisible();
  expect(c.title).toMatch(new RegExp(`^Cycle ${s.number}: `));
  await expect(head).toContainText('Planned');
  await expect(head).toContainText('Runbooks for every alert');
  await expect(head).toContainText(/14.*27/);
});

test('AC-2.6.2 member1 clicks New sprint on the Task page and picks the plan: a cycle doc and its sub-docs appear under it', async () => {
  const page = pages.member1;
  await page.goto(p(`/${key}/task`));
  await page.getByRole('button', { name: 'New sprint' }).click();
  const dialog = page.getByRole('dialog', { name: 'New sprint' });
  await expect(dialog.getByRole('combobox', { name: 'Plan' })).toContainText('Plan ');
  const word = name('button');
  const [yymmdd, slug] = word.split(/-(.+)/);
  await dialog.getByLabel('Date').fill(`20${yymmdd.slice(0, 2)}-${yymmdd.slice(2, 4)}-${yymmdd.slice(4, 6)}`);
  await dialog.getByLabel('Slug').fill(slug);
  await dialog.getByRole('button', { name: 'Make sprint' }).click();
  await expect(page).toHaveURL(new RegExp(`/${key}/task/-/sprint/[0-9a-f-]+$`));
  await expect(page.getByRole('region', { name: 'Sprint' }).getByRole('heading', { name: new RegExp(`: ${word}$`) })).toBeVisible();
  const tree = (await ok(page, 'GET', `${base()}/docs/tree`)).items as { id: string; parentId?: string; title: string; type: string }[];
  const cycle = tree.find((d) => d.title.endsWith(word))!;
  expect(cycle.parentId).toBe(plan);
  expect(tree.filter((d) => d.parentId === cycle.id).map((d) => d.title)).toEqual(expect.arrayContaining(['Scope', 'Kickoff', 'Review']));
});

test('AC-2.6.3 through the API, a sprint without a cycle doc is refused', async () => {
  expectProblem(await call(pages.member1, 'POST', `${base()}/sprints`, { name: name('none') }), 422, 'sprint.no_plan');
});

test('AC-2.6.4 member1 moves the cycle\'s end date: the sprint header follows within 2 seconds, without a reload', async () => {
  const s = await sprint('dates', { start: '2026-12-14', end: '2026-12-27' });
  const page = pages.member1;
  await page.goto(p(`/${key}/task/-/sprint/${s.id}`));
  const dates = page.getByRole('region', { name: 'Sprint' }).getByRole('definition').first();
  await expect(dates).toContainText('27');
  const doc = await ok(page, 'GET', `${base()}/docs/${s.cycleId}`);
  await ok(pages.member1, 'PATCH', `${base()}/docs/${s.cycleId}`, { cycle: { start: '2026-12-14', end: '2026-12-30', goal: doc.cycle?.goal } });
  await expect(dates).toContainText('30', { timeout: 2_000 });
});

test('AC-2.6.5 the sprint\'s name, dates and goal are read-only on the Task page and link to the cycle doc', async () => {
  const s = await sprint('readonly', { goal: 'Read here, edit there' });
  const page = pages.member1;
  await page.goto(p(`/${key}/task/-/sprint/${s.id}`));
  const head = page.getByRole('region', { name: 'Sprint' });
  await expect(head).toContainText('Read here, edit there');
  await expect(head.getByRole('textbox')).toHaveCount(0);
  await expect(head.getByRole('link', { name: s.title })).toHaveAttribute('href', new RegExp(`/${key}/wiki/${s.slug}$`));
});

test('AC-2.6.6 the Scope doc lists the sprint\'s stories; a move to Done shows there without a reload', async () => {
  const s = await sprint('scope');
  const st = await ok(pages.member1, 'POST', `${base()}/stories`, { title: 'Write the disk runbook', sprintId: s.id }, 201);
  const tree = (await ok(pages.member1, 'GET', `${base()}/docs/tree`)).items as { id: string; parentId?: string; slug: string; title: string }[];
  const scope = tree.find((d) => d.parentId === s.cycleId && d.title === 'Scope')!;
  const page = pages.member1;
  await page.goto(p(`/${key}/wiki/${scope.slug}`));
  const list = page.getByRole('table', { name: /^Task list: / });
  const row = list.getByRole('row').filter({ hasText: st.ref });
  await expect(row).toContainText('Write the disk runbook');
  await expect(row).toContainText('Idea');
  // owner1 owns no gate here, so every move is the Owner's own: walk it straight to Done
  for (const to of ['refining', 'ready', 'specifying', 'implementing', 'review', 'done']) {
    const who = to === 'refining' ? pages.admin1 : pages.owner1;
    const r = await call(who, 'POST', `${base()}/stories/${st.ref}/move`, { toStatus: to });
    expect([200, 202]).toContain(r.status);
  }
  await expect(row).toContainText('Done', { timeout: 5_000 });
});

test('AC-2.6.7 the sprint\'s Report tab lists Kickoff, the dailies and Review with type, date, author and link', async () => {
  const s = await sprint('report');
  await ok(pages.member1, 'POST', `${base()}/docs/${s.cycleId}/dailies`, undefined, 201);
  await ok(pages.member1, 'POST', `${base()}/docs/${s.cycleId}/dailies`, undefined, 201);
  const page = pages.member1;
  await page.goto(p(`/${key}/task/-/sprint/${s.id}/report`));
  const table = page.getByRole('table', { name: 'Reports' });
  for (const t of ['Kickoff', 'Daily 01', 'Daily 02', 'Review']) {
    const row = table.getByRole('row').filter({ has: page.getByRole('link', { name: t, exact: true }) });
    await expect(row).toHaveCount(1);
    await expect(row.getByRole('cell').nth(0)).not.toBeEmpty();
    await expect(row).toContainText(/\d/);   // its date
  }
});

test('AC-2.6.8 two docs mention a story: its drawer lists both', async () => {
  const st = await ok(pages.member1, 'POST', `${base()}/stories`, { title: 'Rotate the keys' }, 201);
  const a = await ok(pages.member1, 'POST', `${base()}/docs`, { root: 'free', title: 'Key notes', markdown: `See @[${st.ref}](story:${st.id}).\n` }, 201);
  const b = await ok(pages.member1, 'POST', `${base()}/docs`, { root: 'free', title: 'Rotation log', markdown: `Done in @[${st.ref}](story:${st.id}).\n` }, 201);
  const page = pages.member1;
  await page.goto(p(`/${key}/task/${st.ref}`));
  const docs = page.getByRole('dialog', { name: st.ref }).getByRole('region', { name: /^Mentioned in/ });
  await expect(docs.getByRole('link', { name: a.title })).toBeVisible();
  await expect(docs.getByRole('link', { name: b.title })).toBeVisible();
});

test('AC-2.6.9 admin1 cannot archive or delete a cycle whose sprint is Active', async () => {
  const s = await sprint('active');
  await startIt(s);
  expectProblem(await call(pages.admin1, 'POST', `${base()}/docs/${s.cycleId}/archive`), 409, 'cycle.sprint_active');
  expectProblem(await call(pages.admin1, 'DELETE', `${base()}/docs/${s.cycleId}`), 409, 'cycle.sprint_active');
  await ok(pages.admin1, 'POST', `${base()}/sprints/${s.id}/close`, { placements: [] });
});

test('AC-2.6.10 Start on a Draft cycle is refused naming admin1 as Gate 1 owner; after ratifying, Start works', async () => {
  const s = await sprint('draft');
  const page = pages.admin1;
  await page.goto(p(`/${key}/task/-/sprint/${s.id}`));
  const head = page.getByRole('region', { name: 'Sprint' });
  await head.getByRole('button', { name: 'Start' }).click();
  await expect(page.getByText(/Gate 1 owner, .*@admin1/)).toBeVisible();
  await expect(head).toContainText('Planned');
  await ok(page, 'POST', `${base()}/docs/${s.cycleId}/ratify`);
  await head.getByRole('button', { name: 'Start' }).click();
  await expect(head).toContainText('Active');
  await ok(page, 'POST', `${base()}/sprints/${s.id}/close`, { placements: [] });
});

test('AC-2.6.11 member1 edits a Ratified cycle whose sprint is Active: Draft again, the sprint stays Active and says so', async () => {
  const s = await sprint('changed', { goal: 'First goal' });
  await startIt(s);
  const page = pages.member1;
  await page.goto(p(`/${key}/task/-/sprint/${s.id}`));
  const head = page.getByRole('region', { name: 'Sprint' });
  await expect(head).toContainText('Active');
  await expect(head.getByRole('status')).toHaveCount(0);
  await ok(page, 'PATCH', `${base()}/docs/${s.cycleId}`, { cycle: { goal: 'Second goal' } });
  await expect(head.getByRole('status')).toContainText('Cycle doc changed since ratified');
  await expect(head).toContainText('Active');
  await expect(head).toContainText('Draft');
  const doc = await ok(page, 'GET', `${base()}/docs/${s.cycleId}`);
  expect(doc.status).toBe('draft');
  await ok(pages.admin1, 'POST', `${base()}/sprints/${s.id}/close`, { placements: [] });
});

test('AC-2.6.12 admin1 closes a sprint with 8 Done and 2 open, carrying 2 over: Review shows done 8, carried over 2, velocity', async () => {
  test.setTimeout(120_000);
  const s = await sprint('close', { start: '2026-12-14', end: '2026-12-27' });
  const next = await sprint('next', { start: '2026-12-28', end: '2027-01-10' });
  await startIt(s);
  for (let i = 0; i < 10; i++) {
    const st = await ok(pages.member1, 'POST', `${base()}/stories`, { title: `Runbook ${i + 1}`, sprintId: s.id }, 201);
    if (i >= 8) continue;
    for (const to of ['refining', 'ready', 'specifying', 'implementing', 'review', 'done']) {
      const who = to === 'refining' ? pages.admin1 : pages.owner1;
      const r = await call(who, 'POST', `${base()}/stories/${st.ref}/move`, { toStatus: to });
      expect([200, 202]).toContain(r.status);
    }
  }
  const page = pages.admin1;
  await page.goto(p(`/${key}/task/-/sprint/${s.id}`));
  await page.getByRole('region', { name: 'Sprint' }).getByRole('button', { name: 'Close' }).click();
  const dialog = page.getByRole('dialog', { name: `Close ${s.title}` });
  await expect(dialog).toContainText(next.title);
  await dialog.getByRole('button', { name: 'Close sprint' }).click();
  await expect(page.getByRole('region', { name: 'Sprint' })).toContainText('Closed');

  const tree = (await ok(page, 'GET', `${base()}/docs/tree`)).items as { id: string; parentId?: string; slug: string; title: string }[];
  const review = tree.find((d) => d.parentId === s.cycleId && d.title === 'Review')!;
  await page.goto(p(`/${key}/wiki/${review.slug}`));
  const body = page.getByRole('textbox', { name: 'Doc content' });
  await expect(body.getByRole('heading', { name: 'Sprint summary' })).toBeVisible();
  await expect(body).toContainText('Done: 8 of 10 stories');
  await expect(body).toContainText(`Carried over: 2 (2 to ${next.title})`);
  await expect(body).toContainText(/Velocity: 8 done; the plan's average is [\d.]+/);
});
