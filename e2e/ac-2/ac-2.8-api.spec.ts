import { expect, request, test, type Browser, type Page } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
import { call, expectProblem, unique } from '../fixtures/api';

// AC-2.4.5 and AC-2.8.7: a write through the API lands in an open editor at once, as the token's owner, "via token".
// The API-only rows of AC-2.8 are in MarkdownApiIT; AC-2.8.5 (the roxctl suite) is pending its FR doc.

const saved = (page: Page) => page.locator('[role="status"]', { hasText: /^Saved$/ });
const docsPath = '/v1/projects/alpha/docs';

async function as(browser: Browser, user: string) {
  const page = await (await browser.newContext()).newPage();
  await signIn(page, user);
  return page;
}

/** member1's token named `name`: an older one of that name is revoked first, so the name is free. */
async function tokenNamed(page: Page, name: string) {
  const list = await call(page, 'GET', '/v1/me/tokens');
  for (const t of list.body.items ?? []) if (t.name === name) expectProblem(await call(page, 'DELETE', `/v1/me/tokens/${t.id}`), 204);
  const r = await call(page, 'POST', '/v1/me/tokens', { name, access: 'read_write', allProjects: true });
  expectProblem(r, 201);
  return r.body.secret as string;
}

/** A Markdown read and merged write with a token, from a client with no cookies. */
async function markdown(page: Page, token: string, method: 'GET' | 'PUT', id: string, body?: string, etag?: string) {
  const ctx = await request.newContext();
  try {
    const r = await ctx.fetch(new URL(p(`/api${docsPath}/${id}${method === 'PUT' ? '/content' : ''}`), page.url()).toString(), {
      method,
      headers: {
        Authorization: `Bearer ${token}`,
        Accept: method === 'GET' ? 'text/markdown' : 'application/json',
        ...(body !== undefined ? { 'Content-Type': 'text/markdown' } : {}),
        ...(etag ? { 'If-Match': etag } : {}),
      },
      data: body,
    });
    return { status: r.status(), text: await r.text(), etag: r.headers()['etag'] };
  } finally {
    await ctx.dispose();
  }
}

test('AC-2.4.5 AC-2.8.7 a token named ci writes a paragraph; the open editor shows it at once, and history says via token ci', async ({ browser }) => {
  const member = await as(browser, 'member1');
  const r = await call(member, 'POST', docsPath, { root: 'free', title: unique('Notes '), markdown: 'weekly sync notes\n' });
  expectProblem(r, 201);
  const doc = r.body as { id: string; slug: string };
  const token = await tokenNamed(member, 'ci');

  const admin = await as(browser, 'admin1');
  await admin.goto(p(`/alpha/wiki/${doc.slug}`));
  await expect(saved(admin)).toBeVisible();
  const ed = admin.getByRole('textbox', { name: 'Doc content' });
  await expect(ed.locator('p')).toHaveText(['weekly sync notes']);

  const read = await markdown(member, token, 'GET', doc.id);
  expect(read.status).toBe(200);
  const t0 = Date.now();
  const w = await markdown(member, token, 'PUT', doc.id, `${read.text}\nWritten by CI.\n`, read.etag);
  expect(w.status, w.text).toBe(200);
  await expect(ed.locator('p')).toHaveText(['weekly sync notes', 'Written by CI.'], { timeout: 3_000 });
  expect(Date.now() - t0).toBeLessThan(3_000);

  // the change is member1's, through the token
  await admin.reload();
  const props = admin.getByRole('definition').filter({ hasText: 'via token ci' });
  await expect(props).toContainText('Mai Member via token ci');
  await admin.getByRole('button', { name: 'More actions' }).click();
  await admin.getByRole('menuitem', { name: 'Activity' }).click();
  await expect(admin.getByRole('list', { name: 'Activity' })).toContainText('Mai Member via token ci wrote its content through the API');
  await member.context().close();
  await admin.context().close();
});
