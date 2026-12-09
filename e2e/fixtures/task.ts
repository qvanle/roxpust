import { type Browser, type Page } from '@playwright/test';
import { signIn } from './accounts';
import { call, expectProblem, unique } from './api';

/** Fixed IDs from deploy/dev/seed/004-task.sql. */
export const SPRINT = {
  cycle14: '50000000-0000-4000-8000-000000000014',
  cycle15: '50000000-0000-4000-8000-000000000015',
  cycle20: '50000000-0000-4000-8000-000000000020',
};
export const READY_UNASSIGNED = '55000000-0000-4000-8000-000000000001';
export const LABEL = { infra: '51000000-0000-4000-8000-000000000001', docs: '51000000-0000-4000-8000-000000000002' };
export const STORY = (n: number) => `52000000-0000-4000-8000-0000000000${String(n).padStart(2, '0')}`;

export const STATUSES = ['idea', 'refining', 'ready', 'specifying', 'implementing', 'review', 'done'] as const;
export type Status = (typeof STATUSES)[number];

/** Who owns the gate into each status in alpha (AC-3 fixtures): owner1 3 and 6, admin1 2 and 4, member1 5. */
const GATE_OWNER: Record<Status, 'owner1' | 'admin1' | 'member1' | null> = {
  idea: null, refining: 'admin1', ready: 'owner1', specifying: 'admin1', implementing: 'member1', review: 'member1', done: 'owner1',
};

export type Team = Record<'owner1' | 'admin1' | 'member1', Page>;

/** Signed-in pages for the three gate owners. */
export async function team(browser: Browser): Promise<Team> {
  const out = {} as Team;
  for (const u of ['owner1', 'admin1', 'member1'] as const) {
    const page = await (await browser.newContext()).newPage();
    await signIn(page, u);
    out[u] = page;
  }
  return out;
}

export async function closeTeam(t: Team) {
  for (const page of Object.values(t)) await page.context().close();
}

/** A new story in alpha, walked to `status` by each gate's owner, so every step is self-approved. */
export async function storyAt(t: Team, status: Status, extra: Record<string, unknown> = {}): Promise<{ id: string; ref: string; title: string }> {
  const r = await call(t.member1, 'POST', '/v1/projects/alpha/stories', { title: unique('Story '), ...extra });
  expectProblem(r, 201);
  for (const st of STATUSES.slice(1, STATUSES.indexOf(status) + 1)) {
    expectProblem(await call(t[GATE_OWNER[st]!], 'POST', `/v1/projects/alpha/stories/${r.body.ref}/move`, { toStatus: st }), 200);
  }
  return r.body;
}
