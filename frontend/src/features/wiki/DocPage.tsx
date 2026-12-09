import { useEffect, useState } from 'react';
import { Link, Navigate, useNavigate, useParams } from 'react-router';
import { ApiError, message } from '../../api/call';
import { formatDate, useProject } from '../../app/projects';
import { Button } from '../../components/Button';
import { Dialog } from '../../components/Dialog';
import { Menu, type MenuItem } from '../../components/Menu';
import m from '../../components/Menu.module.css';
import { BASE } from '../../app/base';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { api } from '../../api/client';
import { call } from '../../api/call';
import { SaveVersionDialog, SnapshotsDrawer, VersionsDrawer } from './History';
import { Pill } from '../../components/Pill';
import { useToast } from '../../components/Toast';
import { TYPE_LABEL, docKeys, useDoc, useDocActivity, useNewDaily, useRatifyDoc, useUpdateDoc, type Doc } from './api';
import { DocEditor } from '../editor/Editor';
import { useSprints } from '../task/api';
import s from './Wiki.module.css';

const ACTION_LABEL: Record<string, string> = {
  'doc.created': 'created it', 'doc.renamed': 'renamed it', 'doc.moved': 'moved it', 'doc.retyped': 'changed its type',
  'doc.ratified': 'ratified it', 'doc.archived': 'archived it', 'doc.unarchived': 'unarchived it', 'doc.deleted': 'moved it to Trash',
  'doc.restored': 'restored it', 'doc.version_saved': 'saved a version', 'doc.version_restored': 'restored a version',
  'doc.snapshot_restored': 'restored a snapshot', 'doc.content_written': 'wrote its content through the API',
};

/** /<key>/wiki/<slug or id>: one doc with its path, properties and history (FR-2.1.3, FR-2.1.9). */
export function DocPage() {
  const { key = '', ref = '' } = useParams();
  const doc = useDoc(key, ref);

  if (doc.isPending) return null;
  if (doc.error) {
    const gone = doc.error instanceof ApiError && doc.error.status === 404;
    return (
      <section className={s.doc} aria-labelledby="doc-h">
        <h1 id="doc-h" className={s.title}>{gone ? 'Doc not found' : 'Could not load the doc'}</h1>
        <p className={s.muted}>{gone ? 'It may have been moved to Trash, or the link is wrong.' : message(doc.error)}</p>
      </section>
    );
  }
  // an old slug or an id moves to the current slug, so the address bar is the doc's link (FR-2.1.2); ?thread= and the like go along
  if (doc.data.slug && ref !== doc.data.slug) return <Navigate to={`/${key}/wiki/${doc.data.slug}${location.search}`} replace />;
  if (doc.data.state === 'deleted') return <InTrash projectKey={key} doc={doc.data} />;
  return <DocView projectKey={key} doc={doc.data} />;
}

/** A link to a doc in Trash reads as deleted rather than breaking (FR-2.5.11); Owners and Admins can restore it. */
function InTrash({ projectKey, doc }: { projectKey: string; doc: Doc }) {
  const qc = useQueryClient();
  const toast = useToast();
  const restore = useMutation({
    mutationFn: () => call(api.POST('/v1/projects/{key}/trash/{id}/restore', { params: { path: { key: projectKey, id: doc.id } } })),
    onSuccess: () => { toast(`${doc.title} restored`); void qc.invalidateQueries({ queryKey: docKeys.all(projectKey) }); },
    onError: (e) => toast(message(e), 'error'),
  });
  return (
    <section className={s.doc} aria-labelledby="doc-h">
      <h1 id="doc-h" className={s.title}>{doc.title}</h1>
      <div className={s.banner} role="status">
        This doc was deleted{doc.deletedAt ? ` on ${formatDate(doc.deletedAt, true)}` : ''} and is in Trash.
        {doc.canManage && <> <Button size="sm" disabled={restore.isPending} onClick={() => restore.mutate()}>Restore</Button></>}
      </div>
    </section>
  );
}

const TYPE_TONE: Record<string, string> = { pillar: 'indigo', strategy: 'violet', tactic: 'teal', plan: 'moss', cycle: 'ember', subdoc: 'ember', free: 'grey' };

