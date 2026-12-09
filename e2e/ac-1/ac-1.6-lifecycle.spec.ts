import { expect, test, type Page } from '@playwright/test';
import { me, p, signIn } from '../fixtures/accounts';
import { advance, bearer, call, expectProblem, resetClock, runJob, timeToken, unique } from '../fixtures/api';

// AC-1.6: archive, delete, purge. Scenarios run on fresh projects shaped like gamma: owner1 Owner, plus admin1 and
// member1, so the fixture projects stay as they are. The app clock is moved and jobs are run through the e2e profile;
// while time is moved, calls go through each user's token (a moved clock ends sessions, FR-1 Sessions).

const pages = {} as Record<'owner1' | 'admin1' | 'member1' | 'siteadmin' | 'outsider', Page>;
const ids = {} as Record<keyof typeof pages, string>;
const toks = {} as Record<keyof typeof pages, string>;

test.describe.configure({ mode: 'serial' });

test.beforeAll(async ({ browser }) => {
  for (const w of Object.keys({ owner1: 1, admin1: 1, member1: 1, siteadmin: 1, outsider: 1 }) as (keyof typeof pages)[]) {
    pages[w] = await browser.newPage();
    await signIn(pages[w], w);
    ids[w] = (await me(pages[w])).id;
    toks[w] = await timeToken(pages[w]);
  }
});

test.afterEach(async () => {
  await resetClock(pages.siteadmin, toks.siteadmin);
});

/** A call as this user through their token: safe while the clock is moved. */
const as = (w: keyof typeof pages, method: string, path: string, body?: unknown) => bearer(pages[w], toks[w], method, path, body);

async function team(archived = false) {
  const key = unique('l');
  expectProblem(await call(pages.owner1, 'POST', '/v1/projects', { name: `Lifecycle ${key}`, key }), 201);
  expectProblem(await call(pages.owner1, 'POST', `/v1/projects/${key}/members`, { handle: 'admin1', role: 'admin' }), 201);
  expectProblem(await call(pages.owner1, 'POST', `/v1/projects/${key}/members`, { handle: 'member1', role: 'member' }), 201);
  if (archived) expectProblem(await call(pages.owner1, 'POST', `/v1/projects/${key}/archive`), 200);
  return key;
}

async function notices(w: keyof typeof pages) {
  return ((await as(w, 'GET', '/v1/me/notifications')).body.items as { text: string }[]).map((n) => n.text);
}

test('AC-1.6.1 an archived project is readable by every role, writable by none, tokens included (rule; content half carried to M3/M4)', async () => {
  const key = await team();
  const t = (await call(pages.admin1, 'POST', '/v1/me/tokens', { name: unique('t'), access: 'read_write', allProjects: true })).body.secret;
  const admin = pages.admin1;
  await admin.goto(p(`/${key}/settings/lifecycle`));
  await admin.getByRole('button', { name: 'Archive project' }).click();
  await expect(admin.getByText('This project is archived and read-only.')).toBeVisible();

  for (const w of ['owner1', 'admin1', 'member1'] as const) expectProblem(await call(pages[w], 'GET', `/v1/projects/${key}`), 200);
  expectProblem(await call(pages.owner1, 'PATCH', `/v1/projects/${key}`, { name: 'Nope' }), 409, 'project.archived');
  expectProblem(await bearer(admin, t, 'PATCH', `/v1/projects/${key}`, { name: 'Nope' }), 409, 'project.archived');
  expectProblem(await call(pages.owner1, 'PUT', `/v1/projects/${key}/gates/1`, { ownerUserId: ids.member1 }), 409, 'project.archived');
});

test('AC-1.6.2 owner1 restores an archived project with its members and keys', async () => {
  const key = await team(true);
  const owner = pages.owner1;
  await owner.goto(p(`/${key}/settings/lifecycle`));
  await owner.getByRole('button', { name: 'Restore project' }).click();
  await expect(owner.getByText('Restored', { exact: true })).toBeVisible();
  const project = (await call(owner, 'GET', `/v1/projects/${key}`)).body;
  expect(project.state).toBe('active');
  expect((await call(owner, 'GET', `/v1/projects/${key}/members`)).body.items).toHaveLength(3);
  expectProblem(await call(owner, 'PATCH', `/v1/projects/${key}`, { name: 'Writable' }), 200);
});

test('AC-1.6.3 an active project cannot be deleted', async () => {
  const key = await team();
  const r = await call(pages.owner1, 'POST', `/v1/projects/${key}/delete`, { confirmKey: key });
  expectProblem(r, 409, 'project.not_archived');
  expect(r.body.detail).toBe('Archive the project first');
});

