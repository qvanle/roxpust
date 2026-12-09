// The backlog (FR-3.3): every story not in a sprint, in one rank order. Filters narrow the view and never change the
// rank; a drag or Move to… under a filter places the story beside the one named, in the full order (FR-3.3.3).
import { Fragment, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { Link, useLocation, useParams } from 'react-router';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { api } from '../../api/client';
import { call, message } from '../../api/call';
import { Button } from '../../components/Button';
import { Dialog } from '../../components/Dialog';
import { Menu, type MenuItem } from '../../components/Menu';
import { useToast } from '../../components/Toast';
import f from '../../components/Form.module.css';
import { canManage, canWrite, useProject } from '../../app/projects';
import { BASE } from '../../app/base';
import { CsvImportDialog } from './CsvImport';
import { useDocTree } from '../wiki/api';
import {
  PRIORITIES, STATUSES, STATUS_LABEL, filterKeys, place, storyKeys, useCreateStory, useFilters, useLabels, useMembers, useSprints, useStoryPages,
  type Placement, type SavedFilterQuery, type Sprint, type Story, type StoryPriority, type StoryQuery, type StoryStatus,
} from './api';
import { StatusPill, StoryMarks } from './Status';
import s from './Task.module.css';

const PRIORITY_LABEL: Record<StoryPriority, string> = { urgent: 'Urgent', high: 'High', medium: 'Medium', low: 'Low' };

/** One choice per filter in the bar; empty means any. */
type Filters = { status: string; priority: string; label: string; assignee: string; tactic: string; q: string; saved: string };
const NONE: Filters = { status: '', priority: '', label: '', assignee: '', tactic: '', q: '', saved: '' };

function toQuery(v: Filters): StoryQuery {
  const q: StoryQuery = { sprint: 'none' };
  if (v.status) q.status = [v.status as StoryStatus];
  if (v.priority) q.priority = [v.priority as StoryPriority];
  if (v.label) q.label = [v.label];
  if (v.assignee) q.assignee = [v.assignee];
  if (v.tactic) q.tactic = [v.tactic];
  if (v.q.trim()) q.q = v.q.trim();
  if (v.saved) q.filter = v.saved;
  return q;
}

function toSaved(v: Filters): SavedFilterQuery {
  const q = toQuery(v);
  return { status: q.status, priority: q.priority, label: q.label, assignee: q.assignee, tactic: q.tactic, q: q.q };
}

/** Moves a story and refetches; a version conflict says so and the list shows where it really is (FR-3.4.15). */
function usePlace(key: string) {
  const qc = useQueryClient();
  const toast = useToast();
  return useMutation({
    mutationFn: ({ story, to }: { story: Story; to: Placement }) => place(key, story, to),
    onError: (e) => toast(message(e), 'error'),
    onSettled: () => qc.invalidateQueries({ queryKey: storyKeys.all(key) }),
  });
}

export function BacklogPage() {
  const { key = '' } = useParams();
  const [v, setV] = useState<Filters>(NONE);
  const [grouped, setGrouped] = useState(false);
  const [adding, setAdding] = useState<string | null>(null);   // a story's ref: the new-story row sits under it
  const [saving, setSaving] = useState(false);
  // The dragged story is read from a ref: the first dragover can come before React re-renders, and an
  // unhandled drop would let the browser follow the row's link
  const [dragging, setDraggingState] = useState<Story | null>(null);
  const dragRef = useRef<Story | null>(null);
  const setDragging = (st: Story | null) => { dragRef.current = st; setDraggingState(st); };
  const dragged = () => dragRef.current;
  const query = useMemo(() => toQuery(v), [v]);
  const list = useStoryPages(key, query);
  const labels = useLabels(key);
  const members = useMembers(key);
  const sprints = useSprints(key);
  const filters = useFilters(key);
  const tree = useDocTree(key);
  const placeIt = usePlace(key);
  const tactics = (tree.data?.items ?? []).filter((d) => d.type === 'tactic');
  const open = (sprints.data ?? []).filter((x) => x.state !== 'closed');
  const stories = useMemo(() => list.data?.pages.flatMap((pg) => pg.items) ?? [], [list.data]);
  const more = useMoreOnScroll(list.hasNextPage && !list.isFetchingNextPage, () => void list.fetchNextPage());
  const project = useProject(key);
  const canEdit = canWrite(project.data?.role) && project.data?.state === 'active';
  const canImport = canManage(project.data?.role) && project.data?.state === 'active';
  const [importing, setImporting] = useState(false);
  const filtered = Object.entries(v).some(([, x]) => x !== '');
  const set = (patch: Partial<Filters>) => setV((o) => ({ ...o, ...patch }));

  const move = (story: Story, to: Placement) => placeIt.mutate({ story, to });

  const groups = useMemo(() => {
    if (!grouped) return [{ id: 'all', title: '', items: stories }];
    const by = new Map<string, { id: string; title: string; items: Story[] }>();
    for (const st of stories) {
      const id = st.tactic?.id ?? 'none';
      if (!by.has(id)) by.set(id, { id, title: st.tactic?.title ?? 'No tactic', items: [] });
      by.get(id)!.items.push(st);
    }
    return [...by.values()].sort((a, b) => (a.id === 'none' ? 1 : b.id === 'none' ? -1 : a.title.localeCompare(b.title)));
  }, [grouped, stories]);

  return (
    <div className={s.page}>
      <div className={s.listHead}>
        <h1 className={s.title}>Backlog</h1>
        <span className={s.muted}>{list.isSuccess ? `${stories.length}${list.hasNextPage ? '+' : ''} ${stories.length === 1 && !list.hasNextPage ? 'story' : 'stories'}` : ''}</span>
        {canEdit && <NewStory projectKey={key} />}
        <span className={s.grow} />
        <a className={s.headLink} href={`${BASE}api/v1/projects/${encodeURIComponent(key)}/stories/export.csv`} download>Export CSV</a>
        {canImport && <Button size="sm" onClick={() => setImporting(true)}>Import CSV…</Button>}
      </div>
      {importing && <CsvImportDialog projectKey={key} onClose={() => setImporting(false)} />}

      <div className={s.filters} role="group" aria-label="Filters">
        <select className={f.select} aria-label="Status" value={v.status} onChange={(e) => set({ status: e.target.value })}>
          <option value="">Any status</option>
          {STATUSES.map((x) => <option key={x} value={x}>{STATUS_LABEL[x]}</option>)}
        </select>
        <select className={f.select} aria-label="Tactic" value={v.tactic} onChange={(e) => set({ tactic: e.target.value })}>
          <option value="">Any tactic</option>
          {tactics.map((t) => <option key={t.id} value={t.id}>{t.title}</option>)}
          <option value="none">No tactic</option>
        </select>
        <select className={f.select} aria-label="Label" value={v.label} onChange={(e) => set({ label: e.target.value })}>
          <option value="">Any label</option>
          {(labels.data ?? []).map((l) => <option key={l.id} value={l.id}>{l.name}</option>)}
        </select>
        <select className={f.select} aria-label="Assignee" value={v.assignee} onChange={(e) => set({ assignee: e.target.value })}>
          <option value="">Anyone</option>
          <option value="none">Unassigned</option>
          {(members.data ?? []).map((m) => <option key={m.user.id} value={m.user.id}>{m.user.displayName}</option>)}
        </select>
        <select className={f.select} aria-label="Priority" value={v.priority} onChange={(e) => set({ priority: e.target.value })}>
          <option value="">Any priority</option>
          {PRIORITIES.map((x) => <option key={x} value={x}>{PRIORITY_LABEL[x]}</option>)}
        </select>
        <input className={f.input} type="search" aria-label="Search stories" placeholder="Title or ID" value={v.q}
          onChange={(e) => set({ q: e.target.value })} />
        <select className={f.select} aria-label="Saved filter" value={v.saved} onChange={(e) => set({ saved: e.target.value })}>
          <option value="">No saved filter</option>
          {(filters.data ?? []).map((x) => <option key={x.id} value={x.id}>{x.name}</option>)}
        </select>
        {filtered && <Button size="sm" onClick={() => setV(NONE)}>Clear</Button>}
        {filtered && canEdit && <Button size="sm" onClick={() => setSaving(true)}>Save filter</Button>}
        <label className={f.check}>
          <input type="checkbox" checked={grouped} onChange={(e) => setGrouped(e.target.checked)} /> Group by tactic
        </label>
      </div>

      {canEdit && open.length > 0 && (
        <div className={s.dropZones} aria-label="Sprints">
          <span className={s.muted}>Drop on a sprint:</span>
          {open.map((sp) => (
            <SprintDrop key={sp.id} sprint={sp} dragged={dragged}
              onDrop={(st) => move(st, { kind: 'plan', sprintId: sp.id })} />
          ))}
        </div>
      )}

      {list.isError ? <p className={s.muted}>{message(list.error)}</p> : (
        <table className={s.table} aria-label="Backlog">
          <thead>
            <tr>
              <th aria-label="Drag" />
              <th>ID</th><th>Title</th><th>Status</th><th>Priority</th><th>Assignee</th><th>Tactic</th><th>Labels</th><th>Due</th>
              <th aria-label="Actions" />
            </tr>
          </thead>
          {groups.map((g) => (
            <tbody key={g.id} aria-label={grouped ? `${g.title}, ${g.items.length}` : undefined}>
              {grouped && (
                <tr className={s.groupRow}>
                  <th colSpan={10} scope="rowgroup">{g.title} <span className={s.count}>{g.items.length}</span></th>
                </tr>
              )}
              {g.items.map((st) => (
                <Fragment key={st.id}>
                  <Row projectKey={key} story={st} canEdit={canEdit} sprints={open} dragging={dragging} dragged={dragged} setDragging={setDragging}
                    onMove={(to) => move(st, to)} onDropOn={(d) => d.id !== st.id && move(d, { kind: 'rank', before: st.ref })}
                    onAddBelow={() => setAdding(st.ref)} />
                  {adding === st.ref && (
                    <tr>
                      <td />
                      <td colSpan={9}><NewStory projectKey={key} after={st.ref} onDone={() => setAdding(null)} /></td>
                    </tr>
                  )}
                </Fragment>
              ))}
            </tbody>
          ))}
        </table>
      )}
      {list.hasNextPage && (
        <div ref={more} className={s.more}>
          <Button size="sm" disabled={list.isFetchingNextPage} onClick={() => void list.fetchNextPage()}>
            {list.isFetchingNextPage ? 'Loading…' : 'Show more'}
          </Button>
        </div>
      )}
      {list.isSuccess && stories.length === 0 && <p className={s.muted}>{filtered ? 'No story matches these filters.' : 'The backlog is empty.'}</p>}
      {saving && <SaveFilter projectKey={key} query={toSaved(v)} onClose={() => setSaving(false)} onSaved={(id) => setV({ ...NONE, saved: id })} />}
    </div>
  );
}

function Row({ projectKey, story, canEdit, sprints, dragging, dragged, setDragging, onMove, onDropOn, onAddBelow }: {
  projectKey: string; story: Story; canEdit: boolean; sprints: Sprint[]; dragging: Story | null; dragged: () => Story | null;
  setDragging: (s: Story | null) => void;
  onMove: (to: Placement) => void; onDropOn: (dragged: Story) => void; onAddBelow: () => void;
}) {
  const [over, setOver] = useState(false);
  const { pathname } = useLocation();
  const items: MenuItem[] = [
    { label: 'Move to top', onSelect: () => onMove({ kind: 'rank', to: 'top' }) },
    { label: 'Move to bottom', onSelect: () => onMove({ kind: 'rank', to: 'bottom' }) },
    ...sprints.map((sp) => ({ label: `Move to ${sp.title} sprint`, onSelect: () => onMove({ kind: 'plan', sprintId: sp.id }) })),
    { label: 'Add a story below', onSelect: onAddBelow },
  ];
  return (
    <tr className={`${over ? s.dropOver : ''} ${dragging?.id === story.id ? s.dragged : ''}`} data-ref={story.ref} tabIndex={-1}
      draggable={canEdit}
      onDragStart={(e) => {
        e.dataTransfer.clearData();
        e.dataTransfer.effectAllowed = 'move';
        e.dataTransfer.setData('text/plain', story.ref);
        setDragging(story);
      }}
      onDragEnd={() => setDragging(null)}
      onDragOver={(e) => { const d = dragged(); if (d) { e.preventDefault(); if (d.id !== story.id) setOver(true); } }}
      onDragLeave={() => setOver(false)}
      onDrop={(e) => { e.preventDefault(); setOver(false); const d = dragged(); if (d) onDropOn(d); setDragging(null); }}>
      <td className={s.grip} aria-hidden>{canEdit ? '⠿' : ''}</td>
      <td className={s.ref}>{story.ref}</td>
      <td><Link className={s.storyLink} draggable={false} to={`/${projectKey}/task/${story.ref}`} state={{ from: pathname }}>{story.title}</Link></td>
      <td><span className={s.marks}><StatusPill status={story.status} /><StoryMarks story={story} /></span></td>
      <td>{PRIORITY_LABEL[story.priority]}</td>
      <td>{story.assignee?.displayName ?? <span className={s.muted}>—</span>}</td>
      <td>{story.tactic ? <>{story.tactic.title}{story.tactic.state === 'archived' && <span className={s.muted}> · archived</span>}</> : <span className={s.muted}>—</span>}</td>
      <td><span className={s.labels}>{story.labels.map((l) => <span key={l.id} className={s.label} style={{ '--c': l.color } as React.CSSProperties}>{l.name}</span>)}</span></td>
      <td className={story.overdue ? s.overdue : undefined}>{story.dueDate ?? ''}</td>
      <td>{canEdit && <Menu label={`Move ${story.ref}`} trigger="Move to…" items={items} />}</td>
    </tr>
  );
}

function SprintDrop({ sprint, dragged, onDrop }: { sprint: Sprint; dragged: () => Story | null; onDrop: (s: Story) => void }) {
  const [over, setOver] = useState(false);
  return (
    <div className={`${s.dropZone} ${over ? s.dropOver : ''}`} data-sprint={sprint.title} aria-label={`${sprint.title} sprint`}
      onDragOver={(e) => { if (dragged()) { e.preventDefault(); setOver(true); } }}
      onDragLeave={() => setOver(false)}
      onDrop={(e) => { e.preventDefault(); setOver(false); const d = dragged(); if (d) onDrop(d); }}>
      <span className={s.sprintState} data-state={sprint.state}>{sprint.state === 'active' ? 'Active' : 'Planned'}</span> {sprint.title}
    </div>
  );
}

/** A title box: from the header the story lands at the bottom, from a row right under it (FR-3.3.7). */
function NewStory({ projectKey, after, onDone }: { projectKey: string; after?: string; onDone?: () => void }) {
  const [title, setTitle] = useState('');
  const create = useCreateStory(projectKey);
  const qc = useQueryClient();
  const toast = useToast();
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!title.trim()) return;
    create.mutate({ title: title.trim(), after }, {
      onSuccess: (st) => {
        toast(`${st.ref} created`);
        setTitle('');
        void qc.invalidateQueries({ queryKey: storyKeys.all(projectKey) });
        onDone?.();
      },
      onError: (err) => toast(message(err), 'error'),
    });
  };
  return (
    <form className={s.newStory} onSubmit={submit}>
      <input className={f.input} aria-label={after ? `New story under ${after}` : 'New story'} placeholder={after ? 'Title of the story under it' : 'New story title'}
        value={title} maxLength={200} autoFocus={!!after} onChange={(e) => setTitle(e.target.value)}
        onKeyDown={(e) => e.key === 'Escape' && onDone?.()} />
      <Button type="submit" size="sm" variant="primary" disabled={create.isPending || !title.trim()}>Add</Button>
      {onDone && <Button size="sm" onClick={onDone}>Cancel</Button>}
    </form>
  );
}

