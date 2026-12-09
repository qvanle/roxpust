import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { expect, type Page } from '@playwright/test';

const here = (p: string) => fileURLToPath(new URL(p, import.meta.url));

type KcUser = { id: string; username: string; email: string; credentials: { value: string }[] };
const realm = (file: string) => JSON.parse(readFileSync(here(`../../deploy/keycloak/${file}`), 'utf8')) as { users: KcUser[] };

/** Test-realm users; passwords live only in the realm fixture (deploy/keycloak). */
export function account(username: string, realmFile = 'realm-test.json') {
  const u = realm(realmFile).users.find((x) => x.username === username);
  if (!u) throw new Error(`no fixture user ${username}`);
  return { username, password: u.credentials[0].value, subject: u.id, email: u.email };
}

export const bootstrapAdmin = JSON.parse(readFileSync(here('./bootstrap-admin.json'), 'utf8')) as { user: string; password: string };

export const BASE = process.env.ROX_BASE_PATH ?? '/pma';
/** A path under <base>: p('/alpha/wiki') is /pma/alpha/wiki, or /alpha/wiki for a root build. */
export const p = (path: string) => (BASE === '/' ? '' : BASE) + path;

/** Opens a page while signed out, signs in at the provider, and waits to be back in the app. */
export async function signIn(page: Page, username: string, start = '/', realmFile = 'realm-test.json') {
  const a = account(username, realmFile);
  await signInWith(page, a.username, a.password, start);
  return a;
}

/** Signs in with explicit credentials, e.g. a provider user a test made (createKcUser). */
export async function signInWith(page: Page, username: string, password: string, start = '/') {
  // The app moves straight on to sign-in, which can abort goto's own load wait
  await page.goto(p(start), { waitUntil: 'commit' }).catch(() => {});
  await page.waitForURL(/\/realms\/test2?\/protocol\/openid-connect\/auth/);
  await page.fill('#username', username);
  await page.fill('#password', password);
  await page.click('#kc-login');
  await page.waitForURL((u) => u.host === 'localhost:8080');
}

/** The bootstrap admin's form sign-in at <base>/admin/login (FR-1.3.2). */
export async function signInBootstrap(page: Page) {
  await page.goto(p('/admin/login'));
  await page.fill('input[name=username]', bootstrapAdmin.user);
  await page.fill('input[name=password]', bootstrapAdmin.password);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await page.waitForURL((u) => !u.pathname.endsWith('/admin/login'));
}

export async function me(page: Page) {
  const r = await page.request.get(p('/api/v1/me'));
  expect(r.status()).toBe(200);
  return (await r.json()) as { id: string; handle: string; displayName: string; email?: string; siteAdmin: boolean; bootstrap: boolean; csrfToken: string };
}

/** Keycloak's admin API (the local stack's admin, never a real one); KC_URL is http://keycloak:8081 inside CI. */
const KC = process.env.KC_URL ?? 'http://localhost:8081';

async function kcToken() {
  const r = await fetch(`${KC}/realms/master/protocol/openid-connect/token`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
    body: new URLSearchParams({ grant_type: 'password', client_id: 'admin-cli', username: 'admin', password: 'admin-local' }),
  });
  if (!r.ok) throw new Error(`keycloak admin token: ${r.status}`);
  return ((await r.json()) as { access_token: string }).access_token;
}

/** Changes a user at the provider, e.g. their email (AC-1.1.5). */
export async function updateKcUser(realmName: string, id: string, changes: Record<string, unknown>) {
  const r = await fetch(`${KC}/admin/realms/${realmName}/users/${id}`, {
    method: 'PUT',
    headers: { Authorization: `Bearer ${await kcToken()}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(changes),
  });
  if (!r.ok) throw new Error(`keycloak update user: ${r.status} ${await r.text()}`);
}

/**
 * Makes a user at the test provider for one test, with a random password that never leaves this process.
 * Returns what signInWith needs. Local Keycloak only.
 */
export async function createKcUser(realmName: string, username: string, email: string) {
  const password = `pw-${crypto.randomUUID()}`;
  const r = await fetch(`${KC}/admin/realms/${realmName}/users`, {
    method: 'POST',
    headers: { Authorization: `Bearer ${await kcToken()}`, 'Content-Type': 'application/json' },
    body: JSON.stringify({
      username, email, emailVerified: true, enabled: true, firstName: username, lastName: 'Test',
      credentials: [{ type: 'password', value: password, temporary: false }],
    }),
  });
  if (!r.ok) throw new Error(`keycloak create user: ${r.status} ${await r.text()}`);
  return { username, password, email };
}

export async function findKcUser(realmName: string, username: string) {
  const r = await fetch(`${KC}/admin/realms/${realmName}/users?exact=true&username=${encodeURIComponent(username)}`, {
    headers: { Authorization: `Bearer ${await kcToken()}` },
  });
  if (!r.ok) throw new Error(`keycloak find user: ${r.status}`);
  const [u] = (await r.json()) as { id: string }[];
  if (!u) throw new Error(`no keycloak user ${username}`);
  return u;
}