test('AC-1.6.4 a mistyped key changes nothing', async () => {
  const key = await team(true);
  const owner = pages.owner1;
  await owner.goto(p(`/${key}/settings/lifecycle`));
  await owner.getByRole('button', { name: 'Delete project' }).click();
  const dialog = owner.getByRole('dialog');
  await dialog.getByLabel('Project key').fill(key.slice(0, -1));
  await expect(dialog.getByRole('button', { name: 'Delete project' })).toBeDisabled();
  expectProblem(await call(owner, 'POST', `/v1/projects/${key}/delete`, { confirmKey: key.slice(0, -1) }), 422, 'confirm.mismatch');
  expect((await call(owner, 'GET', `/v1/projects/${key}`)).body.state).toBe('archived');
});

test('AC-1.6.5 typing the key sets it for deletion: hidden from all but Owners and site admins', async () => {
  const key = await team(true);
  const owner = pages.owner1;
  await owner.goto(p(`/${key}/settings/lifecycle`));
  await owner.getByRole('button', { name: 'Delete project' }).click();
  const dialog = owner.getByRole('dialog');
  await dialog.getByLabel('Project key').fill(key);
  await dialog.getByRole('button', { name: 'Delete project' }).click();
  await expect(owner.getByText(/set for deletion and will be erased/)).toBeVisible();

  expectProblem(await call(pages.admin1, 'GET', `/v1/projects/${key}`), 404);
  expectProblem(await call(pages.member1, 'GET', `/v1/projects/${key}`), 404);
  expectProblem(await call(pages.siteadmin, 'GET', `/v1/projects/${key}`), 200);
  const listed = (await call(pages.admin1, 'GET', '/v1/projects?archived=true')).body.items as { key: string }[];
  expect(listed.map((x) => x.key)).not.toContain(key);
});

test('AC-1.6.6 on day 6 siteadmin cancels the deletion', async () => {
  const key = await team(true);
  expectProblem(await call(pages.owner1, 'POST', `/v1/projects/${key}/delete`, { confirmKey: key }), 200);
  await advance(pages.siteadmin, toks.siteadmin, 'P6D');
  await runJob(pages.siteadmin, toks.siteadmin, 'project-purge');
  const r = await as('siteadmin', 'POST', `/v1/projects/${key}/cancel-deletion`);
  expectProblem(r, 200);
  expect(r.body.state).toBe('archived');
  expectProblem(await as('member1', 'GET', `/v1/projects/${key}`), 200);
});

test('AC-1.6.7 to AC-1.6.9 after 7 days the purge erases it, every Owner was warned, and the key stays reserved', async () => {
  const key = await team();
  expectProblem(await call(pages.owner1, 'PATCH', `/v1/projects/${key}/members/${ids.admin1}`, { role: 'owner' }), 200);
  expectProblem(await call(pages.owner1, 'POST', `/v1/projects/${key}/archive`), 200);
  expectProblem(await call(pages.owner1, 'POST', `/v1/projects/${key}/delete`, { confirmKey: key }), 200);

  // the bell shows the notices
  await pages.owner1.goto(p('/'));
  await pages.owner1.getByRole('button', { name: /Notifications, \d+ unread/ }).click();
  await expect(pages.owner1.getByText(new RegExp(`${key}.*set for deletion`))).toBeVisible();

  // AC-1.6.9: both Owners heard of the archive and the deletion, and on day 6 that it goes tomorrow
  await advance(pages.siteadmin, toks.siteadmin, 'P6DT1H');
  await runJob(pages.siteadmin, toks.siteadmin, 'purge-warning');
  for (const w of ['owner1', 'admin1'] as const) {
    const n = await notices(w);
    expect(n.some((t) => t.includes(key) && t.includes('archived'))).toBe(true);
    expect(n.some((t) => t.includes(key) && t.includes('deletion'))).toBe(true);
    expect(n.some((t) => t.includes(key) && t.includes('erased tomorrow'))).toBe(true);
  }
  expect((await notices('member1')).some((t) => t.includes(key))).toBe(false);

  // AC-1.6.7: day 7, the purge job erases it (its docs, stories and files arrive in M3/M4; memberships and gates go now)
  await advance(pages.siteadmin, toks.siteadmin, 'P1D');
  await runJob(pages.siteadmin, toks.siteadmin, 'project-purge');
  expectProblem(await as('owner1', 'GET', `/v1/projects/${key}`), 404);
  expectProblem(await as('siteadmin', 'GET', `/v1/projects/${key}`), 404);

  // AC-1.6.8: 30 days later the key is still reserved
  await advance(pages.siteadmin, toks.siteadmin, 'P30D');
  await runJob(pages.siteadmin, toks.siteadmin, 'key-release');
  expectProblem(await as('outsider', 'POST', '/v1/projects', { name: 'Reuse', key }), 422, 'key.reserved');
});
