// A sprint (FR-3.4): its header from the cycle doc, then the board or the list. Owners and Admins start and close it.
// A closed sprint is read-only but still shows its stories and counts (FR-3.4.12).
import { useRef, useState } from 'react';
import { Link, NavLink, useLocation, useParams } from 'react-router';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { api } from '../../api/client';
import { call, message } from '../../api/call';
import { canWrite, useProject } from '../../app/projects';
import { Button } from '../../components/Button';
import { Dialog } from '../../components/Dialog';
import { Menu } from '../../components/Menu';
import { useToast } from '../../components/Toast';
import f from '../../components/Form.module.css';
import {
  STATUSES, STATUS_LABEL, sprintKeys, storyKeys, useBoardPrefs, useSprint, useSprints, useStories, type Sprint, type Story, type StoryStatus,
} from './api';
import { SprintReport } from './Report';
import { StatusPill, StoryMarks } from './Status';
import { moveItems, useStoryMoves, type StoryMoves } from './StoryMoves';
import s from './Task.module.css';

const PRIORITY_LABEL = { urgent: 'Urgent', high: 'High', medium: 'Medium', low: 'Low' } as const;

/** Planned, Active or Closed by word and shape, never colour alone (FR-3.4.5). */
export function SprintState({ state }: { state: Sprint['state'] }) {
  const word = state === 'active' ? 'Active' : state === 'planned' ? 'Planned' : 'Closed';
  return <span className={s.sprintState} data-state={state}>{word}</span>;
}

export function formatRange(a?: string, b?: string) {
  const fmt = (d: string) => new Date(`${d}T00:00:00`).toLocaleDateString(undefined, { day: 'numeric', month: 'short' });
  if (!a && !b) return 'No dates yet';
  return `${a ? fmt(a) : '?'} – ${b ? fmt(b) : '?'}`;
}

export function SprintPage({ view, sprintId: given }: { view: 'board' | 'list' | 'report'; sprintId?: string }) {
  const { key = '', sprintId: routed = '' } = useParams();
  const sprintId = given ?? routed;
  const sprint = useSprint(key, sprintId);
  const stories = useStories(key, { sprint: sprintId }, !!sprint.data);
  const sprints = useSprints(key);
  const project = useProject(key);
  const moves = useStoryMoves(key);
  if (sprint.isPending) return <div className={s.page}><p className={s.muted}>Loading…</p></div>;
  if (sprint.isError) return <div className={s.page}><p role="alert">{message(sprint.error)}</p></div>;
  const sp = sprint.data;
  const editable = canWrite(project.data?.role) && project.data?.state === 'active' && sp.state !== 'closed';
  const items = stories.data ?? [];
  return (
    <div className={`${s.page} ${s.pageWide}`}>
      <SprintHeader projectKey={key} sprint={sp} stories={items} />
      <nav className={s.views} aria-label="Sprint views">
        <NavLink to={`/${key}/task/-/sprint/${sp.id}`} end className={({ isActive }) => (isActive ? s.viewOn : s.view)}>Board</NavLink>
        <NavLink to={`/${key}/task/-/sprint/${sp.id}/list`} className={({ isActive }) => (isActive ? s.viewOn : s.view)}>List</NavLink>
        <NavLink to={`/${key}/task/-/sprint/${sp.id}/report`} className={({ isActive }) => (isActive ? s.viewOn : s.view)}>Report</NavLink>
      </nav>
      {stories.isError ? <p role="alert">{message(stories.error)}</p>
        : view === 'report' ? <SprintReport projectKey={key} sprint={sp} />
        : view === 'board'
          ? <Board projectKey={key} stories={items} sprints={sprints.data ?? []} editable={editable} moves={moves} />
          : <SprintList projectKey={key} stories={items} sprints={sprints.data ?? []} editable={editable} moves={moves} />}
      {moves.dialog}
    </div>
  );
}

