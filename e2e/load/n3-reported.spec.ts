import { writeFileSync } from 'node:fs';
import { expect, test, type Browser, type Page } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
import { call, expectProblem, newProject } from '../fixtures/api';

// AC-3.N.4 and AC-3.N.5, run and reported (not blocking). Each runs in a project of its own, so alpha's boards stay as
// the AC-3 specs expect. N.5 here is the keyboard-only pass and a name check on every control; an automated WCAG
// rule engine (axe-core) is not installed in this repo.

const pct = (xs: number[], q: number) => { const s = [...xs].sort((a, b) => a - b); return s[Math.min(s.length - 1, Math.floor((q / 100) * s.length))]; };

async function as(browser: Browser, user: string) {
  const page = await (await browser.newContext()).newPage();
  await page.setViewportSize({ width: 1600, height: 1200 });
  await signIn(page, user, '/');
  return page;
}

async function ok(page: Page, method: string, path: string, body?: unknown, status = 200) {
  const r = await call(page, method, path, body);
  expectProblem(r, status);
  return r.body;
}

/** A project with an Active sprint of `n` stories, owned by `owner`'s page; `member` is added as a member. */
async function board(owner: Page, n: number, member?: string) {
  const key = await newProject(owner, 'r');
  const base = `/v1/projects/${key}`;
  if (member) await ok(owner, 'POST', `${base}/members`, { handle: member, role: 'member' }, 201);
  const me = (await ok(owner, 'GET', '/v1/me')).id;
  await ok(owner, 'PUT', `${base}/gates/1`, { ownerUserId: me });
  const pillar = await ok(owner, 'POST', `${base}/docs`, { root: 'chain', title: 'Reliability' }, 201);
  const strategy = await ok(owner, 'POST', `${base}/docs`, { parentId: pillar.id, title: 'Ops' }, 201);
  const tactic = await ok(owner, 'POST', `${base}/docs`, { parentId: strategy.id, title: 'Runbooks' }, 201);
  const plan = await ok(owner, 'POST', `${base}/docs`, { parentId: tactic.id, title: '' }, 201);
  const sprint = await ok(owner, 'POST', `${base}/sprints`, { planId: plan.id, name: '261214-live' }, 201);
  await ok(owner, 'POST', `${base}/docs/${sprint.cycleId}/ratify`);
  await ok(owner, 'POST', `${base}/sprints/${sprint.id}/start`);
  const refs: string[] = [];
  for (let i = 0; i < n; i++) refs.push((await ok(owner, 'POST', `${base}/stories`, { title: `Card ${i + 1}`, sprintId: sprint.id }, 201)).ref);
  return { key, base, sprint, refs };
}

test('AC-3.N.4 one user moves 20 cards: each shows on the other board within 2 s (reported)', async ({ browser }) => {
  test.setTimeout(180_000);
  const owner = await as(browser, 'owner1');
  const watcher = await as(browser, 'member1');
  const b = await board(owner, 20, 'member1');
  await watcher.goto(p(`/${b.key}/task/-/sprint/${b.sprint.id}`));
  const refining = watcher.getByRole('region', { name: 'Board' }).getByRole('list', { name: /^Refining, / });
  await expect(watcher.locator(`article[data-ref="${b.refs[19]}"]`)).toBeVisible();
  const ms: number[] = [];
  for (const ref of b.refs) {
    const r = await call(owner, 'POST', `${b.base}/stories/${ref}/move`, { toStatus: 'refining' });
    expectProblem(r, 200);
    const t0 = performance.now();
    await expect(refining.locator(`article[data-ref="${ref}"]`)).toBeVisible({ timeout: 10_000 });
    ms.push(performance.now() - t0);
  }
  const report = { moves: ms.length, p50: Math.round(pct(ms, 50)), p95: Math.round(pct(ms, 95)), max: Math.round(Math.max(...ms)), over2s: ms.filter((x) => x > 2_000).length };
  console.log('AC-3.N.4', JSON.stringify(report));
  writeFileSync('report/n3-live.json', JSON.stringify(report, null, 2));
  expect.soft(report.over2s, 'moves seen after 2 s').toBe(0);
  await owner.context().close();
  await watcher.context().close();
});

