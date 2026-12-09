import { expect, test, type Browser, type Locator, type Page } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
import { advance, bearer, call, expectProblem, resetClock, runJob, timeToken, unique } from '../fixtures/api';

// AC-2.5: versions, compare, restore, snapshots, archive, Trash and links to docs that left the tree. Each test makes
// its own "Notes" (and "Meeting 1" under it), so the seeded pair stays for the other suites. AC-2.5.1, 2.5.5, 2.5.6 and
// 2.5.12 are API rows (HistoryIT, WikiGuardIT); the job rows 2.5.7, 2.5.8 and 2.5.13 run in ops mode below.

const mode = process.env.ROX_E2E_CONFIG ?? '';
const saved = (page: Page) => page.locator('[role="status"]', { hasText: /^Saved$/ });
const docsPath = '/v1/projects/alpha/docs';

async function as(browser: Browser, user: string) {
  const page = await (await browser.newContext()).newPage();
  await signIn(page, user);
  return page;
}

async function newDoc(page: Page, markdown: string, parentId?: string, title = unique('Notes ')) {
  const body = { title, ...(markdown ? { markdown } : {}), ...(parentId ? { parentId } : { root: 'free' }) };
  const r = await call(page, 'POST', docsPath, body);
  expectProblem(r, 201);
  return r.body as { id: string; slug: string; title: string };
}

async function saveVersion(page: Page, id: string, name: string) {
  const r = await call(page, 'POST', `${docsPath}/${id}/versions`, { name });
  expectProblem(r, 201);
  return r.body as { id: string };
}

async function open(page: Page, slug: string): Promise<Locator> {
  await page.goto(p(`/alpha/wiki/${slug}`));
  await expect(saved(page)).toBeVisible();
  return page.getByRole('textbox', { name: 'Doc content' });
}

const drawer = (page: Page, name: string) => page.getByRole('dialog', { name });
/** The doc's ⋯ menu holds every action but Versions. */
async function more(page: Page) {
  await page.getByRole('button', { name: 'More actions' }).click();
  return page.getByRole('menu', { name: 'More actions' });
}
const free = (page: Page) => page.getByRole('tree', { name: 'Free area' });

test('AC-2.5.2 a Guest lists versions newest first and opens one read-only', async ({ browser }) => {
  const member = await as(browser, 'member1');
  const d = await newDoc(member, 'first draft\n');
  for (const n of ['One', 'Two', 'Three']) await saveVersion(member, d.id, n);
  const guest = await as(browser, 'guest1');
  await open(guest, d.slug);
  await guest.getByRole('button', { name: 'Versions' }).click();
  const list = drawer(guest, 'Versions').getByRole('list', { name: 'Versions' });
  await expect(list.locator('li strong')).toHaveText(['Three', 'Two', 'One']);
  await list.getByRole('button', { name: /^One/ }).click();
  const view = drawer(guest, 'Versions').getByRole('region', { name: 'Version One' });
  await expect(view).toContainText('first draft');
  await expect(view.getByRole('button', { name: 'Restore' })).toHaveCount(0);
  await guest.keyboard.press('Escape');
  await expect(drawer(guest, 'Versions')).toHaveCount(0);
  await expect((await more(guest)).getByRole('menuitem', { name: 'Save a named version' })).toHaveCount(0);
  await member.context().close();
  await guest.context().close();
});

test('AC-2.5.3 comparing version 1 with the live doc marks added and removed text', async ({ browser }) => {
  const member = await as(browser, 'member1');
  const d = await newDoc(member, 'notes from weekly sync\n');
  await saveVersion(member, d.id, 'Version 1');
  const ed = await open(member, d.slug);
  await ed.locator('p').first().dblclick({ position: { x: 1, y: 8 } });   // "notes"
  await member.keyboard.type('minutes');
  await expect(saved(member)).toBeVisible();
  await saveVersion(member, d.id, 'Version 2');
  await member.getByRole('button', { name: 'Versions' }).click();
  const dr = drawer(member, 'Versions');
  await dr.getByRole('checkbox', { name: 'Compare Version 1' }).check();
  await dr.getByRole('button', { name: 'Compare with live' }).click();
  const cmp = dr.getByRole('region', { name: 'Compare' });
  await expect(cmp.locator('del')).toHaveText(['notes']);
  await expect(cmp.locator('ins')).toHaveText(['minutes']);
  await member.context().close();
});

