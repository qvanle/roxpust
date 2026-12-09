import { useState } from 'react';
import { NavLink, Outlet, useParams } from 'react-router';
import { canWrite, useProject } from '../../app/projects';
import { Button } from '../../components/Button';
import { useSprints } from './api';
import { NewSprintDialog } from './NewSprint';
import { useApprovals } from './Waiting';
import s from './Task.module.css';

const tab = ({ isActive }: { isActive: boolean }) => `${s.tab} ${isActive ? s.tabOn : ''}`;

/**
 * /<key>/task/*: the Task page (FR-3). Its views first (Overview, the default; Backlog; Calendar; Waiting), then every
 * Active and Planned sprint as a tab of its own, by start date (FR-3.4.3).
 */
export function TaskLayout() {
  const { key = '' } = useParams();
  const sprints = useSprints(key);
  const shown = (sprints.data ?? []).filter((x) => x.state === 'active' || x.state === 'planned')
    .sort((a, b) => (a.start ?? '9999').localeCompare(b.start ?? '9999'));
  const project = useProject(key);
  const canEdit = canWrite(project.data?.role) && project.data?.state === 'active';
  const waiting = (useApprovals(key).data ?? []).filter((a) => a.canDecide).length;
  const [making, setMaking] = useState(false);
  return (
    <div className={s.task}>
      <nav className={s.head} aria-label="Task views">
        <div className={s.tabs}>
          <NavLink to={`/${key}/task`} end className={tab}>Overview</NavLink>
          <NavLink to={`/${key}/task/-/backlog`} className={tab}>Backlog</NavLink>
          <NavLink to={`/${key}/task/-/calendar`} className={tab}>Calendar</NavLink>
          <NavLink to={`/${key}/task/-/waiting`} className={tab}>
            Waiting{waiting > 0 && <span className={s.tabCount} aria-label={`, ${waiting} waiting on you`}>{waiting}</span>}
          </NavLink>
          {shown.length > 0 && <span className={s.tabSep} aria-hidden="true" />}
          {shown.map((sp) => (
            <NavLink key={sp.id} to={`/${key}/task/-/sprint/${sp.id}`} className={tab} title={`${sp.title} (${sp.state === 'active' ? 'Active' : 'Planned'})`}>
              <span className={s.tabDot} data-state={sp.state} aria-hidden="true" />{sp.title.split(':')[0]}
            </NavLink>
          ))}
        </div>
        {canEdit && <span className={s.headEnd}><Button size="sm" variant="primary" onClick={() => setMaking(true)}>+ New sprint</Button></span>}
      </nav>
      {making && <NewSprintDialog projectKey={key} onClose={() => setMaking(false)} />}
      <div className={s.body}>
        <Outlet />
      </div>
    </div>
  );
}