function DocView({ projectKey, doc }: { projectKey: string; doc: Doc }) {
  const [showActivity, setShowActivity] = useState(false);
  // the editor puts its people, save state and Comments into this toolbar (one row above the title)
  const [bar, setBar] = useState<HTMLDivElement | null>(null);
  return (
    <article className={s.doc} aria-labelledby="doc-h">
      <div className={s.toolbar}>
        <nav aria-label="Breadcrumb" className={s.crumbNav}>
          <ol className={s.crumbs}>
            {doc.path.map((c) => <li key={c.id}><Link to={`/${projectKey}/wiki/${c.slug}`}>{c.title}</Link></li>)}
            <li aria-current="page">{doc.title}</li>
          </ol>
        </nav>
        <div className={s.tools}>
          <div ref={setBar} className={s.barSlot} />
          <Actions projectKey={projectKey} doc={doc} />
          <History projectKey={projectKey} doc={doc} showActivity={showActivity} toggleActivity={() => setShowActivity((v) => !v)} />
        </div>
      </div>
      <header className={s.head}>
        <span className={s.typeTag} data-tone={TYPE_TONE[doc.type] ?? 'grey'}>
          {TYPE_LABEL[doc.type]}{doc.number != null && doc.type === 'subdoc' ? ` · Daily ${String(doc.number).padStart(2, '0')}` : ''}
        </span>
        <Title projectKey={projectKey} doc={doc} />
        <Properties doc={doc} />
        {doc.type === 'cycle' && <CycleFields projectKey={projectKey} doc={doc} />}
      </header>
      {doc.draftedBy && doc.draftedAt && (
        <div className={s.banner} role="status">
          Back to Draft: {doc.draftedBy.displayName} changed it on {formatDate(doc.draftedAt, true)}. It needs ratifying again.
        </div>
      )}
      {doc.state === 'archived' && <div className={s.banner} role="status">This doc is archived and read-only.</div>}
      {bar && <DocEditor key={doc.id} projectKey={projectKey} docId={doc.id} editable={doc.canEdit && doc.state !== 'archived'} canComment={doc.state !== 'archived'} barTarget={bar} />}
      {showActivity && (
        <section aria-labelledby="activity-h" className={s.activityBox}>
          <div className={s.activityHead}>
            <h2 id="activity-h">Activity</h2>
            <Button size="sm" variant="ghost" onClick={() => setShowActivity(false)}>Hide activity</Button>
          </div>
          <Activity projectKey={projectKey} id={doc.id} />
        </section>
      )}
    </article>
  );
}

/** The title renames the doc in place; sub-docs, plans and cycles keep the parts the guard fixes (FR-2.2). */
function Title({ projectKey, doc }: { projectKey: string; doc: Doc }) {
  const [value, setValue] = useState(doc.title);
  const update = useUpdateDoc(projectKey);
  const toast = useToast();
  useEffect(() => setValue(doc.title), [doc.title]);
  const editable = doc.canEdit && doc.type !== 'subdoc';
  if (!editable) return <div className={s.titleRow}><h1 id="doc-h" className={s.title}>{doc.title}</h1></div>;
  const save = () => {
    const t = value.trim();
    if (!t || t === doc.title) { setValue(doc.title); return; }
    update.mutate({ id: doc.id, title: t }, { onError: (e) => { toast(message(e), 'error'); setValue(doc.title); } });
  };
  return (
    <div className={s.titleRow}>
      <h1 id="doc-h" style={{ display: 'contents' }}>
        <input className={s.titleInput} aria-label="Title" value={value} onChange={(e) => setValue(e.target.value)}
          onBlur={save} onKeyDown={(e) => { if (e.key === 'Enter') (e.target as HTMLInputElement).blur(); if (e.key === 'Escape') setValue(doc.title); }} />
      </h1>
    </div>
  );
}

/** Ratify for the gate's owner (FR-2.2.10); New daily on a cycle (FR-2.2.4). */
function Actions({ projectKey, doc }: { projectKey: string; doc: Doc }) {
  const ratify = useRatifyDoc(projectKey);
  const daily = useNewDaily(projectKey);
  const toast = useToast();
  const navigate = useNavigate();
  const isCycle = doc.type === 'cycle' && doc.canEdit;
  if (!doc.canRatify && !isCycle) return null;
  return (
    <div className={s.actions}>
      {doc.canRatify && (
        <Button size="sm" variant="primary" disabled={ratify.isPending}
          onClick={() => ratify.mutate({ id: doc.id, version: doc.version }, {
            onSuccess: () => toast('Ratified'), onError: (e) => toast(message(e), 'error'),
          })}>Ratify</Button>
      )}
      {isCycle && (
        <Button size="sm" disabled={daily.isPending}
          onClick={() => daily.mutate(doc.id, {
            onSuccess: (d) => { toast(`${d.title} added`); navigate(`/${projectKey}/wiki/${d.slug}`); },
            onError: (e) => toast(message(e), 'error'),
          })}>New daily</Button>
      )}
    </div>
  );
}

const download = (projectKey: string, doc: Doc, format: 'md' | 'pdf', children: boolean) => {
  const a = document.createElement('a');
  a.href = `${BASE}api/v1/projects/${encodeURIComponent(projectKey)}/docs/${doc.id}/export?format=${format}${children ? '&children=true' : ''}`;
  a.download = '';
  document.body.appendChild(a);
  a.click();
  a.remove();
};

