import { expect, test, type Page } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
import { advance, bearer, call, expectProblem, resetClock, timeToken, unique } from '../fixtures/api';
import { SPRINT } from '../fixtures/task';

// AC-3.5 reports. Cycle 14 was closed by ac-3.4 (8 done, 2 carried, 1 returned). AC-3.5.3 runs in ac-3.4, before
// that close; AC-3.5.5 and AC-3.5.8 are API rows (ReportIT); AC-3.5.1 and 3.5.2 move the clock, so they run in ops
// mode (tools/ops-checks.sh).

const mode = process.env.ROX_E2E_CONFIG ?? '';
const RUNBOOKS = '40000000-0000-4000-8000-000000000003';

async function report(page: Page, user: string, sprint: string) {
  await page.setViewportSize({ width: 1440, height: 1200 });
  await signIn(page, user, `/alpha/task/-/sprint/${sprint}/report`);
  await expect(page.getByRole('region', { name: /^Burndown/ })).toBeVisible();
}

test('AC-3.5.4 Cycle 14\'s Report tab lists Kickoff, Daily 01, Daily 02 and Review with type, date, author and link', async ({ page }) => {
  await report(page, 'member1', SPRINT.cycle14);
  const rows = page.getByRole('table', { name: 'Reports' }).locator('tbody tr');
  await expect(rows).toHaveCount(4);
  await expect(rows.locator('td:nth-child(1)')).toHaveText(['Kickoff', 'Daily', 'Daily', 'Review']);
  await expect(rows.locator('td:nth-child(2)')).toHaveText(['Kickoff', 'Daily 01', 'Daily 02', 'Review']);
  for (const r of await rows.all()) {
    await expect(r.locator('td:nth-child(3)')).not.toBeEmpty();
    await expect(r.locator('td:nth-child(4)')).not.toHaveText('—');
  }
  await rows.nth(1).getByRole('link', { name: 'Daily 01' }).click();
  await expect(page).toHaveURL(/\/alpha\/wiki\/daily-01/);
});

test('AC-3.5.6 hovering a burndown point shows its date and open count; the table view lists the same values per day', async ({ page }) => {
  await report(page, 'member1', SPRINT.cycle14);
  const api = (await call(page, 'GET', `/v1/projects/alpha/sprints/${SPRINT.cycle14}/burndown`)).body as { points: { day: string; open: number }[] };
  expect(api.points.length).toBeGreaterThan(1);
  const chart = page.getByRole('region', { name: /^Burndown/ });
  const points = chart.locator('circle[data-day]');
  await expect(points).toHaveCount(api.points.length);
  await points.nth(1).hover();
  const tip = chart.getByRole('tooltip');
  await expect(tip).toContainText(`${api.points[1].open} open`);
  const label = await points.nth(1).getAttribute('aria-label');
  expect(label).toMatch(new RegExp(`: ${api.points[1].open} open$`));
  await expect(tip).toContainText(label!.split(':')[0]);
  await chart.getByRole('button', { name: 'Table view' }).click();
  const rows = chart.getByRole('table', { name: 'Burndown' }).locator('tbody tr');
  await expect(rows).toHaveCount(api.points.length + 1);   // the start, then one row per day
  for (let i = 0; i < api.points.length; i++) await expect(rows.nth(i + 1).locator('td').nth(1)).toHaveText(String(api.points[i].open));
});

test('AC-3.5.7 closed Cycle 14\'s summary: done 8, carried 2, returned 1, and the average days from Ready to Done', async ({ page }) => {
  await report(page, 'member1', SPRINT.cycle14);
  const sum = page.locator('dl[aria-label="Summary"]');
  await expect(sum).toContainText('Done8');
  await expect(sum).toContainText('Carried over2');
  await expect(sum).toContainText('Returned1');
  await expect(sum).toContainText(/Ready to Done\d+(\.\d)? days on average/);
  await expect(page.getByRole('region', { name: /^Burndown/ })).toContainText('as it stood at close');
});

// ---- ops mode (tools/ops-checks.sh): the clock moves a day at a time

