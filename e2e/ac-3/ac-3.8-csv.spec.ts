import { readFile } from 'node:fs/promises';
import { expect, test, type Browser, type Page } from '@playwright/test';
import { me, p, signIn } from '../fixtures/accounts';
import { call, expectProblem, unique } from '../fixtures/api';
import { OK_COLUMNS, stories200, storiesOk } from '../fixtures/csv';

// AC-3.8 CSV import from Vikunja (FR-3.8). Every title carries this run's tag, so the checks follow this run's stories.

const tag = unique('r');
const FIELD_LABELS = ['Title', 'Description', 'Status', 'Assignee (email or handle)', 'Priority', 'Labels', 'Due date', 'Tactic', 'Vikunja ID'];

async function as(browser: Browser, user: string) {
  const page = await (await browser.newContext({ acceptDownloads: true })).newPage();
  await page.setViewportSize({ width: 1500, height: 1100 });
  await signIn(page, user, '/alpha/task/-/backlog');
  return page;
}

async function openImport(page: Page, name: string, csv: string) {
  await page.getByRole('button', { name: 'Import CSV…' }).click();
  const dialog = page.getByRole('dialog', { name: 'Import stories from CSV' });
  await dialog.getByLabel('CSV file').setInputFiles({ name, mimeType: 'text/csv', buffer: Buffer.from(csv) });
  await dialog.getByRole('button', { name: 'Next' }).click();
  await expect(dialog.getByRole('group', { name: 'Map columns' })).toBeVisible();
  return dialog;
}

async function upload(page: Page, name: string, csv: string) {
  const r = await page.request.post(p('/api/v1/projects/alpha/imports'), {
    headers: { 'X-CSRF-Token': (await me(page)).csrfToken }, multipart: { kind: 'csv', file: { name, mimeType: 'text/csv', buffer: Buffer.from(csv) } },
  });
  return { status: r.status(), body: await r.json() };
}

const story = async (page: Page, ref: string) => (await call(page, 'GET', `/v1/projects/alpha/stories/${ref}`)).body;
const countTagged = async (page: Page, what: string) =>
  ((await call(page, 'GET', `/v1/projects/alpha/stories?q=${encodeURIComponent(what)}&limit=200`)).body.items as unknown[]).length;

test('AC-3.8.1 admin1 reaches the mapping step for stories-ok.csv; member1 is refused', async ({ browser }) => {
  const member = await as(browser, 'member1');
  await expect(member.getByRole('heading', { name: 'Backlog' })).toBeVisible();
  await expect(member.getByRole('button', { name: 'Import CSV…' })).toHaveCount(0);
  const r = await upload(member, 'stories-ok.csv', storiesOk(tag));
  expect(r.status).toBe(403);
  const admin = await as(browser, 'admin1');
  const dialog = await openImport(admin, 'stories-ok.csv', storiesOk(tag));
  await expect(dialog.getByLabel('Title', { exact: true })).toHaveValue('Task');
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  await member.context().close();
  await admin.context().close();
});