/**
 * Versions for everyone (an icon); the rest in one ⋯ menu: Export as Markdown or PDF, with or without sub-docs
 * (FR-2.7.8, FR-2.7.9); Save version, Archive and Delete for editors; Unarchive on an archived doc; Snapshots for
 * Owners and Admins (FR-2.5.1 to FR-2.5.9); Activity (FR-2.1.9).
 */
function History({ projectKey, doc, showActivity, toggleActivity }: { projectKey: string; doc: Doc; showActivity: boolean; toggleActivity: () => void }) {
  const project = useProject(projectKey);
  const role = project.data?.role;
  const writer = role === 'owner' || role === 'admin' || role === 'member';
  const archived = doc.state === 'archived';
  const [open, setOpen] = useState<'versions' | 'save' | 'snapshots' | 'delete' | null>(null);
  const [withChildren, setWithChildren] = useState(false);
  const qc = useQueryClient();
  const toast = useToast();
  const navigate = useNavigate();
  const done = () => qc.invalidateQueries({ queryKey: docKeys.all(projectKey) });
  const path = { key: projectKey, doc: doc.id };
  const archive = useMutation({
    mutationFn: (on: boolean) => call(on ? api.POST('/v1/projects/{key}/docs/{doc}/archive', { params: { path } })
      : api.POST('/v1/projects/{key}/docs/{doc}/unarchive', { params: { path } })),
    onSuccess: (d) => { toast(d.state === 'archived' ? `${d.title} archived` : `${d.title} is back in the tree`); void done(); },
    onError: (e) => toast(message(e), 'error'),
  });
  const del = useMutation({
    mutationFn: () => call(api.DELETE('/v1/projects/{key}/docs/{doc}', { params: { path } })),
    onSuccess: () => { toast(`${doc.title} moved to Trash`); void done(); navigate(`/${projectKey}/wiki`); },
    onError: (e) => toast(message(e), 'error'),
  });
  const fixed = doc.type === 'subdoc' && doc.subdocKind !== 'daily';
  const items: MenuItem[] = [
    { kind: 'heading', label: 'Export' },
    { label: 'Markdown', onSelect: () => download(projectKey, doc, 'md', withChildren) },
    { label: 'PDF', onSelect: () => download(projectKey, doc, 'pdf', withChildren) },
    { kind: 'check', label: 'Include sub-docs', checked: withChildren, onToggle: () => setWithChildren((v) => !v) },
    { kind: 'separator' },
  ];
  if (doc.canEdit) items.push({ label: 'Save a named version', onSelect: () => setOpen('save') });
  if (doc.canManage && !archived) items.push({ label: 'Snapshots', onSelect: () => setOpen('snapshots') });
  items.push({ label: showActivity ? 'Hide activity' : 'Activity', onSelect: toggleActivity });
  if (writer && !fixed) {
    items.push({ kind: 'separator' });
    items.push(archived ? { label: 'Unarchive', onSelect: () => archive.mutate(false) } : { label: 'Archive', onSelect: () => archive.mutate(true) });
    items.push({ label: 'Delete…', danger: true, onSelect: () => setOpen('delete') });
  }
  return (
    <div className={s.tools} role="toolbar" aria-label="Doc history">
      <button type="button" className={s.iconBtn} aria-label="Versions" title="Version history" onClick={() => setOpen('versions')}>
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M3 12a9 9 0 1 0 3-6.7L3 8" /><path d="M3 3v5h5M12 7v5l3 2" /></svg>
      </button>
      <Menu label="More actions" triggerClassName={m.iconTrigger} items={items}
        trigger={<svg width="17" height="17" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><circle cx="5" cy="12" r="1.8" /><circle cx="12" cy="12" r="1.8" /><circle cx="19" cy="12" r="1.8" /></svg>} />
      {open === 'versions' && <VersionsDrawer projectKey={projectKey} doc={doc} canRestore={writer && !archived} onClose={() => setOpen(null)} />}
      {open === 'save' && <SaveVersionDialog projectKey={projectKey} doc={doc} onClose={() => setOpen(null)} />}
      {open === 'snapshots' && <SnapshotsDrawer projectKey={projectKey} doc={doc} onClose={() => setOpen(null)} />}
      {open === 'delete' && (
        <Dialog open title={`Delete "${doc.title}"?`} onClose={() => setOpen(null)} footer={<>
          <Button variant="ghost" onClick={() => setOpen(null)}>Cancel</Button>
          <Button variant="danger" onClick={() => { setOpen(null); del.mutate(); }}>Move to Trash</Button>
        </>}>
          <p>It and every doc under it go to Trash. Owners and Admins can restore them for 7 days; then they are erased.</p>
        </Dialog>
      )}
    </div>
  );
}

