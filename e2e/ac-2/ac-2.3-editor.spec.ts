import { expect, test, type Locator, type Page } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
import { call, expectProblem, unique } from '../fixtures/api';
import { DOC } from '../fixtures/wiki';
import { READY_UNASSIGNED } from '../fixtures/task';

// AC-2.3 Editor. Each test works in its own new free doc in alpha, so runs do not depend on each other.

const mod = process.platform === 'darwin' ? 'Meta' : 'Control';
// macOS moves the caret to the line's end with Cmd+Right; End scrolls there
const lineEnd = process.platform === 'darwin' ? 'Meta+ArrowRight' : 'End';

async function newDoc(page: Page, markdown?: string) {
  const r = await call(page, 'POST', '/v1/projects/alpha/docs', { root: 'free', title: unique('Editor '), ...(markdown !== undefined ? { markdown } : {}) });
  expectProblem(r, 201);
  return r.body as { id: string; slug: string };
}

async function open(page: Page, slug: string): Promise<Locator> {
  await page.goto(p(`/alpha/wiki/${slug}`));
  const ed = page.getByRole('textbox', { name: 'Doc content' });
  await expect(ed).toBeVisible();
  await expect(saved(page)).toBeVisible();
  await expect(ed).toHaveAttribute('contenteditable', 'true');
  return ed;
}

const saved = (page: Page) => page.locator('[role="status"]', { hasText: /^Saved$/ });

/** Types into the last block, at its end. */
async function typeAtEnd(page: Page, ed: Locator, text: string) {
  await ed.locator(':scope > *').last().click();
  await page.keyboard.press(lineEnd);
  await page.keyboard.type(text);
}

async function settle(page: Page) {
  await expect(saved(page)).toBeVisible();
  await page.waitForTimeout(150);
  await expect(saved(page)).toBeVisible();
}

test('AC-2.3.5 Markdown shortcuts become their blocks', async ({ page }) => {
  await signIn(page, 'member1');
  const d = await newDoc(page);
  const ed = await open(page, d.slug);
  await ed.click();
  for (const [typed, text] of [['# ', 'Heading'], ['- ', 'Bullet'], ['1. ', 'Numbered'], ['[] ', 'Check'], ['> ', 'Quote']]) {
    await page.keyboard.type(typed + text);
    await page.keyboard.press('Enter');
    if (typed !== '# ') await page.keyboard.press('Enter');   // an empty list item or quote ends it
  }
  await page.keyboard.type('```');
  await page.keyboard.type('code here');
  await page.keyboard.press('ArrowDown');
  await page.keyboard.type('---');
  await settle(page);
  await expect(ed.locator('h1')).toHaveText('Heading');
  await expect(ed.locator('.rx-bullet')).toHaveText('Bullet');
  await expect(ed.locator('.rx-numbered')).toHaveText('Numbered');
  await expect(ed.locator('.rx-check')).toHaveText('Check');
  await expect(ed.locator('blockquote')).toHaveText('Quote');
  await expect(ed.locator('pre')).toHaveText('code here');
  await expect(ed.locator('[data-block="divider"]')).toHaveCount(1);
  // and they survive a reload (AC-2.3.1)
  const again = await open(page, d.slug);
  await expect(again.locator('h1')).toHaveText('Heading');
  await expect(again.locator('pre')).toHaveText('code here');
  await expect(again.locator('[data-block="divider"]')).toHaveCount(1);
});

test('AC-2.3.1 every inline mark shows and survives a reload', async ({ page }) => {
  await signIn(page, 'member1');
  const d = await newDoc(page);
  const ed = await open(page, d.slug);
  await ed.click();
  for (const [key, word] of [['b', 'bold'], ['i', 'italic'], ['Shift+x', 'strike'], ['e', 'code'], ['Shift+h', 'mark']]) {
    await page.keyboard.press(`${mod}+${key}`);
    await page.keyboard.type(word);
    await page.keyboard.press(`${mod}+${key}`);
    await page.keyboard.type(' ');
  }
  await page.keyboard.type('link');
  for (let i = 0; i < 4; i++) await page.keyboard.press('Shift+ArrowLeft');
  await page.keyboard.press(`${mod}+k`);
  const dlg = page.getByRole('dialog', { name: 'Link' });
  await dlg.getByLabel('URL').fill('https://example.test/a');
  await dlg.getByRole('button', { name: 'Apply' }).click();
  await settle(page);
  const again = await open(page, d.slug);
  await expect(again.locator('strong')).toHaveText('bold');
  await expect(again.locator('em')).toHaveText('italic');
  await expect(again.locator('s')).toHaveText('strike');
  await expect(again.locator('p code')).toHaveText('code');
  await expect(again.locator('mark')).toHaveText('mark');
  await expect(again.locator('a[href="https://example.test/a"]')).toHaveText('link');
});