test('AC-3.5.1 AC-3.5.2 the burndown falls one story a day along the ideal line; two added on day 3 show as "+2 added"', async ({ browser }) => {
  test.skip(mode !== 'jobs', 'run by tools/ops-checks.sh');
  test.setTimeout(180_000);
  const pages: Record<string, Page> = {};
  const tokens: Record<string, string> = {};
  for (const u of ['owner1', 'admin1', 'member1']) {
    pages[u] = await (await browser.newContext()).newPage();
    await signIn(pages[u], u);
    tokens[u] = await timeToken(pages[u]);
  }
  const as = (u: string, method: string, path: string, body?: unknown) => bearer(pages[u], tokens[u], method, path, body);
  const owners: Record<string, string> = { refining: 'admin1', ready: 'owner1', specifying: 'admin1', implementing: 'member1', review: 'member1', done: 'owner1' };
  const walk = async (ref: string, to: string[]) => { for (const st of to) expectProblem(await as(owners[st], 'POST', `/v1/projects/alpha/stories/${ref}/move`, { toStatus: st }), 200); };
  const toReview = ['refining', 'ready', 'specifying', 'implementing', 'review'];
  const story = async (sprint: string) => {
    const r = await as('member1', 'POST', '/v1/projects/alpha/stories', { title: unique('Burn '), sprintId: sprint });
    expectProblem(r, 201);
    await walk(r.body.ref, toReview);
    return r.body.ref as string;
  };
  const today = new Date(Date.now() + 7 * 3_600_000).toISOString().slice(0, 10);   // the project's day (Asia/Ho_Chi_Minh)
  const end = new Date(Date.parse(`${today}T00:00:00Z`) + 9 * 86_400_000).toISOString().slice(0, 10);
  try {
    // a plan of its own, so Plan 4's velocity stays as seeded
    const plan = await as('member1', 'POST', '/v1/projects/alpha/docs', { parentId: RUNBOOKS, title: unique('Burndown ') });
    expectProblem(plan, 201);
    const sprints: string[] = [];
    for (const name of ['one-a-day', 'two-added']) {
      const c = await as('member1', 'POST', '/v1/projects/alpha/docs', { parentId: plan.body.id, title: `${today.slice(2).replaceAll('-', '')}-${name}`, cycle: { start: today, end } });
      expectProblem(c, 201);
      expectProblem(await as('admin1', 'POST', `/v1/projects/alpha/docs/${c.body.id}/ratify`), 200);
      sprints.push((await as('member1', 'GET', '/v1/projects/alpha/sprints')).body.items.find((x: { cycleId: string }) => x.cycleId === c.body.id).id);
    }
    const refs = await Promise.all(sprints.map(async (sp) => { const out: string[] = []; for (let i = 0; i < 10; i++) out.push(await story(sp)); return out; }));
    for (const sp of sprints) expectProblem(await as('admin1', 'POST', `/v1/projects/alpha/sprints/${sp}/start`), 200);
    const extra: string[] = [];
    for (let day = 0; day < 10; day++) {
      if (day > 0) await advance(pages.admin1, tokens.admin1, 'P1D');
      for (const r of refs) await walk(r[day], ['done']);
      if (day === 2) { extra.push(await story(sprints[1])); extra.push(await story(sprints[1])); }
      if (day === 8) await walk(extra[0], ['done']);
      if (day === 9) await walk(extra[1], ['done']);
    }
    const page = await (await browser.newContext()).newPage();   // a new session: the old ones ended as the clock moved
    await report(page, 'member1', sprints[0]);
    const chart = page.getByRole('region', { name: /^Burndown/ });
    await expect(chart.locator('circle[data-day]')).toHaveCount(10);
    await chart.getByRole('button', { name: 'Table view' }).click();
    const opens = () => chart.getByRole('table', { name: 'Burndown' }).locator('tbody tr td:nth-child(2)').allTextContents();
    expect(await opens()).toEqual(['10', '9', '8', '7', '6', '5', '4', '3', '2', '1', '0']);
    await page.goto(p(`/alpha/task/-/sprint/${sprints[1]}/report`));
    await expect(chart.getByText('+2 added')).toBeVisible();
    await chart.getByRole('button', { name: 'Table view' }).click();
    expect(await opens()).toEqual(['10', '9', '8', '9', '8', '7', '6', '5', '4', '2', '0']);
    await page.context().close();
  } finally {
    await resetClock(pages.admin1, tokens.admin1);
    for (const pg of Object.values(pages)) await pg.context().close();
  }
});
