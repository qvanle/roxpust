import { open as openFile, truncate } from 'node:fs/promises';
import { expect, test } from '@playwright/test';
import { signIn } from '../fixtures/accounts';
import { advance, bearer, expectProblem, resetClock, runJob, timeToken, unique } from '../fixtures/api';

// AC-3.1 stories. The API rows are StoryIT. This file holds the attachment row, and the row that moves the clock, which
// runs only in ops mode (tools/ops-checks.sh) and deletes a story of its own rather than the seeded ALPHA-1.

const mode = process.env.ROX_E2E_CONFIG ?? '';

test('AC-3.1.13 a story in Trash for 7 days is erased by the trash job', async ({ browser }) => {
  test.skip(mode !== 'jobs', 'run by tools/ops-checks.sh');
  const page = await (await browser.newContext()).newPage();
  await signIn(page, 'admin1');
  const token = await timeToken(page);
  const as = (method: string, path: string, body?: unknown) => bearer(page, token, method, path, body);
  try {
    const s = await as('POST', '/v1/projects/alpha/stories', { title: unique('Erase me ') });
    expectProblem(s, 201);
    expectProblem(await as('DELETE', `/v1/projects/alpha/stories/${s.body.ref}`), 204);
    await advance(page, token, 'P6D');
    await runJob(page, token, 'story-trash-purge');
    expect((await as('GET', `/v1/projects/alpha/stories/${s.body.ref}`)).body.state).toBe('deleted');
    await advance(page, token, 'P1DT1M');
    await runJob(page, token, 'story-trash-purge');
    expectProblem(await as('GET', `/v1/projects/alpha/stories/${s.body.ref}`), 404);
  } finally {
    await resetClock(page, token);
    await page.context().close();
  }
});

/** A file of zeros of this many MiB, made in the test's output folder; the 100 MB limit is 100 MiB. */
async function zeros(path: string, mib: number) {
  await (await openFile(path, 'w')).close();
  await truncate(path, mib * 1024 * 1024);
  return path;
}

test('AC-3.1.11 member1 attaches 101mb.bin to ALPHA-1: it goes straight to storage and is listed', async ({ browser }, info) => {
  test.setTimeout(120_000);
  const page = await (await browser.newContext()).newPage();
  await page.setViewportSize({ width: 1600, height: 1300 });
  await signIn(page, 'member1', '/alpha/task/ALPHA-1');
  const section = page.getByRole('dialog', { name: 'ALPHA-1' }).getByRole('region', { name: /^Attachments/ });
  const input = section.getByLabel('Attach a file');
  const puts: string[] = [];
  page.on('request', (r) => { if (r.method() === 'PUT' && r.url().startsWith('http://localhost:9000/')) puts.push(r.url()); });

  // over the prototype's 100 MB limit: there is none now (card #221)
  await input.setInputFiles(await zeros(info.outputPath('101mb.bin'), 101));
  const item = section.getByRole('list', { name: 'Attachments' }).getByRole('listitem').filter({ hasText: '101mb.bin' });
  await expect(item).toBeVisible({ timeout: 90_000 });
  await expect(item).toContainText('101 MB');
  await expect(item.getByRole('link', { name: 'Download 101mb.bin' })).toBeVisible();
  await expect(section.getByRole('alert')).toHaveCount(0);
  expect(puts).toHaveLength(1);
  await page.context().close();
});
