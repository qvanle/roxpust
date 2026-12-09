import { expect, request, test, type Browser, type Page } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
import { PNG, advance, attachFile, call, expectProblem, resetClock, runJob, timeToken, unique } from '../fixtures/api';
import { DOC } from '../fixtures/wiki';

// AC-2.7 attachments (card #221, FR-2.7.5, FR-2.7.6, FR-2.7.10). "101mb.bin" is made in the browser, 101 MiB of zeros:
// over the prototype's old limit, as there is none now. The browser sends the bytes straight to storage (MinIO on
// localhost:9000 standing in for R2). Files go to the shared "Notes" doc, as the AC fixtures name it.

const mode = process.env.ROX_E2E_CONFIG ?? '';
const MiB = 1024 * 1024;

async function as(browser: Browser, user: string, start = '/') {
  const page = await (await browser.newContext()).newPage();
  await signIn(page, user, start);
  return page;
}

async function openNotes(page: Page) {
  const r = await call(page, 'GET', `/v1/projects/alpha/docs/${DOC.notes}`);
  expectProblem(r, 200);
  await page.goto(p(`/alpha/wiki/${r.body.slug}`));
  const ed = page.getByRole('textbox', { name: 'Doc content' });
  await expect(ed).toHaveAttribute('contenteditable', 'true');
  return ed;
}

/** Drops files made in the page onto the editor, as a user dragging them from the desktop does. */
async function drop(page: Page, files: { name: string; type: string; size?: number; base64?: string }[]) {
  const dt = await page.evaluateHandle((fs) => {
    const d = new DataTransfer();
    for (const f of fs) {
      const bytes = f.base64 ? Uint8Array.from(atob(f.base64), (c) => c.charCodeAt(0)) : new Uint8Array(f.size ?? 0);
      d.items.add(new File([bytes], f.name, { type: f.type }));
    }
    return d;
  }, files);
  const ed = page.getByRole('textbox', { name: 'Doc content' });
  const box = (await ed.boundingBox())!;
  await ed.dispatchEvent('drop', { dataTransfer: dt, clientX: box.x + 20, clientY: box.y + box.height - 5 });
}

test('AC-2.7.4 member1 drops 101mb.bin and an image into Notes: the image shows inline, the file as a card', async ({ browser }) => {
  test.setTimeout(120_000);
  const member = await as(browser, 'member1');
  const ed = await openNotes(member);
  const name = `${unique('diagram')}.png`;
  await drop(member, [{ name: '101mb.bin', type: 'application/octet-stream', size: 101 * MiB }, { name, type: 'image/png', base64: PNG.toString('base64') }]);
  const img = ed.locator(`img[alt="${name}"]`);
  await expect(img).toBeVisible({ timeout: 60_000 });
  await expect.poll(() => img.evaluate((i: HTMLImageElement) => i.naturalWidth)).toBe(1);
  const card = ed.locator('[data-block="file"]').filter({ hasText: '101mb.bin' }).last();
  await expect(card).toBeVisible({ timeout: 60_000 });
  await expect(card).toContainText('101 MB');
  await expect(card.getByRole('link', { name: 'Download 101mb.bin' })).toBeVisible();
  // saved into the doc: its Markdown names both attachments
  await expect.poll(async () => {
    const r = await member.request.get(p(`/api/v1/projects/alpha/docs/${DOC.notes}`), { headers: { Accept: 'text/markdown' } });
    return (await r.text()).match(/attachment/g)?.length ?? 0;
  }, { timeout: 15_000 }).toBeGreaterThanOrEqual(2);
  await member.context().close();
});

