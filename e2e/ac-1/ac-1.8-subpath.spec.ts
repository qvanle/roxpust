import { expect, test, type APIRequestContext } from '@playwright/test';
import { BASE, me, p, signIn } from '../fixtures/accounts';

// AC-1.8 Serving under a subpath. Runs against the /pma build (make e2e) and the root build (make e2e-root).
// AC-1.8.3 (a mismatched build refuses to start) is in tools/ops-checks.sh.
const prefix = BASE === '/' ? '' : BASE;

/**
 * The src and href URLs of the served index page, resolved against the page's <base href> the way a browser does.
 * The build uses relative URLs, so the attribute itself does not name the base; the resolved URL does.
 */
async function assetUrls(request: APIRequestContext): Promise<string[]> {
  const html = await (await request.get(p('/'))).text();
  const root = `http://localhost:8080${prefix}/`;
  return [...html.matchAll(/<(?:script[^>]*\ssrc|link[^>]*\shref)="([^"]+)"/g)].map((m) => new URL(m[1], root).href);
}

test('AC-1.8.1 every script, style and asset URL resolves under the base', async ({ request }) => {
  const urls = await assetUrls(request);
  expect(urls.length).toBeGreaterThan(0);
  for (const u of urls) expect(new URL(u).pathname.startsWith(`${prefix}/`)).toBe(true);
});

test('AC-1.8.2 UI, API and an asset each answer 200 under the base', async ({ request }) => {
  expect((await request.get(p('/'))).status()).toBe(200);
  expect((await request.get(p('/api/health'))).status()).toBe(200);
  const asset = (await assetUrls(request)).find((u) => u.endsWith('.js'))!;
  expect((await request.get(asset)).status()).toBe(200);
});

test('AC-1.8.4 the redirect URI and the sign-out return are under the base', async ({ page }) => {
  const auth: string[] = [];
  page.on('request', (r) => { if (r.url().includes('/protocol/openid-connect/auth')) auth.push(r.url()); });
  await signIn(page, 'member1');
  expect(new URL(auth[0]).searchParams.get('redirect_uri')).toBe(`http://localhost:8080${prefix}/login/oauth2/code/oidc`);
  const out: string[] = [];
  page.on('request', (r) => { if (r.url().includes('/protocol/openid-connect/logout')) out.push(r.url()); });
  await page.getByRole('button', { name: 'Account' }).click();
  await page.getByRole('menuitem', { name: 'Sign out' }).click();
  await page.waitForURL((u) => u.host === 'localhost:8080');
  expect(new URL(out[0]).searchParams.get('post_logout_redirect_uri')).toBe(`http://localhost:8080${prefix}/`);
});

test('AC-1.8.5 the session cookie is Path=<base>, HttpOnly, Secure, SameSite=Lax', async ({ page }) => {
  await signIn(page, 'member1');
  const c = (await page.context().cookies()).find((x) => x.name === 'ROXSESSION');
  expect(c).toBeTruthy();
  expect(c!.path).toBe(BASE === '/' ? '/' : BASE);
  expect(c!.httpOnly).toBe(true);
  expect(c!.secure).toBe(true);
  expect(c!.sameSite).toBe('Lax');
  if (BASE !== '/') {
    const outside = await page.context().cookies('http://localhost:8080/');
    expect(outside.find((x) => x.name === 'ROXSESSION')).toBeUndefined();
  }
});

test('AC-1.8.6 sign-in redirects and returned URLs include the base', async ({ request }) => {
  const r = await request.get(p('/auth/login?return=/alpha/wiki'), { maxRedirects: 0 });
  expect(r.status()).toBe(302);
  expect(r.headers()['location']).toBe(`http://localhost:8080${prefix}/oauth2/authorization/oidc`);
  const problem = await request.get(p('/api/v1/me'));
  expect(problem.status()).toBe(401);
  expect((await problem.json()).type).toBe(`http://localhost:8080${prefix}/errors/auth.required`);
});

test('AC-1.8.7 a forwarded host from outside the trusted proxies is ignored', async ({ request }) => {
  const r = await request.get(p('/auth/login'), { maxRedirects: 0, headers: { 'X-Forwarded-Host': 'evil.test', 'X-Forwarded-Proto': 'https' } });
  expect(r.headers()['location']).toMatch(/^http:\/\/localhost:8080\//);
});

test('AC-1.8.8 nothing outside the base is answered', async ({ request }) => {
  test.skip(BASE === '/', 'a root build owns every path');
  expect((await request.get('/api/health')).status()).toBe(404);
  expect((await request.get('/')).status()).toBe(404);
});

test('AC-1.8.9 reloading a deep link shows the app, not a 404', async ({ page }) => {
  await signIn(page, 'member1', '/alpha/wiki/x');
  await page.reload();
  // the app's own page answers (M3: an unknown doc shows the wiki's "Doc not found"), not the server's 404
  await expect(page.getByRole('tree', { name: 'Chain' })).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Doc not found' })).toBeVisible();
  expect((await me(page)).handle).toBe('member1');
});
