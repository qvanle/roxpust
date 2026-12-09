import { expect, test, type Browser, type Page } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
import { attachFile, call, expectProblem, unique } from '../fixtures/api';
import { SPRINT, STATUSES, type Status } from '../fixtures/task';

// AC-3.6 story detail, after ac-3.4 closed Cycle 14: ALPHA-2 and ALPHA-4 went on to Cycle 15, so a cold open of
// ALPHA-2 now shows Cycle 15's board (AC-3.6.3 asks for Cycle 14, the sprint it was in before that close). AC-3.6.5
// and AC-3.6.9 are API rows (StoryDetailIT). AC-3.3.6 dragged ALPHA-13 into Cycle 15, so the backlog rows use
// ALPHA-14. No email exists.

const drawer = (page: Page, ref: string) => page.getByRole('dialog', { name: ref });

async function as(browser: Browser, user: string, start = '/') {
  const page = await (await browser.newContext()).newPage();
  await page.setViewportSize({ width: 1600, height: 1300 });
  await signIn(page, user, start);
  return page;
}

async function story(page: Page, ref: string) {
  const r = await call(page, 'GET', `/v1/projects/alpha/stories/${ref}`);
  expectProblem(r, 200);
  return r.body as { id: string; ref: string; status: Status; sprintId?: string; title: string; assignee?: { id: string } };
}

test('AC-3.6.1 guest1 opens ALPHA-4: sub-tasks, links, an attachment, a doc that mentions it, comments and activity', async ({ browser }) => {
  const member = await as(browser, 'member1');
  const s4 = await story(member, 'ALPHA-4');
  const doc = await call(member, 'POST', '/v1/projects/alpha/docs', { root: 'free', title: unique('Cleanup notes '), markdown: `See @[ALPHA-4](story:${s4.id}) for the cron.\n` });
  expectProblem(doc, 201);
  expectProblem(await call(member, 'POST', '/v1/projects/alpha/stories/ALPHA-4/threads', { body: 'Which disks first?' }), 201);
  const file = `${unique('disks-')}.txt`;
  expectProblem(await attachFile(member, 'alpha', 'story', s4.id, file, 'text/plain', Buffer.from('sda sdb\n')), 200);
  const guest = await as(browser, 'guest1', '/alpha/task/ALPHA-4');
  const d = drawer(guest, 'ALPHA-4');
  await expect(d.getByRole('heading', { name: 'Automate the disk cleanup' })).toBeVisible();
  await expect(d.getByRole('list', { name: 'Sub-tasks' }).getByRole('listitem')).toHaveCount(3);
  await expect(d.getByRole('list', { name: 'Links' })).toContainText('Blocks ALPHA-3');
  await expect(d.getByRole('region', { name: /^Attachments/ }).getByRole('link', { name: `Download ${file}` })).toBeVisible();
  await expect(d.getByRole('region', { name: /^Mentioned in/ }).getByRole('link', { name: doc.body.title })).toBeVisible();
  await expect(d.getByRole('region', { name: /^Comments/ })).toContainText('Which disks first?');
  await expect(d.getByRole('list', { name: 'Activity' }).getByRole('listitem').first()).toBeVisible();
  await expect(d.getByRole('region', { name: 'Description' })).toBeVisible();
  await expect(d.getByRole('textbox', { name: 'Title' })).toHaveCount(0);   // a Guest reads, and comments
  await member.context().close();
  await guest.context().close();
});

test('AC-3.6.2 member1 changes ALPHA-14\'s priority in the drawer: saved at once, and admin1\'s backlog row follows', async ({ browser }) => {
  const admin = await as(browser, 'admin1', '/alpha/task/-/backlog');
  const row = admin.locator('tr[data-ref="ALPHA-14"]');
  await expect(row).toBeVisible();
  const member = await as(browser, 'member1', '/alpha/task/ALPHA-14');
  const select = drawer(member, 'ALPHA-14').getByRole('combobox', { name: 'Priority' });
  const to = (await select.inputValue()) === 'urgent' ? 'Low' : 'Urgent';
  await select.selectOption({ label: to });
  await expect.poll(async () => (await call(member, 'GET', '/v1/projects/alpha/stories/ALPHA-14')).body.priority).toBe(to.toLowerCase());
  await expect(row.locator('td').nth(4)).toHaveText(to);
  await member.context().close();
  await admin.context().close();
});

test('AC-3.6.3 /pma/alpha/task/ALPHA-2 opened directly shows the story\'s sprint with its drawer open', async ({ browser }) => {
  const member = await as(browser, 'member1', '/alpha/task/ALPHA-2');
  await expect(drawer(member, 'ALPHA-2')).toBeVisible();
  const s2 = await story(member, 'ALPHA-2');
  expect(s2.sprintId).toBe(SPRINT.cycle15);
  await expect(member.getByRole('region', { name: 'Sprint' })).toContainText('Cycle 15');
  await expect(member.locator('article[data-ref="ALPHA-2"]')).toBeVisible();
  await member.context().close();
});

