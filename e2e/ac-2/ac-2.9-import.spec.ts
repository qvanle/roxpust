import { expect, test, type Browser, type Page } from '@playwright/test';
import { me, p, signIn } from '../fixtures/accounts';
import { call, expectProblem } from '../fixtures/api';
import { BAD_GUARD, OUTLINE_EXPORT, PLAIN, zip } from '../fixtures/imports';
import { DOC, docRow, tree } from '../fixtures/wiki';

// AC-2.9 Markdown import (FR-2.9). The .zip fixtures are built in fixtures/imports.ts. Each import adds new docs to the
// shared seed, so checks follow the docs this run made (by the ids in the result), not titles alone.

async function as(browser: Browser, user: string) {
  const page = await (await browser.newContext()).newPage();
  await page.setViewportSize({ width: 1400, height: 1000 });
  await signIn(page, user, '/alpha/wiki');
  return page;
}

/** Opens Import Markdown… from a row's or an area's menu, picks the file and previews it. */
async function previewImport(page: Page, menu: string, name: string, buffer: Buffer) {
  await page.getByRole('button', { name: menu, exact: true }).first().click();
  await page.getByRole('menuitem', { name: 'Import Markdown…' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByLabel('Markdown or .zip file').setInputFiles({ name, mimeType: name.endsWith('.zip') ? 'application/zip' : 'text/markdown', buffer });
  await dialog.getByRole('button', { name: 'Preview' }).click();
  return dialog;
}

async function upload(page: Page, name: string, buffer: Buffer, fields: Record<string, string>) {
  const csrf = (await me(page)).csrfToken;
  const r = await page.request.post(p('/api/v1/projects/alpha/imports'), {
    headers: { 'X-CSRF-Token': csrf }, multipart: { kind: 'markdown', ...fields, file: { name, mimeType: 'application/zip', buffer } },
  });
  return { status: r.status(), body: await r.json() };
}

const childTitles = async (page: Page, id: string) =>
  ((await call(page, 'GET', '/v1/projects/alpha/docs/tree')).body.items as { parentId?: string; title: string }[])
    .filter((n) => n.parentId === id).map((n) => n.title).sort();

test('AC-2.9.1 member1 imports one .md file under Notes: one child doc with its content', async ({ browser }) => {
  const member = await as(browser, 'member1');
  const before = await childTitles(member, DOC.notes);
  const dialog = await previewImport(member, 'Actions for Notes', 'Meeting 9.md', Buffer.from('# Meeting 9\n\nWe agreed on the rota.\n'));
  await expect(dialog.getByRole('list', { name: 'Docs to create' }).getByRole('listitem')).toHaveText(['Meeting 9']);
  await dialog.getByRole('button', { name: 'Import 1 doc' }).click();
  await dialog.getByRole('list', { name: 'Imported docs' }).getByRole('link', { name: 'Meeting 9' }).click();
  await expect(member.getByRole('heading', { level: 1, name: 'Meeting 9' })).toBeVisible();
  await expect(member.getByRole('textbox', { name: 'Doc content' })).toContainText('We agreed on the rota.');
  expect(await childTitles(member, DOC.notes)).toEqual([...before, 'Meeting 9'].sort());
  await member.context().close();
});

test('AC-2.9.5 AC-2.9.2 AC-2.9.3 AC-2.9.7 outline-export.zip under Free area: a preview of 12 docs, then the tree with images and links', async ({ browser }) => {
  const member = await as(browser, 'member1');
  const count = async () => ((await call(member, 'GET', '/v1/projects/alpha/docs/tree')).body.items as unknown[]).length;
  const before = await count();
  const dialog = await previewImport(member, 'Actions for Free area', 'outline-export.zip', zip(OUTLINE_EXPORT));
  // AC-2.9.5: the preview lists 12 docs, and nothing exists yet
  await expect(dialog.getByRole('list', { name: 'Docs to create' }).getByRole('listitem')).toHaveCount(12);
  await expect(dialog.getByRole('list', { name: 'Broken links' })).toContainText('../Missing.md');
  expect(await count()).toBe(before);
  await dialog.getByRole('button', { name: 'Import 12 docs' }).click();
  const made = dialog.getByRole('list', { name: 'Imported docs' }).getByRole('link');
  await expect(made).toHaveCount(12);
  expect(await count()).toBe(before + 12);
  // AC-2.9.7: the broken link is listed in the result too
  await expect(dialog.getByRole('list', { name: 'Broken links' })).toContainText('Guides/Setup.md: ../Missing.md');

  // AC-2.9.3 and AC-2.9.2: Ops.md is the Ops doc's body; its folder's files are its children; images are inline
  await made.filter({ hasText: /^Ops$/ }).click();
  await expect(member.getByRole('heading', { level: 1, name: 'Ops' })).toBeVisible();
  await expect(member.getByRole('textbox', { name: 'Doc content' })).toContainText('Everything we run.');
  const opsId = (await call(member, 'GET', `/v1/projects/alpha/docs/${member.url().split('/').pop()}`)).body.id as string;
  expect(await childTitles(member, opsId)).toEqual(['Disks', 'On-call', 'Runbook A']);
  const disks = docRow(tree(member, 'Free area'), 'Disks').last();
  await member.getByRole('button', { name: 'Expand Ops' }).last().click();
  await disks.getByRole('link').click();
  const ed = member.getByRole('textbox', { name: 'Doc content' });
  const images = ed.locator('img');
  await expect(images).toHaveCount(2);
  await expect.poll(() => images.first().evaluate((i: HTMLImageElement) => i.naturalWidth)).toBe(1);
  // AC-2.9.7: a link between imported files opens the new doc
  await ed.getByText('Style', { exact: false }).first().click();
  await expect(member.getByRole('heading', { level: 1, name: 'Style' })).toBeVisible();
  await member.context().close();
});

test('AC-2.9.4 plain free docs under Plan 4 are refused by the guard; under Free area the same .zip imports', async ({ browser }) => {
  const member = await as(browser, 'member1');
  // the tree remembers what each user left open, so open only what is closed
  for (const name of ['Reliability', 'Self-serve ops', 'Runbooks']) {
    const chain = tree(member, 'Chain');
    await expect(chain.getByRole('button', { name: new RegExp(`^(Expand|Collapse) ${name}$`) }).first()).toBeVisible();
    const expand = chain.getByRole('button', { name: `Expand ${name}`, exact: true });
    if (await expand.count()) await expand.first().click();
  }
  const dialog = await previewImport(member, 'Actions for Plan 4', 'plain.zip', zip(PLAIN));
  await expect(dialog.getByRole('list', { name: 'Refused' })).toContainText('One.md: A free doc must sit in the free area');
  await expect(dialog.getByRole('button', { name: 'Import 2 docs' })).toBeDisabled();
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  const ok = await upload(member, 'plain.zip', zip(PLAIN), { root: 'free' });
  expect(ok.status).toBe(201);
  expect(ok.body.refusals).toEqual([]);
  expectProblem(await call(member, 'POST', `/v1/projects/alpha/imports/${ok.body.id}/commit`, {}), 200);
  await member.context().close();
});

test('AC-2.9.6 member1 imports bad-guard.zip and confirms: nothing is written, and the refused file is named', async ({ browser }) => {
  const member = await as(browser, 'member1');
  const dialog = await previewImport(member, 'Actions for Free area', 'bad-guard.zip', zip(BAD_GUARD));
  await expect(dialog.getByRole('alert')).toContainText('Bad.md: A pillar must sit at the chain root');
  await expect(dialog.getByRole('button', { name: 'Import 2 docs' })).toBeDisabled();
  // confirming through the API anyway writes nothing and names the file
  const start = await upload(member, 'bad-guard.zip', zip(BAD_GUARD), { root: 'free' });
  const r = await call(member, 'POST', `/v1/projects/alpha/imports/${start.body.id}/commit`, {});
  expectProblem(r, 422, 'import.refused');
  expect(r.body.detail).toContain('Bad.md');
  const titles = ((await call(member, 'GET', '/v1/projects/alpha/docs/tree')).body.items as { title: string }[]).map((n) => n.title);
  expect(titles).not.toContain('Good');
  await member.context().close();
});

test('AC-2.9.8 front matter title "Runbook A" and type free set the imported doc\'s title', async ({ browser }) => {
  const member = await as(browser, 'member1');
  const dialog = await previewImport(member, 'Actions for Free area', 'runbook-a.md', Buffer.from(OUTLINE_EXPORT['Ops/runbook-a.md'] as string));
  await expect(dialog.getByRole('list', { name: 'Docs to create' }).getByRole('listitem')).toHaveText(['Runbook A']);
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  await member.context().close();
});

test('AC-2.9.9 guest1 tries to import: refused', async ({ browser }) => {
  const guest = await as(browser, 'guest1');
  const r = await upload(guest, 'plain.zip', zip(PLAIN), { root: 'free' });
  expect(r.status).toBe(403);
  expect(r.body.code).toBe('role.forbidden');
  await guest.context().close();
});