test('AC-2.3.2 "/tab" and Enter insert a table; Esc closes the menu with no change', async ({ page }) => {
  await signIn(page, 'member1');
  const d = await newDoc(page);
  const ed = await open(page, d.slug);
  await ed.click();
  await page.keyboard.type('/tab');
  const menu = page.getByRole('listbox', { name: 'Insert block' });
  await expect(menu).toBeVisible();
  await expect(menu.getByRole('option').first()).toHaveText('Table');
  await page.keyboard.press('Escape');
  await expect(menu).toBeHidden();
  await expect(ed.locator('p').first()).toHaveText('/tab');
  await page.keyboard.press('Backspace');
  await page.keyboard.type('b');
  await expect(menu).toBeVisible();
  await page.keyboard.press('Enter');
  await expect(ed.locator('table')).toBeVisible();
  await ed.getByLabel('Row 1, column 1').fill('Name');
  await ed.getByLabel('Row 2, column 1').click();
  await settle(page);
  const again = await open(page, d.slug);
  await expect(again.getByLabel('Row 1, column 1')).toHaveValue('Name');
});

test('AC-2.3.3 @ picks a member and a doc as chips, each a link; AC-2.3.4 a doc chip follows a rename', async ({ page }) => {
  await signIn(page, 'member1');
  const target = await call(page, 'POST', '/v1/projects/alpha/docs', { root: 'free', title: unique('Chip target ') });
  expectProblem(target, 201);
  const d = await newDoc(page);
  const ed = await open(page, d.slug);
  await ed.click();
  await page.keyboard.type('Ask @adam');
  const picker = page.getByRole('listbox', { name: 'Mention' });
  await expect(picker.getByRole('option').first()).toContainText('Adam Admin');
  await page.keyboard.press('Enter');
  await page.keyboard.type(`about @${String(target.body.title).split(' ').pop()}`);
  await expect(picker.getByRole('option').first()).toContainText(target.body.title);
  await page.keyboard.press('Enter');
  await expect(ed.locator('[data-mention][data-kind="user"]')).toHaveText('@Adam Admin');
  await expect(ed.locator('[data-mention][data-kind="doc"] a')).toHaveText(target.body.title);
  await settle(page);
  const renamed = `${target.body.title} renamed`;
  expectProblem(await call(page, 'PATCH', `/v1/projects/alpha/docs/${target.body.id}`, { title: renamed }), 200);
  const again = await open(page, d.slug);
  await expect(again.locator('[data-mention][data-kind="doc"] a')).toHaveText(renamed);
});

test('AC-2.3.6 pasted Markdown becomes blocks (the image half is carried to Files, M5)', async ({ page }) => {
  await signIn(page, 'member1');
  const d = await newDoc(page);
  const ed = await open(page, d.slug);
  await ed.click();
  await page.evaluate(() => {
    const dt = new DataTransfer();
    dt.setData('text/plain', '## Pasted\n\n- one\n- two\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n');
    document.querySelector('[aria-label="Doc content"]')!.dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }));
  });
  await expect(ed.locator('h2')).toHaveText('Pasted');
  await expect(ed.locator('.rx-bullet')).toHaveText(['one', 'two']);
  await expect(ed.locator('table')).toBeVisible();
  await settle(page);
  const again = await open(page, d.slug);
  await expect(again.locator('h2')).toHaveText('Pasted');
  await expect(again.getByLabel('Row 2, column 2')).toHaveValue('2');
});

test('AC-2.3.7 a Doc link to beta\'s Brand guide is a card for admin1 and "Restricted doc" for member1', async ({ browser }) => {
  const admin = await browser.newPage();
  await signIn(admin, 'admin1');
  const d = await newDoc(admin);
  const ed = await open(admin, d.slug);
  await ed.click();
  await admin.keyboard.type('/doc link');
  await admin.keyboard.press('Enter');
  const dlg = admin.getByRole('dialog', { name: 'Insert a doc link' });
  await dlg.getByLabel('Project').selectOption({ label: 'Beta' });
  await dlg.getByLabel('Doc').selectOption({ label: 'Brand guide' });
  await dlg.getByRole('button', { name: 'Insert' }).click();
  await expect(ed.locator('[data-block="doc_link"]')).toContainText('Brand guide');
  await settle(admin);
  const member = await browser.newPage();
  await signIn(member, 'member1');
  const mine = await open(member, d.slug);
  await expect(mine.locator('[data-block="doc_link"]')).toContainText('Restricted doc');
  await admin.close();
  await member.close();
});

test('AC-2.3.8 a Task list block shows its saved filter\'s stories live and read-only', async ({ page }) => {
  await signIn(page, 'member1');
  const d = await newDoc(page, `:::tasks {"filter":"${READY_UNASSIGNED}"}\n:::\n`);
  const ed = await open(page, d.slug);
  const block = ed.locator('[data-block="task_list"]');
  await expect(block).toHaveAttribute('contenteditable', 'false');
  await expect(block.getByRole('combobox', { name: 'Saved filter for this list' })).toHaveValue(READY_UNASSIGNED);
  const rows = block.getByRole('table', { name: 'Task list: Ready, unassigned' }).locator('tbody tr');
  await expect(rows.first()).toBeVisible();
  for (const r of await rows.all()) {
    await expect(r.locator('td').nth(2)).toHaveText('—');
    await expect(r.locator('td').nth(3)).toHaveText('Ready');
  }
});

