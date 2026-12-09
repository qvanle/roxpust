import createClient, { type Middleware } from 'openapi-fetch';
import type { paths } from './generated/schema';
import { BASE, signInUrl } from '../app/base';

let csrfToken = '';

/** Set from GET /v1/me; sent as X-CSRF-Token on every call that changes data (TD-3). */
export function setCsrfToken(token: string) {
  csrfToken = token;
}

export function getCsrfToken() {
  return csrfToken;
}

/** Leaves the app for sign-in; replaced in tests. */
export const navigation = {
  assign(to: string) {
    window.location.assign(to);
  },
};

const auth: Middleware = {
  onRequest({ request }) {
    if (request.method !== 'GET' && request.method !== 'HEAD' && csrfToken) request.headers.set('X-CSRF-Token', csrfToken);
    return request;
  },
  onResponse({ response }) {
    // Signed out or session ended: sign in, then come back here (FR-1.1.5)
    if (response.status === 401) navigation.assign(signInUrl());
    return response;
  },
};

// Absolute, so it also works where Request needs a full URL (tests)
export const api = createClient<paths>({ baseUrl: `${window.location.origin}${BASE}api`, credentials: 'same-origin', fetch: (r) => globalThis.fetch(r) });
api.use(auth);
