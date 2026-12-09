import { expect, test, type Browser, type Page } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
import { call, expectProblem, unique } from '../fixtures/api';
import { DOC } from '../fixtures/wiki';

// AC-2.7 search (FR-2.7.1 to FR-2.7.3). The indexer reads events within seconds, so each test waits for its own
// writes through the API before it looks. The old-key row of AC-3.1.16 is SearchIT: renaming alpha here would move
// every later row's links.

async function as(browser: Browser, user: string, start = '/alpha/wiki') {
  const page = await (await browser.newContext()).newPage();
  await page.setViewportSize({ width: 1400, height: 1000 });
  await signIn(page, user, start);
  return page;
}

const titles = async (page: Page, q: string, more = '') =>
  ((await call(page, 'GET', `/v1/projects/alpha/search?q=${encodeURIComponent(q)}${more}`)).body.items ?? []).map((i: { title: string }) => i.title) as string[];

async function appendTo(page: Page, docId: string, text: string) {
  const read = await page.request.get(p(`/api/v1/projects/alpha/docs/${docId}`), { headers: { Accept: 'text/markdown' } });
  const md = await read.text();
  const csrf = (await call(page, 'GET', '/v1/me')).body.csrfToken as string;
  const w = await page.request.put(p(`/api/v1/projects/alpha/docs/${docId}/content`), {
    headers: { 'If-Match': read.headers().etag, 'Content-Type': 'text/markdown; charset=utf-8', 'X-CSRF-Token': csrf, Accept: 'application/json' },
    data: `${md.trimEnd()}\n\n${text}\n`,
  });
  expect(w.status(), await w.text()).toBe(200);
}

test('AC-2.7.1 member1 searches "runbook": Runbooks ranks first, Notes shows a highlighted snippet, nothing from beta', async ({ browser }) => {
  const member = await as(browser, 'member1');
  await appendTo(member, DOC.notes, 'Keep the runbook for disks close.');
  const admin = await as(browser, 'admin1', '/beta/wiki');
  expectProblem(await call(admin, 'POST', '/v1/projects/beta/docs', { root: 'free', title: unique('Beta runbook '), markdown: 'runbook\n' }), 201);
  await expect.poll(() => titles(member, 'runbook'), { timeout: 15_000 }).toContain('Notes');

  await member.getByRole('searchbox', { name: 'Search' }).first().fill('runbook');
  await member.keyboard.press('Enter');
  await expect(member).toHaveURL(/\/alpha\/search\?q=runbook$/);
  const results = member.getByRole('list', { name: 'Results' }).getByRole('listitem');
  await expect(results.first().getByRole('link')).toHaveText('Runbooks');
  const notes = results.filter({ has: member.getByRole('link', { name: 'Notes', exact: true }) });
  await expect(notes.locator('mark').first()).toHaveText(/runbook/i);
  await expect(member.getByRole('list', { name: 'Results' })).not.toContainText('Beta runbook');
  await notes.getByRole('link', { name: 'Notes', exact: true }).click();
  await expect(member.getByRole('heading', { level: 1, name: 'Notes' })).toBeVisible();
  await member.context().close();
  await admin.context().close();
});

test('AC-2.7.2 member1 narrows results by type Tactic, author, status Draft, then archived', async ({ browser }) => {
  const member = await as(browser, 'member1');
  const w = unique('narrow');
  const mine = await call(member, 'POST', '/v1/projects/alpha/docs', { root: 'free', title: `Mine ${w}`, markdown: `${w} runbooks\n` });
  expectProblem(mine, 201);
  const gone = await call(member, 'POST', '/v1/projects/alpha/docs', { root: 'free', title: `Old ${w}`, markdown: `${w}\n` });
  expectProblem(gone, 201);
  expectProblem(await call(member, 'POST', `/v1/projects/alpha/docs/${gone.body.id}/archive`), 200);
  await expect.poll(() => titles(member, w, '&archived=true'), { timeout: 15_000 }).toEqual([`Old ${w}`]);
  await expect.poll(() => titles(member, w), { timeout: 15_000 }).toEqual([`Mine ${w}`]);

  await member.goto(p('/alpha/search?q=runbooks'));
  const list = member.getByRole('list', { name: 'Results' });
  await expect(list.getByRole('listitem').first()).toBeVisible();
  await member.getByLabel('Type').selectOption({ label: 'Tactic' });
  await expect(list.getByRole('link')).toHaveText(['Runbooks']);
  await member.getByLabel('Type').selectOption({ label: 'Any type' });
  // Draft: the ratified Runbooks leaves, and whatever stays is Draft (Cycle 15, unless a later row ratified it)
  await member.getByLabel('Status').selectOption({ label: 'Draft' });
  await expect(list.getByRole('link', { name: 'Runbooks', exact: true })).toHaveCount(0);
  await expect.poll(async () => (await list.getByRole('listitem').allInnerTexts()).filter((m) => !m.includes('Draft'))).toEqual([]);
  await member.getByLabel('Status').selectOption({ label: 'Any status' });

  await member.getByRole('searchbox', { name: 'Search this project' }).fill(w);
  await member.getByLabel('Author').fill('member1');
  await expect(list.getByRole('link')).toHaveText([`Mine ${w}`]);
  await member.getByLabel('Author').fill('owner1');
  await expect(member.getByRole('status').filter({ hasText: 'Nothing found' })).toBeVisible();
  await member.getByLabel('Author').fill('');
  await member.getByLabel('Archived').click();   // the URL changes in a transition, so the box follows a moment later
  await expect(member.getByLabel('Archived')).toBeChecked();
  await expect(list.getByRole('link')).toHaveText([`Old ${w}`]);
  await member.context().close();
});

test('AC-2.7.3 member1 types "zebrafish" into Notes; a search finds Notes within 10 seconds', async ({ browser }) => {
  const member = await as(browser, 'member1');
  const r = await call(member, 'GET', `/v1/projects/alpha/docs/${DOC.notes}`);
  await member.goto(p(`/alpha/wiki/${r.body.slug}`));
  const ed = member.getByRole('textbox', { name: 'Doc content' });
  await expect(ed).toHaveAttribute('contenteditable', 'true');
  // the doc's own words first: typing into the empty placeholder before it loads is lost
  await expect(ed).toContainText('Keep the runbook');
  const w = unique('zebrafish');
  await ed.locator(':scope > p').last().click();
  // the editor places the caret a moment after the click; keys sent before it are lost
  await expect.poll(() => member.evaluate(() => {
    const n = getSelection()?.anchorNode;
    return !!n && !!document.querySelector('.ProseMirror')?.contains(n);
  })).toBe(true);
  await member.keyboard.press(process.platform === 'darwin' ? 'Meta+ArrowRight' : 'End');
  await member.keyboard.type(` ${w}`);
  await expect(member.locator('[role="status"]', { hasText: /^Saved$/ })).toBeVisible();
  const t0 = Date.now();
  await expect.poll(() => titles(member, w), { timeout: 10_000, intervals: [250] }).toEqual(['Notes']);
  test.info().annotations.push({ type: 'searchable after', description: `${Date.now() - t0} ms` });
  await member.context().close();
});
