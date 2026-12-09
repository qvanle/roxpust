import { expect, test } from '@playwright/test';
import { p, signIn } from '../fixtures/accounts';

test('AC-1.N.2 a cross-site post with the session is refused; a Bearer call needs no CSRF token', async ({ page }) => {
  await signIn(page, 'member1');
  // A form on another origin posting into the API: the session cookie rides along, the CSRF token cannot
  const forged = await page.request.post(p('/api/v1/me'), { headers: { Origin: 'https://evil.test' } });
  expect(forged.status()).toBe(403);
  expect((await forged.json()).code).toBe('csrf.invalid');
  // A Bearer call is not checked for CSRF. The token store arrives in M2, so an unknown token is 401, never 403.
  const bearer = await page.request.post(p('/api/v1/me'), { headers: { Authorization: 'Bearer rox_unknown' } });
  expect(bearer.status()).not.toBe(403);
});