test('AC-2.5.4 a restore shows in the other editor at once, and "Before restore" is the newest version', async ({ browser }) => {
  const member = await as(browser, 'member1');
  const d = await newDoc(member, 'the agreed text\n');
  await saveVersion(member, d.id, 'Before review');
  const med = await open(member, d.slug);
  await med.locator('p').first().click();
  await member.keyboard.press(process.platform === 'darwin' ? 'Meta+ArrowRight' : 'End');
  await member.keyboard.type(', then changed');
  await expect(saved(member)).toBeVisible();
  const admin = await as(browser, 'admin1');
  const aed = await open(admin, d.slug);
  await expect(aed.locator('p').first()).toHaveText('the agreed text, then changed');

  await member.getByRole('button', { name: 'Versions' }).click();
  await drawer(member, 'Versions').getByRole('button', { name: /^Before review/ }).click();
  await drawer(member, 'Versions').getByRole('button', { name: 'Restore' }).click();
  await member.getByRole('dialog', { name: 'Restore "Before review"?' }).getByRole('button', { name: 'Restore' }).click();
  const t0 = Date.now();
  await expect(aed.locator('p').first()).toHaveText('the agreed text', { timeout: 3_000 });
  expect(Date.now() - t0).toBeLessThan(3_000);
  await expect(admin.getByText('This doc was restored to an earlier version')).toBeVisible();
  await expect(med.locator('p').first()).toHaveText('the agreed text');
  // the old state is kept
  await member.getByRole('button', { name: 'Versions' }).click();
  await expect(drawer(member, 'Versions').locator('li strong').first()).toHaveText('Before restore');
  // and the doc edits on as usual afterwards
  await aed.locator('p').first().click();
  await admin.keyboard.press(process.platform === 'darwin' ? 'Meta+ArrowRight' : 'End');
  await admin.keyboard.type('!');
  await expect(saved(admin)).toBeVisible();
  await member.keyboard.press('Escape');
  await expect(med.locator('p').first()).toHaveText('the agreed text!');
  await member.context().close();
  await admin.context().close();
});

test('AC-2.5.9 an Admin previews and restores yesterday\'s snapshot after a bad paste; a Member has no Snapshots', async ({ browser }) => {
  const admin = await as(browser, 'admin1');
  const d = await newDoc(admin, 'the runbook steps\n\nstep two\n');
  await runJob(admin, await timeToken(admin), 'doc-snapshot');
  // the bad paste: the whole body replaced
  const ed = await open(admin, d.slug);
  await ed.locator('p').first().click();
  await admin.keyboard.press(process.platform === 'darwin' ? 'Meta+a' : 'Control+a');
  await admin.keyboard.type('oops');
  await expect(saved(admin)).toBeVisible();
  await expect(ed).toHaveText('oops');

  await (await more(admin)).getByRole('menuitem', { name: 'Snapshots' }).click();
  const dr = drawer(admin, 'Snapshots');
  await dr.getByRole('list', { name: 'Snapshots' }).getByRole('button').first().click();
  await expect(dr.getByRole('region', { name: /^Snapshot of/ })).toContainText('the runbook steps');
  await dr.getByRole('button', { name: 'Restore' }).click();
  await admin.getByRole('dialog', { name: /^Restore the snapshot/ }).getByRole('button', { name: 'Restore' }).click();
  await expect(ed.locator('p')).toHaveText(['the runbook steps', 'step two']);
  await admin.getByRole('button', { name: 'Versions' }).click();
  await expect(drawer(admin, 'Versions').locator('li strong').first()).toHaveText('Before restore');

  const member = await as(browser, 'member1');
  await open(member, d.slug);
  await expect(member.getByRole('button', { name: 'Versions' })).toBeVisible();
  await expect((await more(member)).getByRole('menuitem', { name: 'Activity' })).toBeVisible();
  await expect(member.getByRole('menuitem', { name: 'Snapshots' })).toHaveCount(0);
  await member.context().close();
  await admin.context().close();
});

test('AC-2.5.10 archiving Notes takes Meeting 1 with it: out of the tree, read-only, listed in Archive', async ({ browser }) => {
  const member = await as(browser, 'member1');
  const notes = await newDoc(member, 'top\n');
  const meeting = await newDoc(member, 'minutes\n', notes.id, unique('Meeting 1 '));
  await open(member, notes.slug);
  const side = free(member);
  await expect(side.getByRole('link', { name: notes.title })).toBeVisible();
  await (await more(member)).getByRole('menuitem', { name: 'Archive', exact: true }).click();
  await expect(member.getByText('This doc is archived and read-only.')).toBeVisible();
  await expect(side.getByRole('link', { name: notes.title })).toHaveCount(0);
  await expect(side.getByRole('link', { name: meeting.title })).toHaveCount(0);
  await expect(member.getByRole('textbox', { name: 'Doc content' })).toHaveAttribute('contenteditable', 'false');
  await member.goto(p(`/alpha/wiki/${meeting.slug}`));
  await expect(member.getByText('This doc is archived and read-only.')).toBeVisible();
  await member.getByRole('link', { name: 'Archive', exact: true }).click();
  const list = member.getByRole('table', { name: 'Archived docs' });
  await expect(list.getByRole('row', { name: new RegExp(notes.title) })).toContainText('and 1 under it');
  await expect(list.getByRole('link', { name: meeting.title })).toHaveCount(0);
  await member.context().close();
});