test('AC-2.7.5 member1 drops a file into Notes: the browser PUTs the bytes to storage, the app only signs', async ({ browser }) => {
  test.setTimeout(120_000);
  const member = await as(browser, 'member1');
  const ed = await openNotes(member);
  const app: { method: string; url: string; size: number }[] = [];
  const storage: { method: string; url: string; size: number }[] = [];
  member.on('request', (r) => {
    const entry = { method: r.method(), url: r.url(), size: r.postDataBuffer()?.length ?? 0 };
    if (r.url().startsWith('http://localhost:9000/')) storage.push(entry);
    // the uploads only: images attached by earlier tests are fetched (GET) when Notes opens
    else if (r.method() === 'POST' && r.url().includes('/api/v1/projects/alpha/files')) app.push(entry);
  });
  const name = `${unique('direct')}.bin`;
  await drop(member, [{ name, type: 'application/octet-stream', size: 3 * MiB }]);
  await expect(ed.locator('[data-block="file"]').filter({ hasText: name })).toBeVisible({ timeout: 60_000 });
  const put = storage.filter((r) => r.method === 'PUT');
  expect(put).toHaveLength(1);
  expect(put[0].url).toContain('X-Amz-Signature=');
  expect(app.map((r) => r.method)).toEqual(['POST', 'POST']);
  expect(app[1].url).toMatch(/\/files\/[0-9a-f-]+\/complete$/);
  // what the app received is a few hundred bytes of JSON, never the file
  for (const r of app) expect(r.size).toBeLessThan(1024);
  await member.context().close();
});

test('AC-2.7.6 outsider opens Notes\' image URL and the storage URL: both are refused, the app\'s with 404', async ({ browser }) => {
  const member = await as(browser, 'member1');
  const a = await attachFile(member, 'alpha', 'doc', DOC.notes, `${unique('secret')}.png`, 'image/png', PNG);
  expectProblem(a, 200);
  const project = (await call(member, 'GET', '/v1/projects/alpha')).body.id as string;
  // a reader is sent to storage with a short-lived signature
  const sent = await member.request.get(p(`/api/v1/projects/alpha/files/${a.body.id}`), { maxRedirects: 0 });
  expect(sent.status()).toBe(302);
  const signed = sent.headers()['location'];
  expect(signed).toMatch(/^http:\/\/localhost:9000\/.*X-Amz-Expires=300/);
  const raw = await request.newContext();
  expect((await raw.get(signed)).status()).toBe(200);

  const outsider = await as(browser, 'outsider');
  expect((await outsider.request.get(p(`/api/v1/projects/alpha/files/${a.body.id}`), { maxRedirects: 0 })).status()).toBe(404);
  // object storage is never public: an unsigned read is refused, and so is a signed URL that was changed (its
  // expiry is part of the signature; tests/files.rs shows a URL refused once its 5 minutes pass)
  expect((await raw.get(`http://localhost:9000/roxpust/p/${project}/${a.body.id}`)).status()).toBe(403);
  expect((await raw.get(signed.replace('X-Amz-Expires=300', 'X-Amz-Expires=600000'))).status()).toBe(403);
  await raw.dispose();
  await member.context().close();
  await outsider.context().close();
});

// ---- ops mode (tools/ops-checks.sh): moves the app's clock

test('AC-2.7.9 jobs: an image no doc or version uses is erased 30 days later', async ({ browser }) => {
  test.skip(mode !== 'jobs', 'run by tools/ops-checks.sh');
  const admin = await as(browser, 'admin1');
  const token = await timeToken(admin);
  const doc = await call(admin, 'POST', '/v1/projects/alpha/docs', { root: 'free', title: unique('Orphans '), markdown: 'nothing uses the image\n' });
  expectProblem(doc, 201);
  const a = await attachFile(admin, 'alpha', 'doc', doc.body.id, 'unused.png', 'image/png', PNG);
  expectProblem(a, 200);
  const read = async () => {
    const ctx = await request.newContext();
    const r = await ctx.get(new URL(p(`/api/v1/projects/alpha/files/${a.body.id}`), admin.url()).toString(), { headers: { Authorization: `Bearer ${token}` }, maxRedirects: 0 });
    const st = r.status();
    await ctx.dispose();
    return st;
  };
  try {
    await advance(admin, token, 'PT2H');
    await runJob(admin, token, 'orphan-files');
    expect(await read()).toBe(302);
    await advance(admin, token, 'P31D');
    await runJob(admin, token, 'orphan-files');
    expect(await read()).toBe(404);
  } finally {
    await resetClock(admin, token);
  }
  await admin.context().close();
});
