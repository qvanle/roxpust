import { expect, request, type Page } from '@playwright/test';
import { me, p } from './accounts';

export type Res = { status: number; body: any; headers?: Record<string, string> }; // eslint-disable-line @typescript-eslint/no-explicit-any

/** A call to the API as the page's signed-in user, with the CSRF token a browser would send (TD-3). */
export async function call(page: Page, method: string, path: string, body?: unknown, headers: Record<string, string> = {}): Promise<Res> {
  const csrf = method === 'GET' ? '' : (await me(page)).csrfToken;
  const r = await page.request.fetch(p(`/api${path}`), {
    method,
    headers: { ...(csrf ? { 'X-CSRF-Token': csrf } : {}), ...(body !== undefined ? { 'Content-Type': 'application/json' } : {}), ...headers },
    data: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await r.text();
  return { status: r.status(), body: text ? JSON.parse(text) : {} };
}

/** Expects a status, and for a problem its code. */
export function expectProblem(r: Res, status: number, code?: string) {
  expect(r.status, JSON.stringify(r.body)).toBe(status);
  if (code) expect(r.body.code).toBe(code);
}

/** A call with a personal API token from a fresh client with no cookies: only the token counts. */
export async function bearer(page: Page, token: string, method: string, path: string, body?: unknown): Promise<Res> {
  const ctx = await request.newContext();
  try {
    const r = await ctx.fetch(new URL(p(`/api${path}`), page.url()).toString(), {
      method,
      headers: { Authorization: `Bearer ${token}`, ...(body !== undefined ? { 'Content-Type': 'application/json' } : {}) },
      data: body === undefined ? undefined : JSON.stringify(body),
    });
    const text = await r.text();
    return { status: r.status(), body: text ? JSON.parse(text) : {}, headers: r.headers() } as Res;
  } finally {
    await ctx.dispose();
  }
}

/**
 * A non-expiring read-write token for the page's user. Moving the clock by days ends every session (12 h idle,
 * FR-1 Sessions), so calls made while time is moved go through tokens, which have no session to lose.
 */
export async function timeToken(page: Page): Promise<string> {
  const r = await call(page, 'POST', '/v1/me/tokens', { name: unique('clock'), access: 'read_write', allProjects: true, noExpiry: true });
  expectProblem(r, 201);
  return r.body.secret as string;
}

/** Moves the app's clock (e2e profile only), e.g. advance(page, token, 'P7DT1H'). */
export async function advance(page: Page, token: string, iso: string) {
  expectProblem(await bearer(page, token, 'POST', `/test/clock?advance=${iso}`), 200);
}

export async function resetClock(page: Page, token: string) {
  expectProblem(await bearer(page, token, 'DELETE', '/test/clock'), 200);
}

/** Runs a scheduled job now (e2e profile only). */
export async function runJob(page: Page, token: string, name: string) {
  expectProblem(await bearer(page, token, 'POST', `/test/jobs/${name}`), 200);
}

export const unique = (prefix: string) => `${prefix}${Date.now().toString(36)}${Math.floor(Math.random() * 1296).toString(36)}`;

/** A new project owned by the page's user; returns its key. */
export async function newProject(page: Page, prefix = 'e') {
  const key = unique(prefix);
  expectProblem(await call(page, 'POST', '/v1/projects', { name: `Project ${key}`, key }), 201);
  return key;
}

/** Attaches a file through the API as the page's user (FR-2.7.5); returns the attachment. */
/** Attaches a file as the app does: a slot, a PUT of the bytes straight to storage, then complete. The reply is the
 * first step that failed, or complete's (200 with the attachment). */
export async function attachFile(page: Page, key: string, ownerType: 'doc' | 'story', ownerId: string, name: string, mimeType: string, buffer: Buffer): Promise<Res> {
  const slot = await call(page, 'POST', `/v1/projects/${key}/files`, { ownerType, ownerId, name, mime: mimeType, size: buffer.length });
  if (slot.status !== 201) return slot;
  const put = await page.request.put(slot.body.url, { headers: slot.body.headers, data: buffer });
  if (!put.ok()) return { status: put.status(), body: { code: 'storage.refused', detail: await put.text() } };
  return call(page, 'POST', `/v1/projects/${key}/files/${slot.body.id}/complete`);
}

/** A 1×1 PNG. */
export const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64');
