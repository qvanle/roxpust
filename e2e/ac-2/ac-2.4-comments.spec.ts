import { expect, test, type Browser, type Locator, type Page } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
import { call, expectProblem, unique } from '../fixtures/api';

// AC-2.4.6 to AC-2.4.10: comment threads, anchors that follow their words, resolved threads and notices.
// The "assigned" notice of AC-2.4.10 arrives with Task (M4): carried. No mail is sent for any notice (none is built).

// AC-2.4.7 and 2.4.10 both count admin1's notices
test.describe.configure({ mode: 'serial' });

const saved = (page: Page) => page.locator('[role="status"]', { hasText: /^Saved$/ });
// one column: the list of every thread opens from the toolbar; a thread on words floats by its highlight
const panel = (page: Page) => page.getByRole('complementary', { name: 'Comments' });
async function openList(page: Page) {
  if (await panel(page).isVisible()) return panel(page);
  await page.getByRole('button', { name: /^Comments/ }).click();
  return panel(page);
}

async function newDoc(page: Page, markdown: string) {
  const r = await call(page, 'POST', '/v1/projects/alpha/docs', { root: 'free', title: unique('Notes '), markdown });
  expectProblem(r, 201);
  return r.body as { id: string; slug: string };
}

async function as(browser: Browser, user: string) {
  const page = await (await browser.newContext()).newPage();
  await signIn(page, user);
  return page;
}

async function open(page: Page, slug: string, editable = true): Promise<Locator> {
  await page.goto(p(`/alpha/wiki/${slug}`));
  const ed = page.getByRole('textbox', { name: 'Doc content' });
  await expect(saved(page)).toBeVisible();
  await expect(ed).toHaveAttribute('contenteditable', editable ? 'true' : 'false');
  return ed;
}

/** Selects the first occurrence of `words` in the doc, as a mouse would. */
async function select(ed: Locator, words: string) {
  // an editable doc takes the focus first, as a mouse press would give it
  if ((await ed.getAttribute('contenteditable')) === 'true') await ed.locator('p').first().click();
  await ed.evaluate((el, w) => {
    // the words may cross text nodes (a highlight splits them)
    const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    const nodes: Text[] = [];
    for (let n = walk.nextNode(); n; n = walk.nextNode()) nodes.push(n as Text);
    const all = nodes.map((n) => n.data).join('');
    const i = all.indexOf(w);
    if (i < 0) throw new Error(`"${w}" is not in the doc`);
    const at = (k: number, end: boolean): [Text, number] => {
      for (const n of nodes) { if (k < n.length || (end && k === n.length)) return [n, k]; k -= n.length; }
      const last = nodes[nodes.length - 1];
      return [last, last.length];
    };
    const r = document.createRange();
    r.setStart(...at(i, false));
    r.setEnd(...at(i + w.length, true));
    const s = getSelection()!;
    s.removeAllRanges();
    s.addRange(r);
  }, words);
}

async function comment(page: Page, ed: Locator, words: string | null, body: string) {
  if (words) {
    await select(ed, words);
    await page.getByRole('button', { name: 'Comment', exact: true }).click();   // the bubble over the selection
    await expect(page.getByRole('dialog', { name: 'New comment' }).locator('blockquote')).toHaveText(words);
  } else await (await openList(page)).getByRole('button', { name: 'Comment on doc' }).click();
  await page.getByRole('textbox', { name: 'New comment' }).fill(body);
  await page.getByRole('button', { name: 'Comment', exact: true }).click();
  await expect(page.getByRole('textbox', { name: 'New comment' })).toHaveCount(0);
}

/** A thread wherever it shows: the floating card by its words, or the list. */
const thread = (page: Page, quote: string) => page.getByRole('article', { name: `Thread: ${quote}` }).first();

