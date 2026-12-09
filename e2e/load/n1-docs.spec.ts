import { execFileSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
import { call, expectProblem, newProject, runJob, timeToken } from '../fixtures/api';

// AC-2.N.1 (blocking): with 10,000 docs, the 95th percentile of every wiki endpoint and a doc's page load is under
// 2 seconds. The docs are inserted straight into the stack's Postgres (100 roots of 99 children, each with a body), so
// the run takes a minute, not an hour. `npx --workspace e2e playwright test --config playwright.load.config.ts n1`.

const ROOTS = 100;
const KIDS = 99;
const RUNS = 20;

function psql(sql: string): string {
  return execFileSync('docker-compose', ['-f', '../deploy/compose.yaml', '--env-file', '../deploy/compose.env', 'exec', '-T', 'postgres',
    'psql', '-v', 'ON_ERROR_STOP=1', '-q', '-At', '-U', 'roxpust', '-d', 'roxpust', '-c', sql], { stdio: 'pipe' }).toString().trim();
}

const pct = (xs: number[], q: number) => { const s = [...xs].sort((a, b) => a - b); return s[Math.min(s.length - 1, Math.floor((q / 100) * s.length))]; };

test('AC-2.N.1 with 10,000 docs every wiki endpoint and a doc page load answer within 2 s at p95', async ({ page }) => {
  test.setTimeout(600_000);
  await signIn(page, 'member1');
  const key = await newProject(page, 'n');
  const project = psql(`select project_id from project_keys where key = '${key}' and is_current`);
  expect(project).toMatch(/^[0-9a-f-]{36}$/);
  const me = (await call(page, 'GET', '/v1/me')).body.id as string;
  psql(`
    insert into docs (id, project_id, area, parent_id, type, title, sort_key, created_by, created_at, updated_by, updated_at)
    select gen_random_uuid(), '${project}', 'free', null, 'free', 'Root ' || r, lpad(r::text, 4, '0'), '${me}', now(), '${me}', now()
    from generate_series(1, ${ROOTS}) r;
    insert into docs (id, project_id, area, parent_id, type, title, sort_key, created_by, created_at, updated_by, updated_at)
    select gen_random_uuid(), '${project}', 'free', root.id, 'free', root.title || '.' || k, lpad(k::text, 4, '0'), '${me}', now(), '${me}', now()
    from docs root cross join generate_series(1, ${KIDS}) k where root.project_id = '${project}' and root.parent_id is null;
    insert into doc_slugs (project_id, slug, doc_id, is_current)
    select project_id, regexp_replace(lower(title), '[^a-z0-9]+', '-', 'g') || '-' || left(id::text, 8), id, true from docs where project_id = '${project}';`);
  const tree = await call(page, 'GET', `/v1/projects/${key}/docs/tree`);
  expectProblem(tree, 200);
  expect(tree.body.items.length).toBe(ROOTS * (KIDS + 1));
  // a few docs with bodies, versions and threads, through the API
  const sample: { id: string; slug: string }[] = [];
  for (let i = 0; i < 5; i++) {
    const d = await call(page, 'POST', `/v1/projects/${key}/docs`, { root: 'free', title: `Body ${i}`, markdown: '# Heading\n\nSome text.\n\n- a\n- b\n' });
    expectProblem(d, 201);
    expectProblem(await call(page, 'POST', `/v1/projects/${key}/docs/${d.body.id}/versions`, { name: 'v1' }), 201);
    expectProblem(await call(page, 'POST', `/v1/projects/${key}/docs/${d.body.id}/threads`, { body: 'a note' }), 201);
    sample.push(d.body);
  }
  const deep = tree.body.items[tree.body.items.length - 1] as { id: string; slug: string };

  const endpoints: Record<string, () => Promise<number>> = {
    'GET docs/tree': () => call(page, 'GET', `/v1/projects/${key}/docs/tree`).then((r) => r.status),
    'GET docs/recent': () => call(page, 'GET', `/v1/projects/${key}/docs/recent`).then((r) => r.status),
    'GET docs/archived': () => call(page, 'GET', `/v1/projects/${key}/docs/archived`).then((r) => r.status),
    'GET docs/{doc} by id': () => call(page, 'GET', `/v1/projects/${key}/docs/${deep.id}`).then((r) => r.status),
    'GET docs/{doc} by slug': () => call(page, 'GET', `/v1/projects/${key}/docs/${deep.slug}`).then((r) => r.status),
    'GET docs/{doc} markdown': () => page.request.get(p(`/api/v1/projects/${key}/docs/${sample[0].id}`), { headers: { Accept: 'text/markdown' } }).then((r) => r.status()),
    'GET docs/{doc}/versions': () => call(page, 'GET', `/v1/projects/${key}/docs/${sample[1].id}/versions`).then((r) => r.status),
    'GET docs/{doc}/threads': () => call(page, 'GET', `/v1/projects/${key}/docs/${sample[2].id}/threads`).then((r) => r.status),
    'GET docs/{doc}/activity': () => call(page, 'GET', `/v1/projects/${key}/docs/${sample[3].id}/activity`).then((r) => r.status),
    'POST docs (create)': () => call(page, 'POST', `/v1/projects/${key}/docs`, { parentId: deep.id, title: `New ${Math.random()}` }).then((r) => r.status),
  };
  const report: Record<string, { p50: number; p95: number }> = {};
  for (const [name, run] of Object.entries(endpoints)) {
    const ms: number[] = [];
    for (let i = 0; i < RUNS; i++) {
      const t0 = performance.now();
      const status = await run();
      ms.push(performance.now() - t0);
      expect(status, name).toBeLessThan(300);
    }
    report[name] = { p50: Math.round(pct(ms, 50)), p95: Math.round(pct(ms, 95)) };
  }
  // AC-2.N.6 (reported) and AC-2.N.1 for search: 100 searches over the 10,000 docs, indexed by the reindex job (the
  // SQL rows made no events, so the live indexer never saw them)
  const token = await timeToken(page);
  await runJob(page, token, 'search-reindex');
  await expect.poll(async () => (await call(page, 'GET', `/v1/projects/${key}/search?q=${encodeURIComponent('Root 42.7')}`)).body.items?.length ?? 0,
    { timeout: 120_000 }).toBeGreaterThan(0);
  const searches: number[] = [];
  for (let i = 0; i < 100; i++) {
    const q = i % 4 === 0 ? `Root ${1 + (i % ROOTS)}` : i % 4 === 1 ? `${1 + (i % ROOTS)}.${1 + (i % KIDS)}` : i % 4 === 2 ? 'heading text' : 'Body';
    const t0 = performance.now();
    const r = await call(page, 'GET', `/v1/projects/${key}/search?q=${encodeURIComponent(q)}`);
    searches.push(performance.now() - t0);
    expect(r.status, q).toBe(200);
  }
  report['GET search (100 queries)'] = { p50: Math.round(pct(searches, 50)), p95: Math.round(pct(searches, 95)) };
  console.log('AC-2.N.6 search p95', report['GET search (100 queries)'].p95, 'ms against the 500 ms target of FR-2.7.4');

  // a doc page, from navigation to Saved
  const loads: number[] = [];
  for (let i = 0; i < 10; i++) {
    const t0 = performance.now();
    await page.goto(p(`/${key}/wiki/${sample[i % sample.length].slug}`));
    await expect(page.locator('[role="status"]', { hasText: /^Saved$/ })).toBeVisible();
    loads.push(performance.now() - t0);
  }
  report['page: doc to Saved'] = { p50: Math.round(pct(loads, 50)), p95: Math.round(pct(loads, 95)) };
  console.log(JSON.stringify({ docs: ROOTS * (KIDS + 1), runs: RUNS, report }, null, 2));
  writeFileSync('report/n1.json', JSON.stringify({ docs: ROOTS * (KIDS + 1), report }, null, 2));
  for (const [name, r] of Object.entries(report)) expect(r.p95, `${name} p95`).toBeLessThan(2_000);
});
