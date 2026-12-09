import { expect, test } from '@playwright/test';
import { createKcUser, p, signIn, signInWith } from '../fixtures/accounts';
import { advance, bearer, call, expectProblem, resetClock, timeToken, unique } from '../fixtures/api';

// AC-1.N.1 (sessions) and AC-1.N.5 (switcher speed). AC-1.N.3 (audit coverage) reads the database: tools/ops-checks.sh.

test('AC-1.N.1 a session ends after 12 hours idle', async ({ page }) => {
  await signIn(page, 'member1');
  const clock = await timeToken(page);
  try {
    expectProblem(await call(page, 'GET', '/v1/me'), 200);
    await advance(page, clock, 'PT12H1M');
    expectProblem(await call(page, 'GET', '/v1/me'), 401, 'auth.required');
  } finally {
    await resetClock(page, clock);
  }
});

test('AC-1.N.1 a session ends after 7 days even while active', async ({ page }) => {
  await signIn(page, 'member1');
  const clock = await timeToken(page);
  try {
    // a call every 11 hours keeps it from going idle; it still ends once 7 days have passed
    let alive = 0;
    for (let h = 11; h <= 7 * 24 + 11; h += 11) {
      await advance(page, clock, 'PT11H');
      const r = await call(page, 'GET', '/v1/me');
      if (r.status !== 200) break;
      alive = h;
    }
    expect(alive).toBeGreaterThanOrEqual(6 * 24);
    expect(alive).toBeLessThanOrEqual(7 * 24);
    expectProblem(await call(page, 'GET', '/v1/me'), 401, 'auth.required');
  } finally {
    await resetClock(page, clock);
  }
});

test('AC-1.N.5 a user in 200 projects opens the switcher 20 times: p95 under 2 s (target 300 ms)', async ({ page }) => {
  test.setTimeout(240_000);
  const u = await createKcUser('test', unique('perf'), `${unique('perf')}@example.test`);
  await signInWith(page, u.username, u.password);
  const token = await timeToken(page);
  const keys: string[] = [];
  for (let i = 0; i < 200; i++) {
    const key = `perf-${i.toString().padStart(3, '0')}-${unique('')}`.slice(0, 32);
    expectProblem(await bearer(page, token, 'POST', '/v1/projects', { name: `Perf ${i}`, key }), 201);
    keys.push(key);
  }

  const times: number[] = [];
  for (let i = 0; i < 20; i++) {
    // a fresh load each time, so the list is fetched, not served from the page's cache
    await page.goto(p(`/${keys[i]}/wiki`));
    const trigger = page.getByRole('button', { name: new RegExp(`^Switch project, current: Perf ${i}$`) });
    await trigger.waitFor();
    const start = Date.now();
    await trigger.click();
    await expect(page.getByRole('listbox', { name: 'Projects', exact: true }).getByRole('option')).toHaveCount(200);
    times.push(Date.now() - start);
  }
  times.sort((a, b) => a - b);
  const p95 = times[Math.ceil(times.length * 0.95) - 1];
  test.info().annotations.push({ type: 'switcher p95 ms', description: String(p95) }, { type: 'switcher median ms', description: String(times[10]) });
  expect(p95).toBeLessThan(2000);
  expect.soft(p95, 'FR-1.4 target: 300 ms').toBeLessThan(300);

  // the list itself is one query
  const t0 = Date.now();
  expectProblem(await bearer(page, token, 'GET', '/v1/projects?archived=true'), 200);
  test.info().annotations.push({ type: 'GET /v1/projects ms', description: String(Date.now() - t0) });
});
