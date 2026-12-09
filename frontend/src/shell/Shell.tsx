import { useEffect, useRef, useState } from 'react';
import { NavLink, Outlet, useNavigate, useParams } from 'react-router';
import { useMe } from '../app/me';
import { useProjectEvents, type LiveState } from '../app/events';
import { useTheme } from '../app/theme';
import { url } from '../app/base';
import { api, getCsrfToken } from '../api/client';
import { NewProjectDialog } from '../pages/NewProjectDialog';
import { Bell } from './Bell';
import { ProjectSwitcher } from './ProjectSwitcher';
import { Avatar } from '../components/Avatar';
import { Button } from '../components/Button';
import { Menu } from '../components/Menu';
import { HeaderSearch } from '../features/search/HeaderSearch';
import s from './Shell.module.css';

export const TABS = [
  { path: 'agent', label: 'Agent' },
  { path: 'task', label: 'Task' },
  { path: 'wiki', label: 'Wiki' },
] as const;

const LIVE_WORD: Record<LiveState, string> = { connecting: 'Connecting', live: 'Live', offline: 'Offline' };

/** Sign-out is a real form POST, so the browser follows the redirect to the provider's end-session page (FR-1.1.6). */
function signOut() {
  const f = document.createElement('form');
  f.method = 'post';
  f.action = url('/auth/logout');
  const t = document.createElement('input');
  t.type = 'hidden';
  t.name = '_csrf';
  t.value = getCsrfToken();
  f.appendChild(t);
  document.body.appendChild(f);
  f.submit();
}

export function Shell() {
  const { key } = useParams();
  const me = useMe();
  const { theme, resolved, setTheme } = useTheme();
  const live = useProjectEvents(key);
  const navigate = useNavigate();
  const [creating, setCreating] = useState(false);
  const user = me.data && !me.data.bootstrap ? me.data : null;

  // The theme lives in the profile (FR-1.2.4); localStorage only avoids a flash before it loads
  const synced = useRef(false);
  useEffect(() => {
    if (!synced.current && user?.theme) {
      synced.current = true;
      if (user.theme !== theme) setTheme(user.theme);
    }
  }, [user?.theme, theme, setTheme]);
  const toggle = () => {
    const next = resolved === 'dark' ? 'light' : 'dark';
    setTheme(next);
    if (user) void api.PATCH('/v1/me', { body: { theme: next } });
  };

  const accountItems = [
    ...(user ? [{ label: 'Profile and API tokens', onSelect: () => navigate('/settings/profile') }] : []),
    ...(me.data?.siteAdmin ? [{ label: 'Admin', onSelect: () => navigate('/admin/users') }] : []),
    { label: 'Sign out', onSelect: signOut },
  ];

  return (
    <div className={s.app}>
      <header className={s.topbar}>
        <NavLink to="/" className={s.brand}><img src={`${import.meta.env.BASE_URL}favicon.png`} alt="" width="22" height="22" />Roxpust</NavLink>
        {user && <ProjectSwitcher current={key} onNew={() => setCreating(true)} />}
        {key && (
          <nav aria-label="Project tabs" className={s.tabs}>
            {TABS.map((t) => (
              <NavLink key={t.path} to={`/${key}/${t.path}`} className={({ isActive }) => (isActive ? s.on : undefined)}>{t.label}</NavLink>
            ))}
            <NavLink to={`/${key}/settings`} className={({ isActive }) => (isActive ? s.on : undefined)}>Settings</NavLink>
          </nav>
        )}
        <span className={s.grow} />
        {key && user && <HeaderSearch projectKey={key} />}
        <Button variant="ghost" icon aria-label={resolved === 'dark' ? 'Use light theme' : 'Use dark theme'} onClick={toggle}>◐</Button>
        {user && <Bell />}
        {me.data && (
          <Menu label="Account" trigger={<Avatar name={me.data.displayName} src={me.data.avatarUrl} />} items={accountItems} />
        )}
      </header>
      <main className={s.main}><Outlet /></main>
      <NewProjectDialog open={creating} onClose={() => setCreating(false)} />
      <footer className={s.statusbar}>
        {key && <span className={s.live} data-state={live}><span className={s.dot} aria-hidden="true" />{LIVE_WORD[live]}</span>}
        <span className={s.grow} />
        {me.data && <span>@{me.data.handle}</span>}
      </footer>
    </div>
  );
}
