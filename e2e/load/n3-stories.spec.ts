import { execFileSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
import { call, expectProblem, newProject } from '../fixtures/api';

// AC-3.N.1 (blocking): with 20,000 stories and a 300-story sprint, the 95th percentile of every task endpoint and page
// load, the board included, is under 2 seconds. 19,700 backlog stories go straight into the stack's Postgres; the
// sprint's 300 are made through the API, so they have descriptions and activity like real ones.
// `npx --workspace e2e playwright test --config playwright.load.config.ts n3`.

const BULK = 19_700;
const SPRINT = 300;
const RUNS = 20;
// Endpoints a phase has not built yet, named by the run (`make load` sets search and export until P4); each is left out
// of the report and listed as such, never answered for.
const LATER = new Set((process.env.ROX_LOAD_LATER ?? '').split(',').filter(Boolean));

function psql(sql: string): string {
  return execFileSync('docker-compose', ['-f', '../deploy/dev/compose.yaml', '--env-file', '../deploy/dev/compose.env', 'exec', '-T', 'postgres',
    'psql', '-v', 'ON_ERROR_STOP=1', '-q', '-At', '-U', 'roxpust', '-d', 'roxpust', '-c', sql], { stdio: 'pipe' }).toString().trim();
}

const pct = (xs: number[], q: number) => { const s = [...xs].sort((a, b) => a - b); return s[Math.min(s.length - 1, Math.floor((q / 100) * s.length))]; };

async function ok(page: Page, method: string, path: string, body?: unknown, status = 200) {
  const r = await call(page, method, path, body);
  expectProblem(r, status);
  return r.body;
}

test('AC-3.N.1 with 20,000 stories and a 300-story sprint every task endpoint and page answers within 2 s at p95', async ({ page }) => {
  test.setTimeout(1_200_000);
  await page.setViewportSize({ width: 1600, height: 1200 });
  await signIn(page, 'member1');
  const key = await newProject(page, 'n');
  const base = `/v1/projects/${key}`;
  const project = psql(`select project_id from project_keys where key = '${key}' and is_current`);
  expect(project).toMatch(/^[0-9a-f-]{36}$/);
  const me = (await ok(page, 'GET', '/v1/me')).id as string;
  await ok(page, 'PUT', `${base}/gates/1`, { ownerUserId: me });

  // the chain, a ratified cycle and its Active sprint
  const pillar = await ok(page, 'POST', `${base}/docs`, { root: 'chain', title: 'Reliability' }, 201);
  const strategy = await ok(page, 'POST', `${base}/docs`, { parentId: pillar.id, title: 'Self-serve ops' }, 201);
  const tactic = await ok(page, 'POST', `${base}/docs`, { parentId: strategy.id, title: 'Runbooks' }, 201);
  const plan = await ok(page, 'POST', `${base}/docs`, { parentId: tactic.id, title: '' }, 201);
  const sprint = await ok(page, 'POST', `${base}/sprints`, { planId: plan.id, name: '261214-load', start: '2026-12-14', end: '2026-12-27' }, 201);
  await ok(page, 'POST', `${base}/docs/${sprint.cycleId}/ratify`);
  await ok(page, 'POST', `${base}/sprints/${sprint.id}/start`);

  // 19,700 in the backlog, by SQL; numbers after them come from the API
  psql(`
    insert into stories (id, project_id, number, title, status, sort_key, priority, reporter_id, created_at, updated_by, updated_at, tactic_doc_id)
    select gen_random_uuid(), '${project}', n, 'Backlog story ' || n || case when n % 7 = 0 then ' runbook' else '' end,
           (array['idea','refining','ready','specifying','implementing','review','done'])[1 + n % 7],
           lpad(n::text, 8, '0'), (array['urgent','high','medium','low'])[1 + n % 4], '${me}', now(), '${me}', now(),
           case when n % 3 = 0 then '${tactic.id}'::uuid end
    from generate_series(1, ${BULK}) n;
    update projects set story_seq = ${BULK + 1} where id = '${project}';`);
  const refs: string[] = [];
  for (let i = 0; i < SPRINT; i++) {
    const s = await ok(page, 'POST', `${base}/stories`, { title: `Sprint story ${i + 1}`, sprintId: sprint.id, description: `Step ${i + 1} of the load run.\n` }, 201);
    refs.push(s.ref);
  }
  for (let i = 0; i < 60; i++) await ok(page, 'POST', `${base}/stories/${refs[i]}/move`, { toStatus: 'refining' });   // the board has columns
  const count = psql(`select count(*) from stories where project_id = '${project}' and deleted_at is null`);
  expect(Number(count)).toBe(BULK + SPRINT);

  const one = refs[150];
  const backlogPage = (q: string) => ok(page, 'GET', `${base}/stories?sprint=none&limit=200${q}`);
  let flip = 0;
  const endpoints: Record<string, () => Promise<unknown>> = {
    'GET stories (backlog, first page)': () => backlogPage(''),
    'GET stories (backlog, filtered)': () => backlogPage('&status=ready&priority=urgent'),
    'GET stories (sprint, 300)': async () => {
      let cursor: string | undefined;
      do {
        const r = await ok(page, 'GET', `${base}/stories?sprint=${sprint.id}&limit=200${cursor ? `&cursor=${cursor}` : ''}`);
        cursor = r.nextCursor ?? undefined;
      } while (cursor);
    },
    'GET stories?q=': () => ok(page, 'GET', `${base}/stories?q=runbook&limit=20`),
    'GET stories/{story}': () => ok(page, 'GET', `${base}/stories/${one}`),
    'GET stories/{story}/activity': () => ok(page, 'GET', `${base}/stories/${one}/activity`),
    'GET stories/{story}/threads': () => ok(page, 'GET', `${base}/stories/${one}/threads`),
    'GET sprints': () => ok(page, 'GET', `${base}/sprints`),
    'GET sprints/{sprint}': () => ok(page, 'GET', `${base}/sprints/${sprint.id}`),
    'GET sprints/{sprint}/burndown': () => ok(page, 'GET', `${base}/sprints/${sprint.id}/burndown`),
    'GET sprints/{sprint}/reports': () => ok(page, 'GET', `${base}/sprints/${sprint.id}/reports`),
    'GET plans/{plan}/velocity': () => ok(page, 'GET', `${base}/plans/${plan.id}/velocity`),
    'GET approvals': () => ok(page, 'GET', `${base}/approvals`),
    'GET labels': () => ok(page, 'GET', `${base}/labels`),
    'GET filters': () => ok(page, 'GET', `${base}/filters`),
    ...(LATER.has('search') ? {} : { 'GET search': () => ok(page, 'GET', `${base}/search?q=runbook`) }),
    'POST stories': () => ok(page, 'POST', `${base}/stories`, { title: `Load ${Math.random()}` }, 201),
    'PATCH stories/{story}': () => ok(page, 'PATCH', `${base}/stories/${one}`, { priority: (flip++ % 2) ? 'high' : 'low' }),
    'POST stories/{story}/rank': () => ok(page, 'POST', `${base}/stories/${refs[(flip++ % 50) + 200]}/rank`, { after: refs[100] }),
  };
  const report: Record<string, { p50: number; p95: number }> = {};
  for (const [name, run] of Object.entries(endpoints)) {
    const ms: number[] = [];
    for (let i = 0; i < RUNS; i++) {
      const t0 = performance.now();
      await run();
      ms.push(performance.now() - t0);
    }
    report[name] = { p50: Math.round(pct(ms, 50)), p95: Math.round(pct(ms, 95)) };
    console.log(name, report[name]);
  }
  const csv = [] as number[];
  for (let i = 0; i < (LATER.has('export') ? 0 : 5); i++) {
    const t0 = performance.now();
    const r = await page.request.get(p(`/api${base}/stories/export.csv`));
    expect(r.status()).toBe(200);
    csv.push(performance.now() - t0);
  }
  if (csv.length) report['GET stories/export.csv (20,000 rows)'] = { p50: Math.round(pct(csv, 50)), p95: Math.round(pct(csv, 95)) };
  if (LATER.size) console.log('not built yet, left out:', [...LATER].join(', '));

  const pageLoad = async (name: string, url: string, ready: (pg: Page) => Promise<void>, runs = 10) => {
    const loads: number[] = [];
    for (let i = 0; i < runs; i++) {
      const t0 = performance.now();
      await page.goto(p(url));
      await ready(page);
      loads.push(performance.now() - t0);
    }
    report[name] = { p50: Math.round(pct(loads, 50)), p95: Math.round(pct(loads, 95)) };
    console.log(name, report[name]);
  };
  await pageLoad('page: board (300 cards)', `/${key}/task/-/sprint/${sprint.id}`,
    (pg) => expect(pg.locator(`article[data-ref="${refs[SPRINT - 1]}"]`)).toBeAttached({ timeout: 30_000 }));
  await pageLoad('page: sprint list (300 rows)', `/${key}/task/-/sprint/${sprint.id}/list`,
    (pg) => expect(pg.locator(`tr[data-ref="${refs[SPRINT - 1]}"]`)).toBeAttached({ timeout: 30_000 }));
  await pageLoad('page: story drawer', `/${key}/task/${one}`,
    (pg) => expect(pg.getByRole('dialog', { name: one }).getByRole('region', { name: 'Description' })).toContainText('load run', { timeout: 30_000 }));
  await pageLoad('page: backlog (19,700)', `/${key}/task/-/backlog`,
    (pg) => expect(pg.locator('tr[data-ref]').first()).toBeVisible({ timeout: 60_000 }), 5);

  console.log(JSON.stringify({ stories: BULK + SPRINT, sprint: SPRINT, runs: RUNS, report }, null, 2));
  writeFileSync('report/n3.json', JSON.stringify({ stories: BULK + SPRINT, sprint: SPRINT, report }, null, 2));
  for (const [name, r] of Object.entries(report)) expect.soft(r.p95, `${name} p95`).toBeLessThan(2_000);
});
