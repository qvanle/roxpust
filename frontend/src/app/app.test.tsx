import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, useLocation, useRoutes } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Providers } from './providers';
import { routes } from './router';
import { navigation } from '../api/client';
import { currentAppPath, signInUrl } from './base';

const ME = { id: '1', handle: 'member1', displayName: 'Mai Member', siteAdmin: false, bootstrap: false, csrfToken: 'tok' };
const project = (key: string, extra: object = {}) => ({
  key, name: key[0].toUpperCase() + key.slice(1), state: 'active', role: 'member', timeZone: 'UTC', version: 1, createdAt: '2026-12-01T00:00:00Z', ...extra,
});

type Reply = { status?: number; body: unknown };
/** A fake API: "METHOD /path" (path after /api, no query) → reply. Unknown calls answer 404. */
function fakeApi(table: Record<string, Reply | unknown>) {
  const calls: { method: string; path: string; body: unknown }[] = [];
  const fetch = vi.fn(async (req: Request) => {
    const u = new URL(req.url);
    const path = u.pathname.replace(/^.*\/api/, '');
    const text = req.method === 'GET' ? '' : await req.text();
    calls.push({ method: req.method, path, body: text ? JSON.parse(text) : undefined });
    const hit = table[`${req.method} ${path}`];
    if (hit === undefined) return new Response(JSON.stringify({ code: 'not_found' }), { status: 404, headers: { 'Content-Type': 'application/problem+json' } });
    const r = (hit as Reply).body !== undefined ? (hit as Reply) : { body: hit };
    return new Response(r.status === 204 ? null : JSON.stringify(r.body), { status: r.status ?? 200, headers: { 'Content-Type': 'application/json' } });
  });
  vi.stubGlobal('fetch', fetch);
  return calls;
}

function Where() {
  return <span data-testid="where">{useLocation().pathname}</span>;
}

function App() {
  return <>{useRoutes(routes)}<Where /></>;
}

/** A plain MemoryRouter: the data router's jsdom AbortSignal does not fit Node's Request. */
function renderAt(path: string) {
  return render(<Providers><MemoryRouter initialEntries={[path]}><App /></MemoryRouter></Providers>);
}

