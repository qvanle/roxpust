import { useState } from 'react';
import { Link, Navigate } from 'react-router';
import { useMe } from '../app/me';
import { useMyProjects, ROLE_LABEL } from '../app/projects';
import { Button } from '../components/Button';
import { Pill } from '../components/Pill';
import { NewProjectDialog } from './NewProjectDialog';
import s from './Pages.module.css';

/**
 * <base>/ opens the project I visited last (FR-1.4.9); otherwise my projects, or the empty state with
 * New project for someone in none (AC-1.4.10).
 */
export function Home() {
  const me = useMe();
  const projects = useMyProjects();
  const [creating, setCreating] = useState(false);

  if (projects.isPending || me.isPending) return null;
  const all = projects.data ?? [];
  const last = all.find((p) => p.state === 'active' && p.lastVisitedAt);
  if (last) return <Navigate to={`/${last.key}`} replace />;

  const bootstrap = me.data?.bootstrap;
  return (
    <section className={s.page} aria-labelledby="h">
      <h1 id="h" className={s.title}>{me.data ? `Welcome, ${me.data.displayName}` : 'Roxpust'}</h1>
      {bootstrap ? (
        <p className={s.muted}>You are signed in as the bootstrap admin. It cannot join or create projects; use <Link to="/admin/users">Admin</Link> to make a site admin.</p>
      ) : all.length === 0 ? (
        <>
          <p className={s.muted}>You are not in any project yet. Ask a project owner for an invite, or start one.</p>
          <p><Button variant="primary" onClick={() => setCreating(true)}>New project</Button></p>
        </>
      ) : (
        <>
          <ul className={s.list} aria-label="Your projects">
            {all.map((p) => (
              <li key={p.key} className={s.listItem}>
                <Link to={`/${p.key}`}><strong>{p.name}</strong></Link>
                <span className={s.mono}>{p.key}</span>
                <span className={s.grow} />
                {p.state === 'archived' && <Pill tone="grey">Archived</Pill>}
                <Pill tone="blue" dot={false}>{ROLE_LABEL[p.role]}</Pill>
              </li>
            ))}
          </ul>
          <p><Button onClick={() => setCreating(true)}>New project</Button></p>
        </>
      )}
      <NewProjectDialog open={creating} onClose={() => setCreating(false)} />
    </section>
  );
}