function SaveFilter({ projectKey, query, onClose, onSaved }: { projectKey: string; query: SavedFilterQuery; onClose: () => void; onSaved: (id: string) => void }) {
  const [name, setName] = useState('');
  const qc = useQueryClient();
  const toast = useToast();
  const save = useMutation({
    mutationFn: () => call(api.POST('/v1/projects/{key}/filters', { params: { path: { key: projectKey } }, body: { name: name.trim(), query } })),
    onSuccess: (x) => {
      toast(`Filter "${x.name}" saved`);
      void qc.invalidateQueries({ queryKey: filterKeys(projectKey) });
      onSaved(x.id);
      onClose();
    },
    onError: (e) => toast(message(e), 'error'),
  });
  return (
    <Dialog open title="Save filter" onClose={onClose}
      footer={<><Button onClick={onClose}>Cancel</Button><Button variant="primary" disabled={!name.trim() || save.isPending} onClick={() => save.mutate()}>Save</Button></>}>
      <label className={f.field}>
        <span className={f.label}>Name</span>
        <input className={f.input} value={name} maxLength={80} onChange={(e) => setName(e.target.value)}
          onKeyDown={(e) => e.key === 'Enter' && name.trim() && save.mutate()} />
        <span className={f.hint}>Everyone in the project sees saved filters, and wiki Task list blocks can use them.</span>
      </label>
    </Dialog>
  );
}

/** Loads the next page when the "Show more" row scrolls into view; a ref for that row. */
function useMoreOnScroll(ready: boolean, load: () => void) {
  const [el, setEl] = useState<HTMLDivElement | null>(null);
  const loadRef = useRef(load);
  useEffect(() => { loadRef.current = load; });
  useEffect(() => {
    if (!el || !ready || typeof IntersectionObserver === 'undefined') return;
    const io = new IntersectionObserver((es) => { if (es.some((e) => e.isIntersecting)) loadRef.current(); }, { rootMargin: '400px' });
    io.observe(el);
    return () => io.disconnect();
  }, [el, ready]);
  return setEl;
}