/** Controls with no accessible name, and statuses shown by colour alone, on the page as it stands. */
async function unnamed(page: Page) {
  return page.evaluate(() => {
    const out: string[] = [];
    const sel = 'button, a[href], input:not([type=hidden]), select, textarea, [role=button], [role=link], [role=checkbox], [role=tab], [role=menuitem], [tabindex="0"]';
    for (const el of Array.from(document.querySelectorAll<HTMLElement>(sel))) {
      if (el.closest('[aria-hidden="true"]') || el.offsetParent === null) continue;
      const labelled = el.getAttribute('aria-label') || el.getAttribute('aria-labelledby') || el.getAttribute('title')
        || (el as HTMLInputElement).labels?.length || (el.textContent ?? '').trim();
      if (!labelled) out.push(el.outerHTML.slice(0, 120));
    }
    return out;
  });
}

test('AC-3.N.5 board, list and drawer: every control is named, statuses are words, and a keyboard-only pass works (reported)', async ({ browser }) => {
  test.setTimeout(180_000);
  const owner = await as(browser, 'owner1');
  const b = await board(owner, 6);
  await ok(owner, 'POST', `${b.base}/stories/${b.refs[0]}/move`, { toStatus: 'refining' });
  const findings: Record<string, string[]> = {};

  // board
  await owner.goto(p(`/${b.key}/task/-/sprint/${b.sprint.id}`));
  await expect(owner.locator(`article[data-ref="${b.refs[5]}"]`)).toBeVisible();
  findings.board = await unnamed(owner);
  for (const col of await owner.getByRole('region', { name: 'Board' }).getByRole('list').all()) {
    expect(await col.getAttribute('aria-label')).toMatch(/^[A-Z][a-z]+, \d+$/);   // a status word, not a colour
  }

  // keyboard only: Tab to a card's link, Enter opens the drawer, focus stays in it, Esc returns to the card
  await owner.locator('body').focus();
  let reached = false;
  for (let i = 0; i < 80 && !reached; i++) {
    await owner.keyboard.press('Tab');
    reached = await owner.evaluate((ref) => !!document.activeElement?.closest(`article[data-ref="${ref}"]`) && document.activeElement?.tagName === 'A', b.refs[0]);
  }
  expect(reached, 'a card link is reached with Tab').toBe(true);
  await owner.keyboard.press('Enter');
  const drawer = owner.getByRole('dialog', { name: b.refs[0] });
  await expect(drawer).toBeVisible();
  // Tab through the drawer; the description editor keeps Tab for indenting, and Esc then Tab leaves it (WCAG 2.1.2)
  const inEditor = () => owner.evaluate(() => !!document.activeElement?.closest('[role="textbox"][aria-multiline="true"]'));
  let released = false;
  for (let i = 0; i < 40; i++) {
    await owner.keyboard.press('Tab');
    if (await inEditor()) {
      await owner.keyboard.press('Escape');
      await expect(drawer).toBeVisible();   // the first Esc only releases Tab
      await owner.keyboard.press('Tab');
      released = !(await inEditor());
      if (!released) (findings.keyboard ??= []).push('Esc then Tab does not leave the description editor');
      break;
    }
    const inside = await owner.evaluate(() => !!document.activeElement?.closest('[role="dialog"]'));
    if (!inside) { (findings.keyboard ??= []).push(`focus left the drawer after ${i + 1} Tabs`); break; }
  }
  if (!released) (findings.keyboard ??= []).push('the description editor was not reached by Tab');
  findings.drawer = await unnamed(owner);
  await expect(drawer.getByText('Refining').first()).toBeVisible();   // status as a word
  await owner.keyboard.press('Escape');
  await expect(drawer).toHaveCount(0);
  const focusedCard = () => owner.evaluate(() => document.activeElement?.closest('article')?.getAttribute('data-ref') ?? null);
  await expect.poll(focusedCard, { timeout: 3_000 }).toBe(b.refs[0]).catch(() => undefined);   // focus comes back after the drawer is gone
  const back = await focusedCard();
  if (back !== b.refs[0]) (findings.keyboard ??= []).push(`after Esc focus is on ${back ?? 'nothing'}, not the card`);

  // list
  await owner.goto(p(`/${b.key}/task/-/sprint/${b.sprint.id}/list`));
  await expect(owner.locator(`tr[data-ref="${b.refs[5]}"]`)).toBeVisible();
  findings.list = await unnamed(owner);
  await expect(owner.locator(`tr[data-ref="${b.refs[0]}"]`)).toContainText('Refining');

  console.log('AC-3.N.5', JSON.stringify(findings, null, 2));
  writeFileSync('report/n3-a11y.json', JSON.stringify(findings, null, 2));
  for (const [where, list] of Object.entries(findings)) expect.soft(list, where).toEqual([]);
  await owner.context().close();
});
