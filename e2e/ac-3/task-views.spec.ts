import { expect, test, type Page } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
import { call, expectProblem, newProject } from '../fixtures/api';

// The Task page redesign (design canvas, 2026-12-08): Overview is the first tab and the default; the calendar has
// views from a week to a year, an agenda and saved custom views; dragging a bar's edge changes its sprint's dates.

async function ok(page: Page, method: string, path: string, body?: unknown, status = 200) {
  const r = await call(page, method, path, body);
  expectProblem(r, status);
  return r.body;
}

test('/alpha/task opens Overview: the tabs, active sprints, Waiting, Up next, backlog counts and recent activity', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 1000 });
  await signIn(page, 'owner1', '/alpha/task');
  const nav = page.getByRole('navigation', { name: 'Task views' });
  await expect(nav.getByRole('link').first()).toHaveText('Overview');
  const names = await nav.getByRole('link').allInnerTexts();
  expect(names.slice(0, 4).map((n) => n.replace(/\d+$/, '').trim())).toEqual(['Overview', 'Backlog', 'Calendar', 'Waiting']);
  await expect(nav.getByRole('link', { name: 'Overview' })).toHaveAttribute('aria-current', 'page');

  const sprints = (await ok(page, 'GET', '/v1/projects/alpha/sprints')).items as { title: string; state: string }[];
  for (const sp of sprints.filter((x) => x.state === 'active')) {
    await expect(page.getByRole('region', { name: 'Active sprints' }).getByRole('link', { name: new RegExp(`^${sp.title}`) })).toBeVisible();
  }
  // sprint tabs: Active and Planned, not Closed
  for (const sp of sprints) {
    const tab = nav.getByRole('link').filter({ hasText: new RegExp(`^${sp.title.split(':')[0]}$`) });
    await expect(tab).toHaveCount(sp.state === 'closed' ? 0 : 1);
  }

  const backlog = await ok(page, 'GET', '/v1/projects/alpha/stories/summary?sprint=none');
  const card = page.getByRole('region', { name: 'Backlog' });
  await expect(card).toContainText(`${backlog.total}stories`);
  await expect(card).toContainText(`${backlog.byStatus.ready}Ready`);

  const feed = await ok(page, 'GET', '/v1/projects/alpha/activity?limit=10');
  const first = page.getByRole('list', { name: 'Recent activity' }).getByRole('listitem').first();
  await expect(first).toContainText(feed.items[0].story.ref);

  await page.getByRole('region', { name: 'Waiting on you' }).getByRole('link', { name: 'Open Waiting →' }).click();
  await expect(page).toHaveURL(/\/alpha\/task\/-\/waiting$/);
  await nav.getByRole('link', { name: 'Backlog' }).click();
  await expect(page.getByRole('table', { name: 'Backlog' })).toBeVisible();
});

/** A project with a plan and one Planned sprint, Dec 14 to Dec 27 2026, made by `page`'s user (its owner). */
async function planned(page: Page) {
  const key = await newProject(page, 'c');
  const base = `/v1/projects/${key}`;
  const me = (await ok(page, 'GET', '/v1/me')).id;
  await ok(page, 'PUT', `${base}/gates/1`, { ownerUserId: me });
  const pillar = await ok(page, 'POST', `${base}/docs`, { root: 'chain', title: 'Reliability' }, 201);
  const strategy = await ok(page, 'POST', `${base}/docs`, { parentId: pillar.id, title: 'Ops' }, 201);
  const tactic = await ok(page, 'POST', `${base}/docs`, { parentId: strategy.id, title: 'Runbooks' }, 201);
  const plan = await ok(page, 'POST', `${base}/docs`, { parentId: tactic.id, title: '' }, 201);
  const sprint = await ok(page, 'POST', `${base}/sprints`, { planId: plan.id, name: '261214-drag', start: '2026-12-14', end: '2026-12-27' }, 201);
  return { key, base, sprint };
}

test('the calendar has Week to Year and Agenda views, a custom range in the address, and a saved view', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 1000 });
  await signIn(page, 'owner1');
  const { key, sprint } = await planned(page);
  await page.goto(p(`/${key}/task/-/calendar?at=2026-12-08`));
  const views = page.getByRole('group', { name: 'View' });
  const bar = () => page.getByRole('list', { name: /^Sprints in / }).getByRole('listitem').filter({ hasText: sprint.title }).getByRole('link');
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(/December 2026/);
  await expect(bar()).toBeVisible();

  await views.getByRole('button', { name: 'Week', exact: true }).click();
  await expect(page.getByRole('heading', { level: 1 })).toContainText('Dec 7');
  await expect(bar()).toHaveCount(0);   // Dec 7 to 13: the sprint starts on the 14th
  await page.getByRole('button', { name: 'Later' }).click();
  await expect(bar()).toBeVisible();

  await views.getByRole('button', { name: 'Year' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('2026');
  await expect(bar()).toBeVisible();

  await views.getByRole('button', { name: 'Agenda' }).click();
  const agenda = page.getByRole('list', { name: /^Agenda for / });
  await expect(agenda.getByRole('listitem')).toHaveCount(2);
  await expect(agenda.getByRole('listitem').first()).toContainText('starts · Kickoff');
  await expect(agenda.getByRole('listitem').last()).toContainText('ends · Review');

  await page.goto(p(`/${key}/task/-/calendar?view=custom&from=2026-12-01&to=2027-02-28`));
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(/Dec 1 – Feb 28, 2027/);
  const form = page.getByRole('form', { name: 'Custom view' });
  await form.getByLabel('Name').fill('Winter');
  await form.getByRole('button', { name: 'Save view' }).click();
  await page.goto(p(`/${key}/task/-/calendar`));
  await page.getByRole('button', { name: 'Winter', exact: true }).click();
  await expect(page).toHaveURL(/view=custom&from=2026-12-01&to=2027-02-28/);
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(/Dec 1 – Feb 28, 2027/);
});

test('dragging a bar\'s end edge, or moving its start with the keyboard, changes the sprint\'s dates in its cycle doc', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 1000 });
  await signIn(page, 'owner1');
  const { key, base, sprint } = await planned(page);
  await page.goto(p(`/${key}/task/-/calendar?view=month&at=2026-12-01`));
  const item = page.getByRole('list', { name: /^Sprints in / }).getByRole('listitem').filter({ hasText: sprint.title });
  await expect(item.getByRole('link')).toBeVisible();

  // the end edge: three days later
  const end = item.getByRole('button', { name: /^End of / });
  await item.hover();
  const box = (await end.boundingBox())!;
  const lane = (await item.locator('xpath=..').boundingBox())!;
  const perDay = lane.width / 31;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2 + perDay * 1.5, box.y + box.height / 2, { steps: 4 });
  await page.mouse.move(box.x + box.width / 2 + perDay * 3, box.y + box.height / 2, { steps: 4 });
  await page.mouse.up();
  await expect.poll(async () => (await ok(page, 'GET', `${base}/sprints/${sprint.id}`)).end).toBe('2026-12-30');

  // the start edge with the keyboard: two days later, then Enter
  const start = item.getByRole('button', { name: /^Start of / });
  await start.focus();
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('Enter');
  await expect.poll(async () => (await ok(page, 'GET', `${base}/sprints/${sprint.id}`)).start).toBe('2026-12-16');
  const cycle = await ok(page, 'GET', `${base}/docs/${sprint.cycleId}`);
  expect(cycle.cycle).toMatchObject({ start: '2026-12-16', end: '2026-12-30' });
});
