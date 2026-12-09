import { expect, test } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
import { call, expectProblem } from '../fixtures/api';
import { closeTeam, storyAt, team } from '../fixtures/task';

// AC-3.2 rows on the Waiting list and Settings → Gates. Dragging on the board (AC-3.2.4) and moving back from the
// drawer (AC-3.2.8, 3.2.16) are in the board and drawer specs; the API rows are in GateFlowIT.

test('AC-3.2.5 a move waiting at Gate 6 is approved from the Waiting list by owner1, and the story is Done', async ({ browser }) => {
  const t = await team(browser);
  const s = await storyAt(t, 'review');
  expectProblem(await call(t.member1, 'POST', `/v1/projects/alpha/stories/${s.ref}/move`, { toStatus: 'done' }), 202);
  await t.owner1.goto(p('/alpha/task/-/waiting'));
  const row = t.owner1.getByRole('row').filter({ hasText: s.ref });
  await expect(row).toContainText('Gate 6');
  await expect(row).toContainText('Review → Done');
  await row.getByRole('button', { name: `Approve ${s.ref} to Done` }).click();
  await expect(t.owner1.getByRole('row').filter({ hasText: s.ref })).toHaveCount(0);
  expect((await call(t.owner1, 'GET', `/v1/projects/alpha/stories/${s.ref}`)).body.status).toBe('done');
  await closeTeam(t);
});

test('AC-3.2.6 owner1 rejects with "Missing tests": the story stays in Review and the note is their comment', async ({ browser }) => {
  const t = await team(browser);
  const s = await storyAt(t, 'review');
  expectProblem(await call(t.member1, 'POST', `/v1/projects/alpha/stories/${s.ref}/move`, { toStatus: 'done' }), 202);
  await t.owner1.goto(p('/alpha/task/-/waiting'));
  await t.owner1.getByRole('row').filter({ hasText: s.ref }).getByRole('button', { name: `Reject ${s.ref} to Done` }).click();
  const dialog = t.owner1.getByRole('dialog');
  await dialog.getByLabel('Note, posted as your comment on the story').fill('Missing tests');
  await dialog.getByRole('button', { name: 'Reject' }).click();
  await expect(t.owner1.getByRole('row').filter({ hasText: s.ref })).toHaveCount(0);
  const read = await call(t.owner1, 'GET', `/v1/projects/alpha/stories/${s.ref}`);
  expect(read.body.status).toBe('review');
  const activity = await call(t.owner1, 'GET', `/v1/projects/alpha/stories/${s.ref}/activity`);
  expect(activity.body.items[0]).toMatchObject({ kind: 'rejected', data: { note: 'Missing tests' }, actor: { handle: 'owner1' } });
  await closeTeam(t);
});

test('AC-3.2.10 with no Gate 4 owner a move waits, admin1 approves it, and Settings → Gates warns', async ({ browser }) => {
  const t = await team(browser);
  const s = await storyAt(t, 'ready');
  const admin = t.admin1;
  expectProblem(await call(admin, 'PUT', '/v1/projects/alpha/gates/4', {}), 200);
  try {
    const r = await call(t.member1, 'POST', `/v1/projects/alpha/stories/${s.ref}/move`, { toStatus: 'specifying' });
    expectProblem(r, 202);
    expect(r.body.approval.owner ?? null).toBeNull();
    await admin.goto(p('/alpha/settings/gates'));
    await expect(admin.getByRole('alert').filter({ hasText: 'Gate 4 has no owner' })).toBeVisible();
    await admin.goto(p('/alpha/task/-/waiting'));
    const row = admin.getByRole('row').filter({ hasText: s.ref });
    await expect(row).toContainText('No owner');
    await row.getByRole('button', { name: `Approve ${s.ref} to Specifying` }).click();
    await expect.poll(async () => (await call(admin, 'GET', `/v1/projects/alpha/stories/${s.ref}`)).body.status).toBe('specifying');
  } finally {
    const me = await call(admin, 'GET', '/v1/me');
    expectProblem(await call(admin, 'PUT', '/v1/projects/alpha/gates/4', { ownerUserId: me.body.id }), 200);
    await closeTeam(t);
  }
});

test('AC-3.2.11 guest1 sees moves waiting at Gates 5 and 6 with gate, story, move, who asked, owner and time', async ({ browser }) => {
  const t = await team(browser);
  const five = await storyAt(t, 'specifying');
  const six = await storyAt(t, 'review');
  expectProblem(await call(t.owner1, 'POST', `/v1/projects/alpha/stories/${five.ref}/move`, { toStatus: 'implementing' }), 202);
  expectProblem(await call(t.member1, 'POST', `/v1/projects/alpha/stories/${six.ref}/move`, { toStatus: 'done' }), 202);
  const guest = await (await browser.newContext()).newPage();
  await signIn(guest, 'guest1');
  await guest.goto(p('/alpha/task/-/waiting'));
  const a = guest.getByRole('row').filter({ hasText: five.ref });
  await expect(a).toContainText('Gate 5');
  await expect(a).toContainText('Specifying → Implementing');
  await expect(a).toContainText('Olivia Owner');
  await expect(a).toContainText('Mai Member');
  await expect(a.getByRole('cell').nth(5)).toHaveText(/\d+ (min|h|d)/);
  await expect(a.getByRole('button')).toHaveCount(0);   // guests do not decide
  await expect(guest.getByRole('row').filter({ hasText: six.ref })).toContainText('Gate 6');
  await guest.context().close();
  await closeTeam(t);
});

test('AC-3.2.17 a blocked story may ask, and admin1 sees the Blocked mark and its blocker on the approval', async ({ browser }) => {
  const t = await team(browser);
  const blocker = await storyAt(t, 'implementing');
  const s = await storyAt(t, 'ready');
  expectProblem(await call(t.member1, 'POST', `/v1/projects/alpha/stories/${blocker.ref}/links`, { kind: 'blocks', to: s.ref }), 201);
  expectProblem(await call(t.member1, 'POST', `/v1/projects/alpha/stories/${s.ref}/move`, { toStatus: 'specifying' }), 202);
  await t.admin1.goto(p('/alpha/task/-/waiting'));
  await expect(t.admin1.getByRole('row').filter({ hasText: s.ref })).toContainText(`Blocked by ${blocker.ref}`);
  await closeTeam(t);
});
