import { expect, test, type Page } from '@playwright/test';
import { me, p, signIn } from '../fixtures/accounts';
import { bearer, call, expectProblem, unique, type Res } from '../fixtures/api';

// AC-1.5: membership and the role matrix. Each scenario runs on a fresh project shaped like alpha
// (owner1 Owner, admin1 Admin, member1 Member, guest1 Guest), so the fixtures stay as they are.

const WHO = ['owner1', 'admin1', 'member1', 'guest1', 'siteadmin', 'outsider'] as const;
type Who = (typeof WHO)[number];
const pages = {} as Record<Who, Page>;
const ids = {} as Record<Who | 'sam', string>;

test.describe.configure({ mode: 'serial' });

test.beforeAll(async ({ browser }) => {
  for (const w of WHO) {
    pages[w] = await browser.newPage();
    await signIn(pages[w], w);
    ids[w] = (await me(pages[w])).id;
  }
  const users = (await call(pages.siteadmin, 'GET', '/v1/admin/users')).body.items as { id: string; handle: string }[];
  ids.sam = users.find((u) => u.handle === 'sam')!.id;
});

/** A project like alpha; returns its key. */
async function alphaLike() {
  const key = unique('m');
  expectProblem(await call(pages.owner1, 'POST', '/v1/projects', { name: `Matrix ${key}`, key }), 201);
  for (const [w, role] of [['admin1', 'admin'], ['member1', 'member'], ['guest1', 'guest']] as const) {
    expectProblem(await call(pages.owner1, 'POST', `/v1/projects/${key}/members`, { handle: w, role }), 201);
  }
  return key;
}

type Row = { ac: string; action: string; allowed: Who[]; run: (who: Who, key: string) => Promise<Res> };
const ROWS: Row[] = [
  { ac: 'AC-1.5.10', action: 'read the project', allowed: ['owner1', 'admin1', 'member1', 'guest1', 'siteadmin'],
    run: (w, k) => call(pages[w], 'GET', `/v1/projects/${k}`) },
  { ac: 'AC-1.5.13', action: 'add a Member or Guest', allowed: ['owner1', 'admin1'],
    run: (w, k) => call(pages[w], 'POST', `/v1/projects/${k}/members`, { handle: 'sam', role: 'guest' }) },
  { ac: 'AC-1.5.13', action: 'remove a Member', allowed: ['owner1', 'admin1'],
    run: async (w, k) => {
      // someone other than the caller: removing oneself is leaving, which anyone may do (AC-1.5.4)
      expectProblem(await call(pages.owner1, 'POST', `/v1/projects/${k}/members`, { handle: 'sam', role: 'member' }), 201);
      return call(pages[w], 'DELETE', `/v1/projects/${k}/members/${ids.sam}`);
    } },
  { ac: 'AC-1.5.14', action: 'add an Admin', allowed: ['owner1', 'admin1'],
    run: (w, k) => call(pages[w], 'POST', `/v1/projects/${k}/members`, { handle: 'sam', role: 'admin' }) },
  { ac: 'AC-1.5.14', action: 're-role an Admin', allowed: ['owner1', 'admin1'],
    run: (w, k) => call(pages[w], 'PATCH', `/v1/projects/${k}/members/${ids.admin1}`, { role: 'member' }) },
  { ac: 'AC-1.5.15', action: 'make an Owner', allowed: ['owner1'],
    run: (w, k) => call(pages[w], 'PATCH', `/v1/projects/${k}/members/${ids.member1}`, { role: 'owner' }) },
  { ac: 'AC-1.5.16', action: 'rename the project', allowed: ['owner1', 'admin1'],
    run: (w, k) => call(pages[w], 'PATCH', `/v1/projects/${k}`, { name: `Renamed by ${w}` }) },
  { ac: 'AC-1.5.16', action: 'change the key', allowed: ['owner1', 'admin1'],
    run: (w, k) => call(pages[w], 'PATCH', `/v1/projects/${k}`, { key: unique('k') }) },
  { ac: 'AC-1.5.17', action: 'archive', allowed: ['owner1', 'admin1', 'siteadmin'],
    run: (w, k) => call(pages[w], 'POST', `/v1/projects/${k}/archive`) },
  { ac: 'AC-1.5.17', action: 'restore', allowed: ['owner1', 'admin1', 'siteadmin'],
    run: async (w, k) => {
      expectProblem(await call(pages.owner1, 'POST', `/v1/projects/${k}/archive`), 200);
      return call(pages[w], 'POST', `/v1/projects/${k}/restore`);
    } },
  { ac: 'AC-1.5.18', action: 'delete when archived', allowed: ['owner1', 'siteadmin'],
    run: async (w, k) => {
      expectProblem(await call(pages.owner1, 'POST', `/v1/projects/${k}/archive`), 200);
      return call(pages[w], 'POST', `/v1/projects/${k}/delete`, { confirmKey: k });
    } },
  { ac: 'AC-1.5.19', action: 'list every project on the site', allowed: ['siteadmin'],
    run: (w) => call(pages[w], 'GET', '/v1/admin/projects') },
  { ac: 'AC-1.5.20', action: 'make a site admin or disable a user', allowed: ['siteadmin'],
    run: (w) => call(pages[w], 'PATCH', `/v1/admin/users/${ids.sam}`, { siteAdmin: false, disabled: false }) },
];

