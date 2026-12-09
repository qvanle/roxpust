import { expect, test, type Browser } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
import { call, expectProblem, unique } from '../fixtures/api';

// pma #168: the bell is live. A mention shows in it within 10 seconds, without a reload, and its link opens what
// mentioned you. The bell no longer polls; it follows the user's own stream (/v1/me/events).

async function as(browser: Browser, user: string, start = '/') {
  const page = await (await browser.newContext()).newPage();
  await page.setViewportSize({ width: 1600, height: 1200 });
  await signIn(page, user, start);
  return page;
}

test('a mention of member1 shows in their bell within 10 seconds, and its link opens the story', async ({ browser }) => {
  const member = await as(browser, 'member1');
  expectProblem(await call(member, 'POST', '/v1/me/notifications/read', { all: true }), 204);
  await member.reload();
  const bell = member.getByRole('button', { name: /^Notifications/ });
  await expect(bell).toHaveAccessibleName('Notifications');

  const admin = await as(browser, 'admin1');
  const text = unique('Bell check ');
  expectProblem(await call(admin, 'POST', '/v1/projects/alpha/stories/ALPHA-14/threads', { body: `${text}, @member1 please look` }), 201);

  await expect(bell).toHaveAccessibleName('Notifications, 1 unread', { timeout: 10_000 });
  await bell.click();
  const panel = member.getByRole('dialog', { name: 'Notifications' });
  const notice = panel.getByRole('link', { name: /mentioned you/ }).first();
  await expect(notice).toBeVisible();
  await notice.click();
  await expect(member).toHaveURL(/\/alpha\/task\/ALPHA-14(\?thread=[0-9a-f-]+)?$/);
  await expect(member.getByRole('dialog', { name: 'ALPHA-14' }).getByRole('region', { name: /^Comments/ })).toContainText(text);

  // read in one tab, cleared in the other without a reload
  const other = await member.context().newPage();
  await other.goto(p('/'));
  const otherBell = other.getByRole('button', { name: /^Notifications/ });
  await expect(otherBell).toHaveAccessibleName('Notifications, 1 unread');
  await otherBell.click();
  await other.getByRole('dialog', { name: 'Notifications' }).getByRole('button', { name: 'Mark all read' }).click();
  await expect(otherBell).toHaveAccessibleName('Notifications');
  await expect(bell).toHaveAccessibleName('Notifications', { timeout: 10_000 });
  await member.context().close();
  await admin.context().close();
});
