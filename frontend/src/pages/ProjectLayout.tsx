import { useEffect } from 'react';
import { Navigate, Outlet, useLocation, useParams } from 'react-router';
import { ApiError } from '../api/call';
import { useMe } from '../app/me';
import { rememberVisit, useProject } from '../app/projects';
import f from '../components/Form.module.css';
import s from './Pages.module.css';

const TABS = ['wiki', 'task', 'agent', 'plugin', 'settings'] as const;
type Tab = (typeof TABS)[number];

function tabOf(pathname: string, key: string): Tab | null {
  const rest = pathname.split(`/${key}/`)[1] ?? '';
  const t = rest.split('/')[0] as Tab;
  return TABS.includes(t) ? t : null;
}

/**
 * Everything under /<key>. A stranger and an unknown key get the same page (FR-1.4.7); an old key moves to the
 * current one (FR-1.4.5); each tab opened is remembered for the next visit (FR-1.4.4).
 */
export function ProjectLayout() {
  const { key = '' } = useParams();
  const project = useProject(key);
  const { pathname } = useLocation();
  const tab = tabOf(pathname, key);
  const current = project.data?.key;
  const isMember = !!project.data?.role;
  // The save needs the CSRF token that /v1/me brings, and the project can arrive first
  const signedIn = !!useMe().data;

  useEffect(() => {
    if (signedIn && current && current === key && tab && isMember) void rememberVisit(key, tab);
  }, [signedIn, current, key, tab, isMember]);

  if (project.isPending) return null;
  if (project.error) {
    const notFound = project.error instanceof ApiError && project.error.status === 404;
    return (
      <section className={s.page} aria-labelledby="h">
        <h1 id="h" className={s.title}>{notFound ? 'Project not found' : 'Could not load the project'}</h1>
        <p className={s.muted}>{notFound ? 'There is no project here, or you are not a member of it.' : 'Try again in a moment.'}</p>
      </section>
    );
  }
  if (current && current !== key) {
    return <Navigate to={pathname.replace(`/${key}`, `/${current}`)} replace />;
  }
  return (
    <>
      {project.data?.siteAdminView && (
        <div className={f.banner} role="note" style={{ margin: '12px 16px 0' }}>
          You are viewing this project as a site admin, not a member. Your visit is recorded in its audit log.
        </div>
      )}
      {project.data?.state === 'archived' && (
        <div className={f.banner} role="note" style={{ margin: '12px 16px 0' }}>This project is archived and read-only.</div>
      )}
      {project.data?.state === 'deletion_pending' && (
        <div className={f.banner} role="note" style={{ margin: '12px 16px 0' }}>
          This project is set for deletion and will be erased on {new Date(project.data.purgeAt ?? '').toLocaleDateString()}.
        </div>
      )}
      <Outlet />
    </>
  );
}

/** /<key> alone opens the tab I used last there, or the wiki (FR-1.4.4). */
export function ProjectEntry() {
  const { key = '' } = useParams();
  const project = useProject(key);
  if (!project.data) return null;
  return <Navigate to={`/${project.data.key}/${project.data.lastTab ?? 'wiki'}`} replace />;
}
