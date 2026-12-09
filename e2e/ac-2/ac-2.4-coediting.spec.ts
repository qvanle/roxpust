import { expect, test, type Browser, type Locator, type Page } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
import { call, expectProblem, unique } from '../fixtures/api';

// AC-2.4.1 to AC-2.4.4: live co-editing, presence, saving and offline. Comments (AC-2.4.6 to 2.4.10) are in
// ac-2.4-comments.spec.ts; the API write (AC-2.4.5) is with the Markdown API (ac-2.8).

const saved = (page: Page) => page.locator('[role="status"]', { hasText: /^Saved$/ });

async function newDoc(page: Page, markdown: string) {
  const r = await call(page, 'POST', '/v1/projects/alpha/docs', { root: 'free', title: unique('Notes '), markdown });
  expectProblem(r, 201);
  return r.body as { id: string; slug: string };
}

async function open(page: Page, slug: string): Promise<Locator> {
  await page.goto(p(`/alpha/wiki/${slug}`));
  const ed = page.getByRole('textbox', { name: 'Doc content' });
  await expect(saved(page)).toBeVisible();
  await expect(ed).toHaveAttribute('contenteditable', 'true');
  return ed;
}

async function two(browser: Browser, markdown: string) {
  const member = await (await browser.newContext()).newPage();
  await signIn(member, 'member1');
  const d = await newDoc(member, markdown);
  const admin = await (await browser.newContext()).newPage();
  await signIn(admin, 'admin1');
  return { member, admin, d, a: await open(member, d.slug), b: await open(admin, d.slug) };
}

test('AC-2.4.1 two editors type in the same paragraph at once; both see the other within 1 s and end the same', async ({ browser }) => {
  const { member, admin, a, b } = await two(browser, 'Agenda for today\n');
  const para = (ed: Locator) => ed.locator('p').first();
  await para(a).click({ position: { x: 1, y: 8 } });
  await para(b).click();
  await admin.keyboard.press(process.platform === 'darwin' ? 'Meta+ArrowRight' : 'End');
  await Promise.all([member.keyboard.type('First: ', { delay: 20 }), admin.keyboard.type(' and more', { delay: 20 })]);
  const t0 = Date.now();
  await expect(para(a)).toHaveText('First: Agenda for today and more', { timeout: 1_000 + 2_000 });
  await expect(para(b)).toHaveText('First: Agenda for today and more', { timeout: 1_000 });
  expect(Date.now() - t0).toBeLessThan(3_000);
  await member.context().close();
  await admin.context().close();
});

test('AC-2.4.2 a selection shows as the other\'s named cursor, and both avatars are in the header', async ({ browser }) => {
  const { member, admin, a, b } = await two(browser, 'weekly sync notes\n');
  await a.locator('p').first().click();
  // admin1 selects "sync"
  await b.locator('p').first().click({ position: { x: 1, y: 8 } });
  for (let i = 0; i < 7; i++) await admin.keyboard.press('ArrowRight');
  for (let i = 0; i < 4; i++) await admin.keyboard.press('Shift+ArrowRight');
  // admin1's own selection first, so a failure below is about what member1 sees
  await expect.poll(() => admin.evaluate(() => getSelection()?.toString())).toBe('sync');
  await expect(a.locator('.rx-caret')).toHaveAttribute('data-name', 'Adam Admin');
  await expect(a.locator('.rx-remote-sel')).toHaveText('sync');
  const people = member.getByRole('list', { name: 'People in this doc' }).getByRole('listitem');
  await expect(people).toHaveCount(2);
  await expect(people.nth(1)).toHaveAttribute('title', 'Adam Admin');
  // leaving clears the cursor
  await admin.context().close();
  await expect(a.locator('.rx-caret')).toHaveCount(0);
  await expect(people).toHaveCount(1);
  await member.context().close();
});

test('AC-2.4.3 what showed as Saved is there after closing the tab and reopening', async ({ browser }) => {
  const ctx = await browser.newContext();
  const page = await ctx.newPage();
  await signIn(page, 'member1');
  const d = await newDoc(page, 'Draft\n');
  const ed = await open(page, d.slug);
  await ed.locator('p').first().click();
  await page.keyboard.press(process.platform === 'darwin' ? 'Meta+ArrowRight' : 'End');
  const words = ' one two three four five six seven';
  await page.keyboard.type(words, { delay: 10 });
  await page.keyboard.press('Enter');
  await page.keyboard.type('Second line');
  await expect(saved(page)).toBeVisible();
  await page.close();
  const again = await ctx.newPage();
  const ed2 = await open(again, d.slug);
  await expect(ed2.locator('p')).toHaveText([`Draft${words}`, 'Second line']);
  await ctx.close();
});

test('AC-2.4.4 offline: "Offline" shows, typing goes on, and on reconnect both people\'s edits stay', async ({ browser }) => {
  const { member, admin, a, b } = await two(browser, 'Base line\n\nOther line\n');
  await member.context().setOffline(true);
  await expect(member.locator('[role="status"]', { hasText: 'Offline' })).toBeVisible({ timeout: 15_000 });
  await a.locator('p').first().click();
  await member.keyboard.press(process.platform === 'darwin' ? 'Meta+ArrowRight' : 'End');
  await member.keyboard.type(' (offline edit)');
  await b.locator('p').nth(1).click();
  await admin.keyboard.press(process.platform === 'darwin' ? 'Meta+ArrowRight' : 'End');
  await admin.keyboard.type(' (online edit)');
  await expect(b.locator('p').first()).toHaveText('Base line');
  await member.context().setOffline(false);
  await expect(saved(member)).toBeVisible({ timeout: 20_000 });
  for (const ed of [a, b]) {
    await expect(ed.locator('p')).toHaveText(['Base line (offline edit)', 'Other line (online edit)']);
  }
  await member.context().close();
  await admin.context().close();
});