/** Name, dates, days left, goal, done of total and the cycle doc, all read-only here (FR-3.4.1, FR-3.4.6). */
function SprintHeader({ projectKey, sprint, stories }: { projectKey: string; sprint: Sprint; stories: Story[] }) {
  const qc = useQueryClient();
  const toast = useToast();
  const [closing, setClosing] = useState(false);
  const start = useMutation({
    mutationFn: () => call(api.POST('/v1/projects/{key}/sprints/{sprint}/start', { params: { path: { key: projectKey, sprint: sprint.id } } })),
    onSuccess: () => { toast(`${sprint.title} started`); void qc.invalidateQueries({ queryKey: sprintKeys.all(projectKey) }); },
    onError: (e) => toast(message(e), 'error'),
  });
  return (
    <section className={s.sprintHead} aria-label="Sprint">
      <div className={s.sprintTitleRow}>
        <h1 className={s.title}>{sprint.title}</h1>
        <SprintState state={sprint.state} />
        <span className={s.headEnd}>
          {sprint.canManage && sprint.state === 'planned' && <Button size="sm" variant="primary" disabled={start.isPending} onClick={() => start.mutate()}>Start</Button>}
          {sprint.canManage && sprint.state === 'active' && <Button size="sm" onClick={() => setClosing(true)}>Close</Button>}
        </span>
      </div>
      <dl className={s.sprintFacts}>
        <div><dt>Dates</dt><dd>{formatRange(sprint.start, sprint.end)}</dd></div>
        {sprint.daysLeft != null && <div><dt>Left</dt><dd>{sprint.daysLeft} {sprint.daysLeft === 1 ? 'day' : 'days'} left</dd></div>}
        <div><dt>Done</dt><dd>{sprint.done} of {sprint.total} done</dd></div>
        <div><dt>Cycle doc</dt><dd><Link to={`/${projectKey}/wiki/${sprint.slug}`}>{sprint.title}</Link>{!sprint.ratified && <span className={s.muted}> · Draft</span>}</dd></div>
      </dl>
      {sprint.changedSinceRatified && (
        <p className={s.changedBanner} role="status">
          Cycle doc changed since ratified: <Link to={`/${projectKey}/wiki/${sprint.slug}`}>{sprint.title}</Link> is Draft again.
          {sprint.state === 'active' ? ' The sprint goes on; ratify the cycle doc again to agree the change.' : ' Ratify it again before the sprint starts.'}
        </p>
      )}
      {sprint.goal && <p className={s.goal}><strong>Goal:</strong> {sprint.goal}</p>}
      {closing && <CloseSprint projectKey={projectKey} sprint={sprint} stories={stories} onClose={() => setClosing(false)} />}
    </section>
  );
}