test('AC-2.3.9 undo covers only my own change', async ({ browser }) => {
  const me = await browser.newPage();
  await signIn(me, 'member1');
  const d = await newDoc(me, 'start\n');
  const mine = await open(me, d.slug);
  const other = await browser.newPage();
  await signIn(other, 'admin1');
  const theirs = await open(other, d.slug);
  await typeAtEnd(me, mine, ' mine');
  await expect(theirs.locator('p').first()).toHaveText('start mine');
  // the caret at the very start of the line: a click there, as line-start keys differ by platform
  await theirs.locator('p').first().click({ position: { x: 1, y: 8 } });
  await other.keyboard.type('theirs ');
  await expect(mine.locator('p').first()).toHaveText('theirs start mine');
  await mine.locator('p').first().click();
  await me.keyboard.press(`${mod}+z`);
  await expect(mine.locator('p').first()).toHaveText('theirs start');
  await expect(theirs.locator('p').first()).toHaveText('theirs start');
  await me.close();
  await other.close();
});

test('AC-2.3.11 a table of contents shows for more than three headings only', async ({ page }) => {
  await signIn(page, 'member1');
  const three = await newDoc(page, '# One\n\n## Two\n\n## Three\n');
  await open(page, three.slug);
  await expect(page.getByRole('navigation', { name: 'Table of contents' })).toHaveCount(0);
  const four = await newDoc(page, '# One\n\n## Two\n\n## Three\n\n### Four\n');
  await open(page, four.slug);
  const toc = page.getByRole('navigation', { name: 'Table of contents' });
  await expect(toc.getByRole('button')).toHaveText(['One', 'Two', 'Three', 'Four']);
});

test('AC-2.3.12 keyboard only: a block, a mention and a link; menus are named', async ({ page }) => {
  await signIn(page, 'member1');
  const d = await newDoc(page);
  const ed = await open(page, d.slug);
  await ed.focus();
  await page.keyboard.type('/quo');
  await expect(page.getByRole('listbox', { name: 'Insert block' })).toBeVisible();
  await page.keyboard.press('Enter');
  await page.keyboard.type('Said ');
  await page.keyboard.type('@olivia');
  await expect(page.getByRole('listbox', { name: 'Mention' })).toBeVisible();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('Enter');
  await page.keyboard.type('here');
  for (let i = 0; i < 4; i++) await page.keyboard.press('Shift+ArrowLeft');
  await page.keyboard.press(`${mod}+k`);
  await page.keyboard.type('https://example.test/k');
  await page.keyboard.press('Enter');
  await expect(ed.locator('blockquote')).toContainText('Said');
  await expect(ed.locator('blockquote [data-mention]')).toHaveText('@Olivia Owner');
  await expect(ed.locator('blockquote a[href="https://example.test/k"]')).toHaveText('here');
});

test('AC-2.3.4 a member chip shows the current display name (API seed)', async ({ page }) => {
  await signIn(page, 'member1');
  const d = await newDoc(page, `Hi @[Old Name](user:10000000-0000-4000-8000-0000000000a2) and @[Old doc](doc:${DOC.runbooks})\n`);
  const ed = await open(page, d.slug);
  await expect(ed.locator('[data-mention][data-kind="user"]')).toHaveText('@Adam Admin');
  await expect(ed.locator('[data-mention][data-kind="doc"]')).toHaveText('Runbooks');
});

test('AC-2.3.3 (M4 half) @ picks a story as a chip that links to it, follows its title and shows it deleted', async ({ browser }) => {
  const page = await browser.newPage();
  await signIn(page, 'member1');
  const word = unique('chipstory');
  const st = await call(page, 'POST', '/v1/projects/alpha/stories', { title: `Story ${word}` });
  expectProblem(st, 201);
  const d = await newDoc(page);
  const ed = await open(page, d.slug);
  await ed.click();
  await page.keyboard.type(`See @${word}`);
  const picker = page.getByRole('listbox', { name: 'Mention' });
  await expect(picker.getByRole('option').first()).toContainText(st.body.ref);
  await page.keyboard.press('Enter');
  const chip = ed.locator('[data-mention][data-kind="story"] a');
  await expect(chip).toHaveText(`${st.body.ref} Story ${word}`);
  await expect(chip).toHaveAttribute('href', p(`/alpha/task/${st.body.ref}`));
  await settle(page);
  expectProblem(await call(page, 'PATCH', `/v1/projects/alpha/stories/${st.body.ref}`, { title: `Renamed ${word}` }), 200);
  const again = await open(page, d.slug);
  await expect(again.locator('[data-mention][data-kind="story"] a')).toHaveText(`${st.body.ref} Renamed ${word}`);
  const admin = await browser.newPage();
  await signIn(admin, 'admin1');
  expectProblem(await call(admin, 'DELETE', `/v1/projects/alpha/stories/${st.body.ref}`), 204);
  const third = await open(page, d.slug);
  await expect(third.locator('[data-mention][data-kind="story"] [data-doc-state="deleted"]')).toHaveText('deleted');
  await page.context().close();
  await admin.context().close();
});