test('AC-3.6.4 guest1 comments with @member1, member1 replies, guest1 edits then deletes their own; not member1\'s reply', async ({ browser }) => {
  const guest = await as(browser, 'guest1', '/alpha/task/ALPHA-14');
  const g = drawer(guest, 'ALPHA-14').getByRole('region', { name: /^Comments/ });
  const text = unique('Odd numbers ');
  const answer = unique('On it ');
  await g.getByRole('textbox', { name: 'New comment' }).fill(`${text} @member1 can you check?`);
  await g.getByRole('button', { name: 'Comment' }).click();
  const thread = g.getByRole('article').filter({ hasText: text });
  await expect(thread).toBeVisible();

  const member = await as(browser, 'member1', '/alpha/task/ALPHA-14');
  const mt = drawer(member, 'ALPHA-14').getByRole('region', { name: /^Comments/ }).getByRole('article').filter({ hasText: text });
  await mt.getByRole('textbox', { name: 'Reply' }).fill(answer);
  await mt.getByRole('button', { name: 'Reply' }).click();
  await expect(mt).toContainText(answer);

  await guest.reload();
  await expect(thread).toContainText(answer);
  await expect(thread.getByRole('button', { name: 'Edit comment by Mai Member' })).toHaveCount(0);
  await expect(thread.getByRole('button', { name: 'Delete comment by Mai Member' })).toHaveCount(0);
  await thread.getByRole('button', { name: /^Edit comment by / }).click();
  await thread.getByRole('textbox', { name: 'Edit comment' }).fill(`${text} edited`);
  await thread.getByRole('button', { name: 'Save' }).click();
  await expect(thread).toContainText(`${text} edited`);
  await expect(thread).toContainText('edited');
  await thread.getByRole('button', { name: /^Delete comment by / }).click();
  const left = g.getByRole('article').filter({ hasText: answer });
  await expect(left).not.toContainText(text);
  await expect(left).toContainText(answer);
  await member.context().close();
  await guest.context().close();
});

test('AC-3.6.6 admin1 assigns ALPHA-1 to member1, mentions them, and a move waits at Gate 5: three in-app notices', async ({ browser }) => {
  const owners: Record<Status, string> = { idea: '', refining: 'admin1', ready: 'owner1', specifying: 'admin1', implementing: 'member1', review: 'member1', done: 'owner1' };
  const pages: Record<string, Page> = {};
  for (const u of ['owner1', 'admin1', 'member1']) pages[u] = await as(browser, u);
  const s1 = await story(pages.admin1, 'ALPHA-1');
  for (const st of STATUSES.slice(STATUSES.indexOf(s1.status) + 1, STATUSES.indexOf('specifying') + 1)) {
    expectProblem(await call(pages[owners[st]], 'POST', '/v1/projects/alpha/stories/ALPHA-1/move', { toStatus: st }), 200);
  }
  expectProblem(await call(pages.member1, 'POST', '/v1/me/notifications/read', { all: true }), 204);
  const since = new Date().toISOString();

  const admin = pages.admin1;
  await admin.goto(p('/alpha/task/ALPHA-1'));
  const d = drawer(admin, 'ALPHA-1');
  await d.getByRole('combobox', { name: 'Assignee' }).selectOption({ label: 'Mai Member' });
  await expect.poll(async () => (await story(admin, 'ALPHA-1')).assignee?.id ?? '').not.toBe('');
  await d.getByRole('textbox', { name: 'New comment' }).fill('Please look, @member1');
  await d.getByRole('button', { name: 'Comment', exact: true }).click();
  await expect(d.getByRole('region', { name: /^Comments/ })).toContainText('Please look');
  expectProblem(await call(admin, 'POST', '/v1/projects/alpha/stories/ALPHA-1/move', { toStatus: 'implementing' }), 202);

  const kinds = async () => ((await call(pages.member1, 'GET', '/v1/me/notifications?unread=true')).body.items as { kind: string; createdAt: string }[])
    .filter((n) => n.createdAt >= since).map((n) => n.kind).sort();
  await expect.poll(kinds).toEqual(['approval_requested', 'assigned', 'mention']);
  await pages.member1.goto(p('/'));
  await expect(pages.member1.getByRole('button', { name: /^Notifications/ })).toHaveAccessibleName('Notifications, 3 unread');
  for (const pg of Object.values(pages)) await pg.context().close();
});

test('AC-3.6.7 member1 opens ALPHA-4 from its card; Esc closes the drawer and focus is on the card', async ({ browser }) => {
  const member = await as(browser, 'member1', `/alpha/task/-/sprint/${SPRINT.cycle15}`);
  const cardEl = member.locator('article[data-ref="ALPHA-4"]');
  await cardEl.getByRole('link').click();
  await expect(member).toHaveURL(/\/alpha\/task\/ALPHA-4$/);
  await expect(drawer(member, 'ALPHA-4')).toBeVisible();
  await member.keyboard.press('Escape');
  await expect(drawer(member, 'ALPHA-4')).toHaveCount(0);
  await expect(member).toHaveURL(new RegExp(`/alpha/task/-/sprint/${SPRINT.cycle15}$`));
  await expect(cardEl).toBeFocused();
  await member.context().close();
});

test('AC-3.6.8 ALPHA-5 open from the Done column: next shows ALPHA-6, previous shows ALPHA-5 again', async ({ browser }) => {
  const member = await as(browser, 'member1', `/alpha/task/-/sprint/${SPRINT.cycle14}`);
  const done = member.getByRole('region', { name: 'Board' }).getByRole('list', { name: /^Done, / });
  await done.locator('article[data-ref="ALPHA-5"]').getByRole('link').click();
  await expect(drawer(member, 'ALPHA-5')).toBeVisible();
  await member.getByRole('button', { name: 'Next story' }).click();
  await expect(drawer(member, 'ALPHA-6')).toBeVisible();
  await expect(member).toHaveURL(/\/alpha\/task\/ALPHA-6$/);
  await member.getByRole('button', { name: 'Previous story' }).click();
  await expect(drawer(member, 'ALPHA-5')).toBeVisible();
  await member.context().close();
});
