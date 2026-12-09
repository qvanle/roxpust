import { readFileSync, writeFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
import { call, expectProblem, unique } from '../fixtures/api';

// AC-2.N.3 (Ops): an edit that showed "Saved" is there after the server restarts. tools/ops-checks.sh runs the write
// phase, restarts the app, then runs the read phase in a fresh browser (no IndexedDB copy to fall back on).

const mode = process.env.ROX_E2E_CONFIG ?? '';
const FILE = 'report/n3.json';

test('AC-2.N.3 write: type until Saved', async ({ page }) => {
  test.skip(mode !== 'n3-write', 'run by tools/ops-checks.sh');
  await signIn(page, 'member1');
  const r = await call(page, 'POST', '/v1/projects/alpha/docs', { root: 'free', title: unique('Durable '), markdown: 'Before\n' });
  expectProblem(r, 201);
  await page.goto(p(`/alpha/wiki/${r.body.slug}`));
  const ed = page.getByRole('textbox', { name: 'Doc content' });
  await expect(ed).toHaveAttribute('contenteditable', 'true');
  const words = unique(' kept across a restart ');
  await ed.locator('p').first().click();
  await page.keyboard.press(process.platform === 'darwin' ? 'Meta+ArrowRight' : 'End');
  await page.keyboard.type(words);
  await expect(page.locator('[role="status"]', { hasText: /^Saved$/ })).toBeVisible();
  writeFileSync(FILE, JSON.stringify({ slug: r.body.slug, text: `Before${words}` }));
});

test('AC-2.N.3 read: the edit is there after the restart', async ({ page }) => {
  test.skip(mode !== 'n3-read', 'run by tools/ops-checks.sh');
  const { slug, text } = JSON.parse(readFileSync(FILE, 'utf8')) as { slug: string; text: string };
  await signIn(page, 'member1');
  await page.goto(p(`/alpha/wiki/${slug}`));
  await expect(page.getByRole('textbox', { name: 'Doc content' }).locator('p').first()).toHaveText(text);
});
