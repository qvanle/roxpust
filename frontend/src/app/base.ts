// The server writes <base href="/pma/"> (or "/") into every page; the app's paths hang off it.
function readBase(): string {
  const href = typeof document === 'undefined' ? null : document.querySelector('base')?.getAttribute('href');
  if (!href) return '/';
  const path = new URL(href, 'http://x').pathname;
  return path.endsWith('/') ? path : `${path}/`;
}

/** "/pma/" or "/". */
export const BASE: string = readBase();

/** The router's basename: "/pma", or "" for a root build. */
export const BASENAME = BASE === '/' ? '' : BASE.replace(/\/$/, '');

/** A path inside the app ("/alpha/wiki") as a URL under <base>. */
export function url(path: string): string {
  return BASENAME + (path.startsWith('/') ? path : `/${path}`);
}

/** The current location as a path inside the app, for return-after-sign-in. */
export function currentAppPath(loc: Location = window.location): string {
  const p = loc.pathname.startsWith(BASENAME) ? loc.pathname.slice(BASENAME.length) : loc.pathname;
  return (p || '/') + loc.search;
}

export function signInUrl(returnTo: string = currentAppPath()): string {
  return url(`/auth/login?return=${encodeURIComponent(returnTo)}`);
}