/** Close: each open story goes to a sprint or the backlog, by default the plan's next Planned sprint (FR-3.4.11). */
function CloseSprint({ projectKey, sprint, stories, onClose }: { projectKey: string; sprint: Sprint; stories: Story[]; onClose: () => void }) {
  const sprints = useSprints(projectKey);
  const open = stories.filter((x) => x.status !== 'done');
  const targets = (sprints.data ?? []).filter((x) => x.state !== 'closed' && x.id !== sprint.id);
  const [where, setWhere] = useState<Record<string, string>>(() => Object.fromEntries(open.map((x) => [x.ref, sprint.closeDefault ?? ''])));
  const qc = useQueryClient();
  const toast = useToast();
  const close = useMutation({
    mutationFn: () => call(api.POST('/v1/projects/{key}/sprints/{sprint}/close', {
      params: { path: { key: projectKey, sprint: sprint.id } },
      body: { placements: open.map((x) => ({ story: x.ref, sprintId: where[x.ref] || undefined })) },
    })),
    onSuccess: () => {
      toast(`${sprint.title} closed`);
      void qc.invalidateQueries({ queryKey: sprintKeys.all(projectKey) });
      void qc.invalidateQueries({ queryKey: storyKeys.all(projectKey) });
      onClose();
    },
    onError: (e) => toast(message(e), 'error'),
  });
  return (
    <Dialog open title={`Close ${sprint.title}`} onClose={onClose}
      footer={<><Button onClick={onClose}>Cancel</Button><Button variant="primary" disabled={close.isPending} onClick={() => close.mutate()}>Close sprint</Button></>}>
      {open.length === 0 ? <p>Every story is Done.</p> : (
        <table className={`${s.table} ${s.closeTable}`} aria-label="Open stories">
          <thead><tr><th>Story</th><th>Status</th><th>Goes to</th></tr></thead>
          <tbody>
            {open.map((x) => (
              <tr key={x.id}>
                <td><span className={s.ref}>{x.ref}</span> {x.title}</td>
                <td><StatusPill status={x.status} /></td>
                <td>
                  <select className={f.select} aria-label={`Where ${x.ref} goes`} value={where[x.ref]}
                    onChange={(e) => setWhere({ ...where, [x.ref]: e.target.value })}>
                    <option value="">Backlog</option>
                    {targets.map((t) => <option key={t.id} value={t.id}>{t.title}</option>)}
                  </select>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <p className={s.muted}>Done stories stay in this sprint. A move waiting for approval goes along with its story.</p>
    </Dialog>
  );
}

function useDrag() {
  const ref = useRef<Story | null>(null);
  const [dragging, setDragging] = useState<Story | null>(null);
  const set = (st: Story | null) => { ref.current = st; setDragging(st); };
  return { dragging, dragged: () => ref.current, set };
}

/** One column per status (FR-3.4.7); swimlanes by assignee, kept per user (FR-3.4.8). */
function Board({ projectKey, stories, sprints, editable, moves }: {
  projectKey: string; stories: Story[]; sprints: Sprint[]; editable: boolean; moves: StoryMoves;
}) {
  const prefs = useBoardPrefs(projectKey);
  const qc = useQueryClient();
  // shown at once, kept on the server for the next visit (FR-3.4.8)
  const [chosen, setChosen] = useState<boolean | null>(null);
  const lanesOn = chosen ?? prefs.data?.swimlanes ?? false;
  const toggle = useMutation({
    mutationFn: (on: boolean) => call(api.PUT('/v1/projects/{key}/board-prefs', { params: { path: { key: projectKey } }, body: { swimlanes: on } })),
    onSuccess: (d) => qc.setQueryData([projectKey, 'board-prefs'], d),
    onError: () => setChosen(null),
  });
  const drag = useDrag();
  const lanes: { id: string; title: string; items: Story[] }[] = [];
  if (lanesOn) {
    const by = new Map<string, { id: string; title: string; items: Story[] }>();
    for (const st of stories) {
      const id = st.assignee?.id ?? 'none';
      if (!by.has(id)) by.set(id, { id, title: st.assignee?.displayName ?? 'Unassigned', items: [] });
      by.get(id)!.items.push(st);
    }
    lanes.push(...[...by.values()].sort((a, b) => (a.id === 'none' ? 1 : b.id === 'none' ? -1 : a.title.localeCompare(b.title))));
    if (!by.has('none')) lanes.push({ id: 'none', title: 'Unassigned', items: [] });
  } else {
    lanes.push({ id: 'all', title: '', items: stories });
  }
  return (
    <div>
      <label className={`${f.check} ${s.laneToggle}`}>
        <input type="checkbox" checked={lanesOn} disabled={prefs.isPending} onChange={(e) => { setChosen(e.target.checked); toggle.mutate(e.target.checked); }} /> Swimlanes by assignee
      </label>
      <div className={s.board} role="region" aria-label="Board">
        {lanes.map((lane) => (
          <section key={lane.id} className={s.lane} aria-label={lanesOn ? `Lane ${lane.title}` : undefined}>
            {lanesOn && <h2 className={s.laneTitle}>{lane.title} <span className={s.count}>{lane.items.length}</span></h2>}
            <div className={s.columns}>
              {STATUSES.map((st) => (
                <Column key={st} status={st} stories={lane.items.filter((x) => x.status === st)} projectKey={projectKey} sprints={sprints}
                  editable={editable} moves={moves} drag={drag} />
              ))}
            </div>
          </section>
        ))}
      </div>
    </div>
  );
}

function Column({ status, stories, projectKey, sprints, editable, moves, drag }: {
  status: StoryStatus; stories: Story[]; projectKey: string; sprints: Sprint[]; editable: boolean; moves: StoryMoves; drag: ReturnType<typeof useDrag>;
}) {
  const [over, setOver] = useState(false);
  const { pathname } = useLocation();
  return (
    <div className={`${s.column} ${over ? s.dropOver : ''}`} role="list" aria-label={`${STATUS_LABEL[status]}, ${stories.length}`} data-status={status}
      onDragOver={(e) => { const d = drag.dragged(); if (d && editable) { e.preventDefault(); setOver(d.status !== status); } }}
      onDragLeave={() => setOver(false)}
      onDrop={(e) => { e.preventDefault(); setOver(false); const d = drag.dragged(); drag.set(null); if (d && d.status !== status) moves.status(d, status); }}>
      <h3 className={s.columnTitle}>{STATUS_LABEL[status]} <span className={s.count}>{stories.length}</span></h3>
      {stories.map((st) => (
        <article key={st.id} role="listitem" className={`${s.card} ${drag.dragging?.id === st.id ? s.dragged : ''}`} data-ref={st.ref}
          aria-label={`${st.ref} ${st.title}`} draggable={editable} tabIndex={0}
          onDragStart={(e) => { e.dataTransfer.clearData(); e.dataTransfer.effectAllowed = 'move'; e.dataTransfer.setData('text/plain', st.ref); drag.set(st); }}
          onDragEnd={() => drag.set(null)}>
          <div className={s.cardTop}>
            <span className={s.ref}>{st.ref}</span>
            {editable && <Menu label={`Move ${st.ref}`} trigger="Move to…" items={moveItems(moves, st, sprints)} />}
          </div>
          <Link className={s.storyLink} draggable={false} to={`/${projectKey}/task/${st.ref}`} state={{ from: pathname }}>{st.title}</Link>
          <div className={s.cardMeta}>
            <span>{PRIORITY_LABEL[st.priority]}</span>
            {st.assignee && <span>{st.assignee.displayName}</span>}
            {st.subtasksTotal > 0 && <span>{st.subtasksDone}/{st.subtasksTotal} sub-tasks</span>}
            <StoryMarks story={st} />
          </div>
        </article>
      ))}
    </div>
  );
}

/** The sprint in rank order; drag or Move to… re-ranks (FR-3.4.9, FR-3.4.10). */
function SprintList({ projectKey, stories, sprints, editable, moves }: {
  projectKey: string; stories: Story[]; sprints: Sprint[]; editable: boolean; moves: StoryMoves;
}) {
  const drag = useDrag();
  const [over, setOver] = useState<string | null>(null);
  const { pathname } = useLocation();
  return (
    <table className={s.table} aria-label="Sprint stories">
      <thead><tr><th aria-label="Drag" /><th>ID</th><th>Title</th><th>Status</th><th>Priority</th><th>Assignee</th><th aria-label="Actions" /></tr></thead>
      <tbody>
        {stories.map((st) => (
          <tr key={st.id} data-ref={st.ref} tabIndex={-1} draggable={editable} className={`${over === st.id ? s.dropOver : ''} ${drag.dragging?.id === st.id ? s.dragged : ''}`}
            onDragStart={(e) => { e.dataTransfer.clearData(); e.dataTransfer.effectAllowed = 'move'; e.dataTransfer.setData('text/plain', st.ref); drag.set(st); }}
            onDragEnd={() => drag.set(null)}
            onDragOver={(e) => { const d = drag.dragged(); if (d) { e.preventDefault(); if (d.id !== st.id) setOver(st.id); } }}
            onDragLeave={() => setOver(null)}
            onDrop={(e) => { e.preventDefault(); setOver(null); const d = drag.dragged(); drag.set(null); if (d && d.id !== st.id) moves.place(d, { kind: 'rank', before: st.ref }); }}>
            <td className={s.grip} aria-hidden>{editable ? '⠿' : ''}</td>
            <td className={s.ref}>{st.ref}</td>
            <td><Link className={s.storyLink} draggable={false} to={`/${projectKey}/task/${st.ref}`} state={{ from: pathname }}>{st.title}</Link></td>
            <td><span className={s.marks}><StatusPill status={st.status} /><StoryMarks story={st} /></span></td>
            <td>{PRIORITY_LABEL[st.priority]}</td>
            <td>{st.assignee?.displayName ?? <span className={s.muted}>—</span>}</td>
            <td>{editable && <Menu label={`Move ${st.ref}`} trigger="Move to…" items={moveItems(moves, st, sprints)} />}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}