test('AC-2.5.11 a Member deletes Notes; an Admin restores it from Trash with Meeting 1, in their place', async ({ browser }) => {
  const member = await as(browser, 'member1');
  const notes = await newDoc(member, 'top\n');
  const meeting = await newDoc(member, 'minutes\n', notes.id, unique('Meeting 1 '));
  await open(member, notes.slug);
  await (await more(member)).getByRole('menuitem', { name: 'Delete…' }).click();
  await member.getByRole('dialog', { name: /^Delete/ }).getByRole('button', { name: 'Move to Trash' }).click();
  await expect(member).toHaveURL(/\/alpha\/wiki\/?$/);
  const side = free(member);
  await expect(side.getByRole('link', { name: notes.title })).toHaveCount(0);
  // a Member cannot open Trash
  await member.getByRole('link', { name: 'Trash', exact: true }).click();
  await expect(member.getByText('Only Owners and Admins open Trash')).toBeVisible();

  const admin = await as(browser, 'admin1');
  await admin.goto(p('/alpha/wiki/-/trash'));
  const row = admin.getByRole('table', { name: 'In Trash' }).getByRole('row', { name: new RegExp(notes.title) });
  await expect(row).toContainText('and 1 under it');
  await row.getByRole('button', { name: `Restore ${notes.title}` }).click();
  await expect(admin).toHaveURL(new RegExp(`/alpha/wiki/${notes.slug}$`));
  const aside = free(admin);
  await expect(aside.getByRole('link', { name: notes.title })).toBeVisible();
  const r = await call(admin, 'GET', `${docsPath}/${meeting.id}`);
  expect(r.body.state).toBe('active');
  expect(r.body.parentId).toBe(notes.id);
  await member.context().close();
  await admin.context().close();
});

test('AC-2.5.14 a link and a chip to Notes read "archived", then "deleted", and never break', async ({ browser }) => {
  const member = await as(browser, 'member1');
  const notes = await newDoc(member, 'top\n');
  const other = await newDoc(member, `See @[${notes.title}](doc:${notes.id}) for more.\n\n:::doc {"project":"alpha","doc":"${notes.id}"}\n:::\n`);
  const ed = await open(member, other.slug);
  const chip = ed.locator('[data-mention][data-kind="doc"]');
  const card = ed.locator('[data-block="doc_link"]');
  await expect(chip).toContainText(notes.title);
  await expect(card).toContainText(notes.title);
  expectProblem(await call(member, 'POST', `${docsPath}/${notes.id}/archive`), 200);
  await expect(chip.locator('[data-doc-state]')).toHaveText('archived');
  await expect(card.locator('[data-doc-state]')).toHaveText('archived');
  expectProblem(await call(member, 'DELETE', `${docsPath}/${notes.id}`), 204);
  await expect(chip.locator('[data-doc-state]')).toHaveText('deleted');
  await expect(card.locator('[data-doc-state]')).toHaveText('deleted');
  await expect(chip).toContainText(notes.title);
  // following the link lands on a page that says so
  await card.getByRole('link').click();
  await expect(member.getByText(/This doc was deleted .* and is in Trash/)).toBeVisible();
  await member.context().close();
});

// ---- ops mode (tools/ops-checks.sh): these move the app's clock, so they never run beside other suites

test('AC-2.5.7 AC-2.5.8 AC-2.5.13 jobs: daily snapshot of changed docs only, 30-day expiry, Trash erased after 7 days', async ({ browser }) => {
  test.skip(mode !== 'jobs', 'run by tools/ops-checks.sh');
  const admin = await as(browser, 'admin1');
  // a token, not the session: sessions end once the clock moves a month on
  const token = await timeToken(admin);
  const api = (method: string, path: string, body?: unknown) => bearer(admin, token, method, path, body);
  try {
    const notes = await newDoc(admin, 'changed today\n');
    const meeting = await newDoc(admin, '', notes.id, unique('Meeting 1 '));   // no body: nothing changed
    await runJob(admin, token, 'doc-snapshot');
    const snaps = async (id: string) => { const r = await api('GET', `${docsPath}/${id}/snapshots`); expectProblem(r, 200); return r.body.items as unknown[]; };
    expect(await snaps(notes.id)).toHaveLength(1);
    expect(await snaps(meeting.id)).toHaveLength(0);
    expect((await api('GET', `${docsPath}/${notes.id}/versions`)).body.items).toHaveLength(0);
    // AC-2.5.8
    await advance(admin, token, 'P31D');
    await runJob(admin, token, 'snapshot-expiry');
    expect(await snaps(notes.id)).toHaveLength(0);
    // AC-2.5.13
    expectProblem(await api('DELETE', `${docsPath}/${notes.id}`), 204);
    await advance(admin, token, 'P7DT1H');
    await runJob(admin, token, 'trash-purge');
    expectProblem(await api('GET', `${docsPath}/${notes.id}`), 404);
    expectProblem(await api('GET', `${docsPath}/${meeting.id}`), 404);
  } finally {
    await resetClock(admin, token);
  }
  await admin.context().close();
});