/** Type, status, owner and last editor (FR-2.1.9); "via token" when a token made the last change (FR-2.8.6). */
function Properties({ doc }: { doc: Doc }) {
  return (
    <dl className={s.propLine} aria-label="Properties">
      {doc.status && <div><dt className={s.sr}>Status</dt><dd><Pill tone={doc.status === 'ratified' ? 'green' : 'amber'}>{doc.status === 'ratified' ? 'Ratified' : 'Draft'}</Pill>
        {doc.ratifiedBy && doc.ratifiedAt && <span>by {doc.ratifiedBy.displayName}, {formatDate(doc.ratifiedAt)}</span>}</dd></div>}
      <div><dt>Owner</dt><dd><strong>{doc.owner?.displayName ?? '—'}</strong></dd></div>
      <div><dt>Edited</dt>
        <dd>{formatDate(doc.updatedAt, true)} by {doc.lastEditor?.displayName ?? '—'}{doc.lastEditVia ? ` via token ${doc.lastEditVia}` : ''}</dd></div>
    </dl>
  );
}

/**
 * A cycle's start, end and goal: its sprint reads them, so they are edited here and nowhere else (FR-2.6.3, FR-3.4.1).
 * A change returns a ratified cycle to Draft (FR-2.2.11).
 */
function CycleFields({ projectKey, doc }: { projectKey: string; doc: Doc }) {
  const c = doc.cycle ?? {};
  const [start, setStart] = useState(c.start ?? '');
  const [end, setEnd] = useState(c.end ?? '');
  const [goal, setGoal] = useState(c.goal ?? '');
  useEffect(() => { setStart(c.start ?? ''); setEnd(c.end ?? ''); setGoal(c.goal ?? ''); }, [c.start, c.end, c.goal]);
  const update = useUpdateDoc(projectKey);
  const toast = useToast();
  const sprints = useSprints(projectKey);
  const sprint = sprints.data?.find((x) => x.cycleId === doc.id);
  const editable = doc.canEdit && doc.state === 'active';
  const save = (next: { start: string; end: string; goal: string }) => {
    if (next.start === (c.start ?? '') && next.end === (c.end ?? '') && next.goal.trim() === (c.goal ?? '')) return;
    update.mutate({ id: doc.id, cycle: { start: next.start || undefined, end: next.end || undefined, goal: next.goal.trim() || undefined } }, {
      onError: (e) => { toast(message(e), 'error'); setStart(c.start ?? ''); setEnd(c.end ?? ''); setGoal(c.goal ?? ''); },
    });
  };
  return (
    <dl className={s.propLine} aria-label="Sprint">
      <div><dt>Start</dt>
      <dd>{editable
        ? <input type="date" aria-label="Start date" value={start} onChange={(e) => { setStart(e.target.value); save({ start: e.target.value, end, goal }); }} />
        : start || '—'}</dd></div>
      <div><dt>End</dt>
      <dd>{editable
        ? <input type="date" aria-label="End date" value={end} min={start || undefined} onChange={(e) => { setEnd(e.target.value); save({ start, end: e.target.value, goal }); }} />
        : end || '—'}</dd></div>
      <div className={s.goal}><dt>Goal</dt>
      <dd>{editable
        ? <input className={s.goalInput} aria-label="Goal" value={goal} maxLength={2000} onChange={(e) => setGoal(e.target.value)}
            onBlur={() => save({ start, end, goal })} onKeyDown={(e) => e.key === 'Enter' && (e.target as HTMLInputElement).blur()} />
        : goal || '—'}</dd></div>
      {sprint && <div><dt>Sprint</dt><dd><Link to={`/${projectKey}/task/-/sprint/${sprint.id}`}>Open the sprint</Link> · {sprint.state}</dd></div>}
    </dl>
  );
}

function Activity({ projectKey, id }: { projectKey: string; id: string }) {
  const act = useDocActivity(projectKey, id, true);
  if (act.isPending) return <p className={s.muted}>Loading…</p>;
  if (act.error) return <p role="alert">{message(act.error)}</p>;
  return (
    <ul className={s.activity} aria-label="Activity">
      {act.data.items.length === 0 && <li className={s.muted}>No changes recorded yet</li>}
      {act.data.items.map((e) => (
        <li key={e.id}>
          <span className={s.muted}>{formatDate(e.at, true)}</span>
          <span>{e.actor?.displayName ?? 'System'}{e.viaToken ? ` via token ${e.viaToken}` : ''} {ACTION_LABEL[e.action] ?? e.action}</span>
        </li>
      ))}
    </ul>
  );
}