for (const row of ROWS) {
  test(`${row.ac} ${row.action}: allowed for ${row.allowed.join(', ')}, refused for the rest`, async () => {
    for (const w of WHO) {
      const key = await alphaLike();
      const r = await row.run(w, key);
      const projectScoped = !row.action.startsWith('list every') && !row.action.startsWith('make a site');
      if (row.allowed.includes(w)) expect(r.status, `${w}: ${JSON.stringify(r.body)}`).toBeLessThan(300);
      else if (w === 'outsider' && projectScoped) expect(r.status, `${w} gets no hint the project exists`).toBe(404);
      else expectProblem(r, 403, 'role.forbidden');
    }
  });
}

test('AC-1.5.11 and AC-1.5.12 comment and edit rows: rule half checked, content half carried to M3/M4', async () => {
  test.skip(true, 'Docs, stories and comments arrive in M3/M4; AccessServiceTest checks COMMENT and EDIT_CONTENT per role');
});

test('AC-1.5.1 adding member1 again is refused and says so', async () => {
  const key = await alphaLike();
  const r = await call(pages.admin1, 'POST', `/v1/projects/${key}/members`, { handle: 'member1', role: 'guest' });
  expectProblem(r, 409, 'member.exists');
  expect(r.body.detail).toContain('already in this project');
});

test('AC-1.5.2 the only Owner cannot demote themselves', async () => {
  const key = await alphaLike();
  const r = await call(pages.owner1, 'PATCH', `/v1/projects/${key}/members/${ids.owner1}`, { role: 'admin' });
  expectProblem(r, 422, 'owner.last');
  expect(r.body.detail).toBe('A project needs at least one Owner');
});

test('AC-1.5.3 a site admin cannot remove the only Owner', async () => {
  const key = await alphaLike();
  expectProblem(await call(pages.siteadmin, 'DELETE', `/v1/projects/${key}/members/${ids.owner1}`), 422, 'owner.last');
});

test('AC-1.5.4 member1 leaves from Settings → Members', async () => {
  const key = await alphaLike();
  const page = pages.member1;
  await page.goto(p(`/${key}/settings/members`));
  await page.getByRole('button', { name: 'Leave project' }).click();
  // home opens the project visited last (AC-1.4.10), which is no longer this one
  await expect(page).not.toHaveURL(new RegExp(`/${key}(/|$)`));
  expectProblem(await call(page, 'GET', `/v1/projects/${key}`), 404);
  const mine = (await call(page, 'GET', '/v1/projects')).body.items as { key: string }[];
  expect(mine.map((x) => x.key)).not.toContain(key);
});