describe('app shell', () => {
  beforeEach(() => localStorage.clear());
  afterEach(() => vi.unstubAllGlobals());

  it('shows the three tabs and marks Agent In development (AC-1.4.12)', async () => {
    fakeApi({ 'GET /v1/me': ME, 'GET /v1/projects': { items: [] }, 'GET /v1/projects/alpha': project('alpha'), 'PUT /v1/me/prefs/alpha': { status: 204, body: null } });
    renderAt('/alpha/agent');
    expect(await screen.findByRole('link', { name: 'Wiki' })).toHaveAttribute('href', '/alpha/wiki');
    expect(await screen.findByText('In development')).toBeInTheDocument();
    expect(await screen.findByText('@member1')).toBeInTheDocument();
  });

  it('a project key alone opens the tab used last there (AC-1.4.4)', async () => {
    fakeApi({ 'GET /v1/me': ME, 'GET /v1/projects': { items: [] }, 'GET /v1/projects/alpha': project('alpha', { lastTab: 'task' }), 'PUT /v1/me/prefs/alpha': { status: 204, body: null } });
    renderAt('/alpha');
    expect(await screen.findByRole('navigation', { name: 'Task views' })).toBeInTheDocument();
  });

  it('remembers the tab opened, for the next visit (FR-1.4.4)', async () => {
    const calls = fakeApi({ 'GET /v1/me': ME, 'GET /v1/projects': { items: [] }, 'GET /v1/projects/alpha': project('alpha'), 'PUT /v1/me/prefs/alpha': { status: 204, body: null } });
    renderAt('/alpha/wiki');
    await waitFor(() => expect(calls.find((c) => c.method === 'PUT')?.body).toEqual({ lastTab: 'wiki' }));
  });

  it('saves the tab only once /v1/me has given the CSRF token, however late (FR-1.4.4)', async () => {
    const table: Record<string, unknown> = { 'GET /v1/me': { ...ME, csrfToken: 'late' }, 'GET /v1/projects/alpha': project('alpha'), 'GET /v1/projects': { items: [] } };
    const sent: (string | null)[] = [];
    vi.stubGlobal('fetch', vi.fn(async (req: Request) => {
      const path = new URL(req.url).pathname.replace(/^.*\/api/, '');
      if (req.method === 'PUT') {
        sent.push(req.headers.get('X-CSRF-Token'));
        return new Response(null, { status: 204 });
      }
      if (path === '/v1/me') await new Promise((r) => setTimeout(r, 50));
      const hit = table[`${req.method} ${path}`];
      return new Response(JSON.stringify(hit ?? { code: 'not_found' }), { status: hit ? 200 : 404, headers: { 'Content-Type': 'application/json' } });
    }));
    renderAt('/alpha/agent');
    await waitFor(() => expect(sent).toEqual(['late']));
  });

  it('lists the project I am in first, even when the list was read before the visit was saved (AC-1.4.9)', async () => {
    const mine = (key: string, name: string) => ({ key, name, state: 'active', role: 'member' });
    fakeApi({ 'GET /v1/me': ME, 'GET /v1/projects': { items: [mine('beta', 'Beta'), mine('alpha', 'Alpha')] }, 'GET /v1/projects/alpha': project('alpha'), 'PUT /v1/me/prefs/alpha': { status: 204, body: null } });
    renderAt('/alpha/agent');
    await userEvent.click(await screen.findByRole('button', { name: /^Switch project, current: Alpha/ }));
    const options = within(screen.getByRole('listbox', { name: 'Projects' })).getAllByRole('option');
    expect(options.map((o) => o.textContent)).toEqual(['Alphaalpha', 'Betabeta']);
  });

  it('an old key moves to the current one (AC-1.4.5)', async () => {
    fakeApi({ 'GET /v1/me': ME, 'GET /v1/projects': { items: [] }, 'GET /v1/projects/old': project('alpha'), 'GET /v1/projects/alpha': project('alpha'), 'PUT /v1/me/prefs/alpha': { status: 204, body: null } });
    renderAt('/old/wiki/x');
    await waitFor(() => expect(screen.getByTestId('where')).toHaveTextContent('/alpha/wiki/x'));
  });

  it('a stranger and an unknown key see the same page (AC-1.4.7)', async () => {
    fakeApi({ 'GET /v1/me': ME, 'GET /v1/projects': { items: [] } });
    const { unmount } = renderAt('/alpha/wiki');
    expect(await screen.findByRole('heading', { name: 'Project not found' })).toBeInTheDocument();
    const first = screen.getByRole('main').textContent;
    unmount();
    renderAt('/nosuchkey/wiki');
    expect(await screen.findByRole('heading', { name: 'Project not found' })).toBeInTheDocument();
    expect(screen.getByRole('main').textContent).toBe(first);
  });

  it('a site admin outside the project sees a banner (AC-1.4.8)', async () => {
    fakeApi({ 'GET /v1/me': { ...ME, siteAdmin: true }, 'GET /v1/projects': { items: [] }, 'GET /v1/projects/alpha': project('alpha', { role: undefined, siteAdminView: true }) });
    renderAt('/alpha/wiki');
    expect(await screen.findByText(/viewing this project as a site admin/)).toBeInTheDocument();
  });

  it('home opens the project visited last (AC-1.4.10)', async () => {
    fakeApi({
      'GET /v1/me': ME,
      'GET /v1/projects': { items: [{ key: 'alpha', name: 'Alpha', state: 'active', role: 'member', lastVisitedAt: '2026-12-05T00:00:00Z' }] },
      'GET /v1/projects/alpha': project('alpha'),
      'PUT /v1/me/prefs/alpha': { status: 204, body: null },
    });
    renderAt('/');
    await waitFor(() => expect(screen.getByTestId('where')).toHaveTextContent('/alpha/wiki'));
  });

  it('home offers New project to someone in no project (AC-1.4.10)', async () => {
    fakeApi({ 'GET /v1/me': ME, 'GET /v1/projects': { items: [] } });
    renderAt('/');
    expect(await screen.findByText(/not in any project yet/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'New project' })).toBeInTheDocument();
  });

  it('the switcher filters as I type and keeps archived projects apart (AC-1.4.9, AC-1.4.11)', async () => {
    fakeApi({
      'GET /v1/me': ME,
      'GET /v1/projects': { items: [
        { key: 'alpha', name: 'Alpha', state: 'active', role: 'owner', lastVisitedAt: '2026-12-05T00:00:00Z' },
        { key: 'beta', name: 'Beta', state: 'active', role: 'owner', lastVisitedAt: '2026-12-04T00:00:00Z' },
        { key: 'gamma', name: 'Gamma', state: 'archived', role: 'owner' },
      ] },
      'GET /v1/projects/alpha': project('alpha'),
      'PUT /v1/me/prefs/alpha': { status: 204, body: null },
    });
    const user = userEvent.setup();
    renderAt('/alpha/wiki');
    await user.click(await screen.findByRole('button', { name: 'Switch project, current: Alpha' }));
    const list = screen.getByRole('listbox', { name: 'Projects' });
    expect(within(list).getAllByRole('option').map((o) => o.textContent)).toEqual(['Alphaalpha', 'Betabeta']);
    expect(screen.queryByRole('listbox', { name: 'Archived projects' })).toBeNull();
    expect(screen.getByRole('button', { name: /Archived \(1\)/ })).toHaveAttribute('aria-expanded', 'false');

    await user.type(screen.getByRole('combobox', { name: 'Find a project' }), 'gam');
    expect(within(list).queryAllByRole('option')).toHaveLength(0);
    expect(within(screen.getByRole('listbox', { name: 'Archived projects' })).getByRole('option')).toHaveTextContent('Gamma');
    await user.keyboard('{Enter}');
    await waitFor(() => expect(screen.getByTestId('where')).toHaveTextContent('/gamma'));
  });

  it('New project names the broken key rule, and shows the server refusal (AC-1.4.2, AC-1.4.3)', async () => {
    fakeApi({
      'GET /v1/me': ME,
      'GET /v1/projects': { items: [] },
      'POST /v1/projects': { status: 422, body: { code: 'key.reserved', detail: '"admin" is reserved for the app\'s own pages' } },
    });
    const user = userEvent.setup();
    renderAt('/');
    await user.click(await screen.findByRole('button', { name: 'New project' }));
    const dialog = screen.getByRole('dialog', { name: 'New project' });
    await user.type(within(dialog).getByLabelText('Name'), 'Launch');
    const key = within(dialog).getByLabelText('Key');
    expect(key).toHaveValue('launch');
    await user.clear(key);
    await user.type(key, '1abc');
    expect(key).toHaveValue('1abc');
    await user.click(within(dialog).getByRole('button', { name: 'Create project' }));
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('Start with a letter');

    await user.clear(key);
    await user.type(key, 'admin');
    await user.click(within(dialog).getByRole('button', { name: 'Create project' }));
    await waitFor(() => expect(within(dialog).getByRole('alert')).toHaveTextContent('reserved'));
  });

  it('a new token is shown once, then only its prefix (AC-1.7.1)', async () => {
    const secret = 'rox_abcd2345_' + 'x'.repeat(43);
    fakeApi({
      'GET /v1/me': ME,
      'GET /v1/projects': { items: [] },
      'GET /v1/me/tokens': { items: [] },
      'POST /v1/me/tokens': { status: 201, body: { secret, token: { id: 't1', name: 'ci', prefix: 'rox_abcd2345', access: 'read', allProjects: true, projects: [], createdAt: '2026-12-06T00:00:00Z' } } },
    });
    const user = userEvent.setup();
    renderAt('/settings/profile');
    await user.click(await screen.findByRole('button', { name: 'New token' }));
    const dialog = screen.getByRole('dialog', { name: 'New API token' });
    expect(within(dialog).getAllByRole('option').map((o) => o.textContent)).toEqual(expect.arrayContaining(['In 30 days', 'In 90 days', 'In 365 days', 'No expiry']));
    await user.type(within(dialog).getByLabelText('Name'), 'ci');
    await user.click(within(dialog).getByRole('button', { name: 'Create token' }));
    expect(await screen.findByTestId('token-secret')).toHaveTextContent(secret);
    await user.click(screen.getByRole('button', { name: 'Done' }));
    expect(screen.queryByText(secret)).toBeNull();
  });

  it('a 401 sends the browser to sign in, then back (FR-1.1.5)', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => new Response(JSON.stringify({ code: 'auth.required' }), { status: 401 })));
    const assign = vi.spyOn(navigation, 'assign').mockImplementation(() => {});
    renderAt('/alpha/wiki');
    await waitFor(() => expect(assign).toHaveBeenCalled());
    expect(assign.mock.calls[0][0]).toContain('/auth/login?return=');
  });

  it('the theme toggle switches, is remembered and saved to the profile (FR-1.2.4)', async () => {
    const calls = fakeApi({ 'GET /v1/me': ME, 'GET /v1/projects': { items: [] }, 'PATCH /v1/me': ME });
    renderAt('/');
    await screen.findByText('@member1');
    const toggle = await screen.findByRole('button', { name: /theme/ });
    const before = document.documentElement.dataset.theme;
    toggle.click();
    await waitFor(() => expect(document.documentElement.dataset.theme).not.toBe(before));
    expect(localStorage.getItem('rox.theme')).toBe(document.documentElement.dataset.theme);
    await waitFor(() => expect(calls.find((c) => c.method === 'PATCH')?.body).toEqual({ theme: document.documentElement.dataset.theme }));
  });

  it('takes the theme from the profile', async () => {
    fakeApi({ 'GET /v1/me': { ...ME, theme: 'dark' }, 'GET /v1/projects': { items: [] } });
    renderAt('/');
    await waitFor(() => expect(document.documentElement.dataset.theme).toBe('dark'));
  });
});

describe('base path helpers', () => {
  it('builds sign-in URLs that return to the current page', () => {
    const loc = { pathname: `${import.meta.env.BASE_URL.replace(/\/$/, '')}/alpha/wiki/doc`, search: '?x=1' } as Location;
    expect(currentAppPath(loc)).toBe('/alpha/wiki/doc?x=1');
    expect(signInUrl('/alpha/wiki/doc')).toMatch(/\/auth\/login\?return=%2Falpha%2Fwiki%2Fdoc$/);
  });
});
