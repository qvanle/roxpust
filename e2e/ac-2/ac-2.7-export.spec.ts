import { readFile } from 'node:fs/promises';
import { inflateSync } from 'node:zlib';
import { expect, test, type Browser, type Page } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';
import { PNG, attachFile, call, expectProblem, unique } from '../fixtures/api';
import { DOC } from '../fixtures/wiki';

// AC-2.7 export (FR-2.7.8, FR-2.7.9) of the shared "Notes" doc and its child "Meeting 1". The zip's entry names are
// read from its central directory; the PDF is checked for its text layer's fonts and an embedded image.

async function as(browser: Browser, user: string) {
  const page = await (await browser.newContext({ acceptDownloads: true })).newPage();
  await page.setViewportSize({ width: 1400, height: 1000 });
  await signIn(page, user, '/alpha/wiki');
  return page;
}

async function openNotes(page: Page) {
  const r = await call(page, 'GET', `/v1/projects/alpha/docs/${DOC.notes}`);
  await page.goto(p(`/alpha/wiki/${r.body.slug}`));
  await expect(page.getByRole('heading', { level: 1, name: 'Notes' })).toBeVisible();
  return r.body.slug as string;
}

/** "Markdown", "PDF", or either "with sub-docs" (the menu's Include sub-docs box, then the format). */
async function exportAs(page: Page, item: string) {
  await page.getByRole('button', { name: 'More actions' }).click();
  const menu = page.getByRole('menu', { name: 'More actions' });
  const withSubs = item.endsWith(' with sub-docs');
  const box = menu.getByRole('menuitemcheckbox', { name: 'Include sub-docs' });
  if ((await box.getAttribute('aria-checked')) !== String(withSubs)) await box.click();
  const [download] = await Promise.all([page.waitForEvent('download'), menu.getByRole('menuitem', { name: item.replace(' with sub-docs', ''), exact: true }).click()]);
  return { name: download.suggestedFilename(), bytes: await readFile(await download.path()) };
}

/** Entry names from a zip's central directory (signature PK\x01\x02, name length at +28, name at +46). */
function zipNames(zip: Buffer): string[] {
  const names: string[] = [];
  for (let i = zip.indexOf('PK\x01\x02'); i >= 0; i = zip.indexOf('PK\x01\x02', i + 4)) {
    const len = zip.readUInt16LE(i + 28);
    names.push(zip.subarray(i + 46, i + 46 + len).toString('utf8'));
  }
  return names;
}

/** The PDF with its compressed streams opened, so object names inside object streams can be read. */
function pdfText(pdf: Buffer): string {
  let out = pdf.toString('latin1');
  for (let i = pdf.indexOf('stream'); i >= 0; i = pdf.indexOf('stream', i + 6)) {
    let start = i + 6;
    if (pdf[start] === 0x0d) start++;
    if (pdf[start] === 0x0a) start++;
    const end = pdf.indexOf('endstream', start);
    if (end < 0) break;
    try { out += inflateSync(pdf.subarray(start, end)).toString('latin1'); } catch { /* not Flate */ }
    i = end;
  }
  return out;
}

async function ensureImage(browser: Browser) {
  const member = await as(browser, 'member1');
  const name = `${unique('export')}.png`;
  const a = await attachFile(member, 'alpha', 'doc', DOC.notes, name, 'image/png', PNG);
  expectProblem(a, 200);
  const read = await member.request.get(p(`/api/v1/projects/alpha/docs/${DOC.notes}`), { headers: { Accept: 'text/markdown' } });
  const csrf = (await call(member, 'GET', '/v1/me')).body.csrfToken as string;
  const w = await member.request.put(p(`/api/v1/projects/alpha/docs/${DOC.notes}/content`), {
    headers: { 'If-Match': read.headers().etag, 'Content-Type': 'text/markdown; charset=utf-8', 'X-CSRF-Token': csrf },
    data: `${(await read.text()).trimEnd()}\n\n![${name}](attachment:${a.body.id})\n`,
  });
  expect(w.status()).toBe(200);
  await member.context().close();
  return name;
}

test('AC-2.7.7 guest1 exports Notes as Markdown (a .zip with the .md and the image), then as PDF (the image shows)', async ({ browser }) => {
  const image = await ensureImage(browser);
  const guest = await as(browser, 'guest1');
  const slug = await openNotes(guest);
  const md = await exportAs(guest, 'Markdown');
  expect(md.name).toBe(`${slug}.zip`);
  const names = zipNames(md.bytes);
  expect(names).toContain(`${slug}/${slug}.md`);
  expect(names.some((n) => n.startsWith(`${slug}/files/`) && n.endsWith(image))).toBe(true);

  const pdf = await exportAs(guest, 'PDF');
  expect(pdf.name).toBe(`${slug}.pdf`);
  expect(pdf.bytes.subarray(0, 5).toString()).toBe('%PDF-');
  const text = pdfText(pdf.bytes);
  expect(text).toMatch(/\/FontName\s*\/[A-Z]{6}\+DejaVuSans/);   // embedded, as a subset
  expect(text).toMatch(/\/Subtype\s*\/Image/);
  await guest.context().close();
});

test('AC-2.7.8 member1 exports Notes with children: a folder per doc, matching the tree', async ({ browser }) => {
  const member = await as(browser, 'member1');
  const slug = await openNotes(member);
  const meeting = (await call(member, 'GET', `/v1/projects/alpha/docs/${DOC.meeting1}`)).body.slug as string;
  const zip = await exportAs(member, 'Markdown with sub-docs');
  const names = zipNames(zip.bytes).filter((n) => n.endsWith('.md'));
  expect(names[0]).toBe(`${slug}/${slug}.md`);
  expect(names).toContain(`${slug}/${meeting}/${meeting}.md`);
  await member.context().close();
});