test('AC-1.5.5 owner1 leaves once admin1 is an Owner too', async () => {
  const key = await alphaLike();
  expectProblem(await call(pages.owner1, 'PATCH', `/v1/projects/${key}/members/${ids.admin1}`, { role: 'owner' }), 200);
  expectProblem(await call(pages.owner1, 'DELETE', `/v1/projects/${key}/members/${ids.owner1}`), 204);
  expect((await call(pages.admin1, 'GET', `/v1/projects/${key}`)).body.role).toBe('owner');
});

test('AC-1.5.6 a demoted user\'s token loses the demoted rights at once (rule; content half carried to M3/M4)', async () => {
  const key = await alphaLike();
  // M2 has no content writes, so the nearest write is an Admin's: renaming. admin1's token renames, then cannot.
  const t = (await call(pages.admin1, 'POST', '/v1/me/tokens', { name: unique('t'), access: 'read_write', allProjects: true })).body.secret;
  expectProblem(await bearer(pages.admin1, t, 'PATCH', `/v1/projects/${key}`, { name: 'As Admin' }), 200);
  expectProblem(await call(pages.owner1, 'PATCH', `/v1/projects/${key}/members/${ids.admin1}`, { role: 'guest' }), 200);
  expectProblem(await bearer(pages.admin1, t, 'PATCH', `/v1/projects/${key}`, { name: 'As Guest' }), 403, 'role.forbidden');
});

test('AC-1.5.7 a removed member\'s token loses the project (rule; content half carried to M3/M4)', async () => {
  const key = await alphaLike();
  const t = (await call(pages.member1, 'POST', '/v1/me/tokens', { name: unique('t'), access: 'read_write', allProjects: true })).body.secret;
  expectProblem(await bearer(pages.member1, t, 'GET', `/v1/projects/${key}`), 200);
  expectProblem(await call(pages.admin1, 'DELETE', `/v1/projects/${key}/members/${ids.member1}`), 204);
  expectProblem(await bearer(pages.member1, t, 'GET', `/v1/projects/${key}`), 404);
});

test('AC-1.5.8 guest1 sees every member with name, handle, role and when added', async () => {
  const key = await alphaLike();
  const page = pages.guest1;
  await page.goto(p(`/${key}/settings/members`));
  const rows = page.getByRole('table', { name: 'Members' }).getByRole('row');
  await expect(rows).toHaveCount(5);   // a header and 4 members
  await expect(page.getByRole('row', { name: /Adam Admin.*@admin1.*Admin/ })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Add people' })).toHaveCount(0);
});

test('AC-1.5.9 adding, re-roling and removing outsider leaves three audit entries', async () => {
  const key = await alphaLike();
  expectProblem(await call(pages.admin1, 'POST', `/v1/projects/${key}/members`, { handle: 'outsider', role: 'member' }), 201);
  expectProblem(await call(pages.admin1, 'PATCH', `/v1/projects/${key}/members/${ids.outsider}`, { role: 'guest' }), 200);
  expectProblem(await call(pages.admin1, 'DELETE', `/v1/projects/${key}/members/${ids.outsider}`), 204);
  const audit = (await call(pages.owner1, 'GET', `/v1/projects/${key}/audit?limit=10`)).body.items as { action: string; actor?: { handle: string }; targetId?: string; data?: Record<string, string> }[];
  const mine = audit.filter((a) => a.targetId === ids.outsider);
  expect(mine.map((a) => a.action)).toEqual(['member.removed', 'member.role_changed', 'member.added']);
  expect(mine[1].data).toMatchObject({ from: 'member', to: 'guest' });
  expect(mine.every((a) => a.actor?.handle === 'admin1')).toBe(true);
});
