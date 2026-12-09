// <base> is fixed at build time (FR-1.8.1). Vite's BASE_URL is "/pma/" or "/".
export const BASE: string = import.meta.env.BASE_URL;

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