test('AC-2.4.6 a Guest comments on a sentence, a Member replies, and the Guest resolves it', async ({ browser }) => {
  const member = await as(browser, 'member1');
  const d = await newDoc(member, 'Notes from the weekly sync.\n\nThe deploy moves to Friday.\n');
  const guest = await as(browser, 'guest1');
  const ged = await open(guest, d.slug, false);
  await comment(guest, ged, 'The deploy moves to Friday.', 'Is this still current?');
  const gt = thread(guest, 'The deploy moves to Friday.');
  await expect(gt).toContainText('Gia Guest');
  await expect(gt).toContainText('Is this still current?');
  await expect(ged.locator('.rx-comment')).toHaveText('The deploy moves to Friday.');

  const med = await open(member, d.slug);
  await med.locator('.rx-comment').hover();   // the thread floats by its words
  const mt = member.getByRole('dialog', { name: 'Comment thread' }).getByRole('article');
  await expect(mt).toHaveAccessibleName('Thread: The deploy moves to Friday.');
  await mt.getByRole('textbox', { name: 'Reply' }).fill('Yes, confirmed this morning');
  await mt.getByRole('button', { name: 'Reply' }).click();
  // the guest sees the reply arrive live, then resolves
  await expect(gt.locator('li')).toHaveCount(2);
  await expect(gt.locator('li').nth(1)).toContainText('Mai Member');
  await gt.getByRole('button', { name: 'Resolve' }).click();
  await expect(guest.getByRole('dialog', { name: 'Comment thread' })).toHaveCount(0);
  const resolved = (await openList(guest)).locator('details');
  await expect(resolved.locator('summary')).toHaveText('Resolved (1)');
  await expect(panel(guest).getByText('No open comments')).toBeVisible();
  await resolved.locator('summary').click();
  const rt = resolved.getByRole('article', { name: 'Thread: The deploy moves to Friday.' });
  await expect(rt).toContainText('Is this still current?');
  await expect(rt).toContainText('Yes, confirmed this morning');
  await expect(rt).toContainText('Resolved');
  await expect(ged.locator('.rx-comment')).toHaveCount(0);
  await member.context().close();
  await guest.context().close();
});

test('AC-2.4.7 @admin1 in a comment gives admin1 a notice that links to the thread', async ({ browser }) => {
  const member = await as(browser, 'member1');
  const d = await newDoc(member, 'Rollout checklist\n');
  const ed = await open(member, d.slug);
  const note = unique('can you check ');
  await comment(member, ed, 'Rollout checklist', `@admin1 ${note}`);
  await expect(thread(member, 'Rollout checklist')).toContainText(`@admin1 ${note}`);

  const admin = await as(browser, 'admin1');
  await admin.goto(p('/'));
  await admin.getByRole('button', { name: /^Notifications/ }).click();
  const link = admin.getByRole('dialog', { name: 'Notifications' }).getByRole('link', { name: /mentioned you in a comment on Notes/ }).first();
  await expect(link).toHaveAttribute('href', new RegExp(`/alpha/wiki/${d.id}\\?thread=`));
  await link.click();
  await expect(admin).toHaveURL(new RegExp(`/alpha/wiki/`));
  const at = thread(admin, 'Rollout checklist');
  await expect(at).toContainText(note);
  await expect(at).toHaveClass(/threadOn/);
  await member.context().close();
  await admin.context().close();
});