test('AC-3.8.2 AC-3.8.5 AC-3.8.6 AC-3.8.7 admin1 maps each column and imports: fields land, Review is kept, ops is made, the Vikunja ID is found', async ({ browser }) => {
  const admin = await as(browser, 'admin1');
  const dialog = await openImport(admin, 'stories-ok.csv', storiesOk(tag));
  for (let i = 0; i < FIELD_LABELS.length; i++) await dialog.getByLabel(FIELD_LABELS[i], { exact: true }).selectOption(OK_COLUMNS[i]);
  await dialog.getByRole('button', { name: 'Preview' }).click();
  const rows = dialog.getByRole('table', { name: 'Rows' });
  await expect(rows.locator('tbody tr')).toHaveCount(5);
  await expect(rows.locator('tr[data-row="2"]')).toContainText('New label ops');
  await dialog.getByRole('button', { name: 'Import 5 stories' }).click();
  const made = dialog.getByRole('list', { name: 'Imported stories' }).getByRole('listitem');
  await expect(made).toHaveCount(5);
  const refs = (await made.getByRole('link').allInnerTexts());

  const logs = await story(admin, refs[0]);
  expect(logs.title).toBe(`Rotate the logs ${tag}`);
  expect([logs.status, logs.assignee?.handle, logs.priority, logs.dueDate, logs.tactic?.title]).toEqual(['ready', 'member1', 'high', '2026-12-20', 'Runbooks']);
  const kernel = await story(admin, refs[1]);
  expect([kernel.status, kernel.assignee?.handle, kernel.priority]).toEqual(['review', 'admin1', 'urgent']);
  expect((kernel.labels as { name: string }[]).map((l) => l.name).sort()).toEqual(['infra', 'ops']);
  expect(kernel.waiting ?? null).toBeNull();   // no approval asked for (FR-3.8.5)
  // AC-3.8.5: the activity says it was imported
  await made.nth(1).getByRole('link').click();
  await expect(admin.getByRole('dialog', { name: refs[1] }).getByRole('list', { name: 'Activity' })).toContainText('Imported');
  // AC-3.8.7: searching the old ID finds the story
  await expect.poll(async () => ((await call(admin, 'GET', `/v1/projects/alpha/search?q=VK-${tag}-102`)).body.items ?? []).map((i: { ref?: string }) => i.ref),
    { timeout: 15_000 }).toContain(refs[1]);
  await admin.context().close();
});

test('AC-3.8.3 AC-3.8.4 stories-200.csv previews 199 and row 87 failing; confirming writes nothing', async ({ browser }) => {
  const admin = await as(browser, 'admin1');
  const dialog = await openImport(admin, 'stories-200.csv', stories200(tag));
  await dialog.getByRole('button', { name: 'Preview' }).click();
  await expect(dialog.getByRole('status')).toContainText('199 of 200 rows can be imported; 1 failing');
  await expect(dialog.locator('tr[data-row="87"]')).toContainText('unknown assignee nobody@example.test');
  expect(await countTagged(admin, `Bulk ${tag}`)).toBe(0);
  await dialog.getByRole('button', { name: 'Import 200 stories' }).click();
  await expect(dialog.getByRole('alert')).toContainText('row 87');
  expect(await countTagged(admin, `Bulk ${tag}`)).toBe(0);
  await dialog.getByRole('button', { name: 'Back' }).click();
  await admin.keyboard.press('Escape');
  await admin.context().close();
});

test('AC-3.8.9 stories-ok.csv again: all 5 titles warn; unticking 3 creates 2', async ({ browser }) => {
  const admin = await as(browser, 'admin1');
  const dialog = await openImport(admin, 'stories-ok.csv', storiesOk(tag));
  await dialog.getByRole('button', { name: 'Preview' }).click();
  await expect(dialog.getByText('A story with this title exists')).toHaveCount(5);
  for (const n of [1, 2, 3]) await dialog.getByLabel(`Import row ${n}`).uncheck();
  await dialog.getByRole('button', { name: 'Import 2 stories' }).click();
  await expect(dialog.getByRole('list', { name: 'Imported stories' }).getByRole('listitem')).toHaveCount(2);
  await admin.context().close();
});

test('AC-3.8.8 admin1 exports the backlog to CSV and imports it back: the same columns, and it succeeds', async ({ browser }) => {
  const admin = await as(browser, 'admin1');
  const [download] = await Promise.all([admin.waitForEvent('download'), admin.getByRole('link', { name: 'Export CSV' }).click()]);
  const text = (await readFile(await download.path())).toString('utf8');
  expect(text.split(/\r?\n/)[0]).toBe('title,description,status,assignee,priority,labels,due_date,tactic,vikunja_id');
  const back = await upload(admin, 'alpha-backlog.csv', text);
  expect(back.status).toBe(201);
  expect(back.body.csv.failing).toBe(0);
  expect(Object.keys(back.body.csv.mapping)).toHaveLength(9);
  expectProblem(await call(admin, 'DELETE', `/v1/projects/alpha/imports/${back.body.id}`), 204);
  await admin.context().close();
});