test('AC-2.4.8 a comment stays on "weekly sync" while words around it change, then shows as detached', async ({ browser }) => {
  const member = await as(browser, 'member1');
  const d = await newDoc(member, 'notes from weekly sync today\n');
  const ed = await open(member, d.slug);
  await comment(member, ed, 'weekly sync', 'Move to Friday?');
  const hl = ed.locator('.rx-comment');
  await expect(hl).toHaveText('weekly sync');
  // words before and after it, typed by someone else
  const admin = await as(browser, 'admin1');
  const aed = await open(admin, d.slug);
  await aed.locator('p').first().click({ position: { x: 1, y: 8 } });
  await admin.keyboard.press(process.platform === 'darwin' ? 'Meta+ArrowLeft' : 'Home');
  await admin.keyboard.type('Our ');
  await admin.keyboard.press(process.platform === 'darwin' ? 'Meta+ArrowRight' : 'End');
  await admin.keyboard.type(' at ten');
  await expect(ed.locator('p').first()).toHaveText('Our notes from weekly sync today at ten');
  await expect(hl).toHaveText('weekly sync');
  await expect(aed.locator('.rx-comment')).toHaveText('weekly sync');
  // then the words go
  await aed.locator('p').first().click();
  await select(aed, 'weekly sync ');
  await admin.keyboard.press('Backspace');
  await expect(ed.locator('p').first()).toHaveText('Our notes from today at ten');
  const t = (await openList(member)).getByRole('article', { name: 'Thread: weekly sync' });
  await expect(t).toContainText('Detached');
  await expect(hl).toHaveCount(0);
  // the server agrees once the edit is saved
  await expect(saved(admin)).toBeVisible();
  await expect.poll(async () => (await call(member, 'GET', `/v1/projects/alpha/docs/${d.id}/threads`)).body.items[0].state).toBe('detached');
  await member.context().close();
  await admin.context().close();
});

test('AC-2.4.9 a resolved thread is hidden from the margin and listed under Resolved', async ({ browser }) => {
  const member = await as(browser, 'member1');
  const d = await newDoc(member, 'Budget review\n');
  const open1 = await call(member, 'POST', `/v1/projects/alpha/docs/${d.id}/threads`, { body: 'Still open' });
  expectProblem(open1, 201);
  const done = await call(member, 'POST', `/v1/projects/alpha/docs/${d.id}/threads`, { body: 'Old question' });
  expectProblem(done, 201);
  expectProblem(await call(member, 'POST', `/v1/projects/alpha/docs/${d.id}/threads/${done.body.id}/resolve`), 200);
  await open(member, d.slug);
  const margin = await openList(member);
  await expect(margin.getByText('Still open')).toBeVisible();
  await expect(margin.getByText('Old question')).toBeHidden();
  await expect(margin.locator('details summary')).toHaveText('Resolved (1)');
  await margin.locator('details summary').click();
  await expect(margin.getByRole('region', { name: 'Resolved' }).getByText('Old question')).toBeVisible();
  await member.context().close();
});

test('AC-2.4.10 a mention and a reply both reach admin1\'s bell, unread; assigned is carried to M4', async ({ browser }) => {
  const admin = await as(browser, 'admin1');
  expectProblem(await call(admin, 'POST', '/v1/me/notifications/read', { all: true }), 204);
  const member = await as(browser, 'member1');
  const d = await newDoc(member, 'Release plan\n');
  const th = await call(admin, 'POST', `/v1/projects/alpha/docs/${d.id}/threads`, { body: 'Who signs off?' });
  expectProblem(th, 201);
  expectProblem(await call(member, 'POST', `/v1/projects/alpha/docs/${d.id}/threads/${th.body.id}/comments`, { body: 'I do' }), 201);
  expectProblem(await call(member, 'POST', `/v1/projects/alpha/docs/${d.id}/threads`, { body: '@admin1 please read' }), 201);
  await admin.goto(p('/'));
  const bell = admin.getByRole('button', { name: /^Notifications/ });
  await expect(bell).toHaveAccessibleName('Notifications, 2 unread');
  await bell.click();
  const list = admin.getByRole('dialog', { name: 'Notifications' });
  const here = list.locator(`a[href*="/alpha/wiki/${d.id}?thread="]`);
  await expect(here).toHaveCount(2);
  await expect(here.filter({ hasText: /^Mai Member mentioned you in a comment on Notes/ })).toHaveCount(1);
  await expect(here.filter({ hasText: /^Mai Member replied on Notes/ })).toHaveCount(1);
  await member.context().close();
  await admin.context().close();
});
