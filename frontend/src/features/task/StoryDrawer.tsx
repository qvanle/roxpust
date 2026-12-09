// The story drawer (FR-3.6): every field edited in place, the description co-edited, sub-tasks, links, attachments,
// docs that mention it, comments and activity. Esc closes it and gives focus back to the card (FR-3.6.7); next and
// previous step through the list or column it was opened from (FR-3.6.8).
import { useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { Link } from 'react-router';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../../api/client';
import { call, message, type Schemas } from '../../api/call';
import { useMe } from '../../app/me';
import { canManage, canWrite, formatDate, useProject } from '../../app/projects';
import { Button } from '../../components/Button';
import { Menu } from '../../components/Menu';
import { useToast } from '../../components/Toast';
import f from '../../components/Form.module.css';
import { DocEditor } from '../editor/Editor';
import { FileCard } from '../files/FileCard';
import { fileKeys, uploadFile, useDetach, useFiles } from '../files/api';
import { useDocTree } from '../wiki/api';
import {
  PRIORITIES, STATUS_LABEL, sprintKeys, storyKeys, useLabels, useMembers, useSprints, type Story, type StoryPriority,
} from './api';
import { StatusPill, StoryMarks } from './Status';
import { moveItems, useStoryMoves } from './StoryMoves';
import { Decide } from './Waiting';
import d from './StoryDrawer.module.css';

const PRIORITY_LABEL: Record<StoryPriority, string> = { urgent: 'Urgent', high: 'High', medium: 'Medium', low: 'Low' };
const LINK_LABEL = { blocks: 'Blocks', blocked_by: 'Blocked by', relates: 'Relates to' } as const;

type Props = { projectKey: string; story: Story; onClose: () => void; prev?: string; next?: string; onStep: (ref: string) => void };

export function StoryDrawer({ projectKey, story, onClose, prev, next, onStep }: Props) {
  const titleId = useId();
  const panel = useRef<HTMLElement>(null);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.defaultPrevented) return;
      // a menu or dialog inside handles its own Escape first
      if ((e.target as HTMLElement | null)?.closest('[role="menu"], [role="dialog"]:not([data-drawer])')) return;
      onClose();
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [onClose]);
  useEffect(() => { panel.current?.focus(); }, [story.id]);
  return (
    <>
      <div className={d.scrim} onClick={onClose} aria-hidden="true" />
      <aside ref={panel} className={d.drawer} role="dialog" aria-modal="false" aria-labelledby={titleId} data-drawer tabIndex={-1}>
        <header className={d.head}>
          <span className={d.ref} id={titleId}>{story.ref}</span>
          <span className={d.headEnd}>
            <Button size="sm" variant="ghost" aria-label="Previous story" disabled={!prev} onClick={() => prev && onStep(prev)}>‹ Previous</Button>
            <Button size="sm" variant="ghost" aria-label="Next story" disabled={!next} onClick={() => next && onStep(next)}>Next ›</Button>
            <Button size="sm" variant="ghost" icon aria-label="Close" onClick={onClose}>×</Button>
          </span>
        </header>
        <div className={d.body}>
          <StoryBody key={story.id} projectKey={projectKey} story={story} />
        </div>
      </aside>
    </>
  );
}

function useSave(projectKey: string, story: Story) {
  const qc = useQueryClient();
  const toast = useToast();
  return useMutation({
    mutationFn: (body: Record<string, unknown>) => call(api.PATCH('/v1/projects/{key}/stories/{story}', {
      params: { path: { key: projectKey, story: story.ref }, header: { 'If-Match': `"${story.version}"` } },
      body,
    })),
    onSuccess: (s) => qc.setQueryData(storyKeys.one(projectKey, story.ref), s),
    onError: (e) => toast(message(e), 'error'),
    onSettled: () => { void qc.invalidateQueries({ queryKey: storyKeys.all(projectKey) }); void qc.invalidateQueries({ queryKey: sprintKeys.all(projectKey) }); },
  });
}

/** Files on the story (FR-3.1.9): any type and size, sent straight to storage (card #221). */
function Attachments({ projectKey, storyId, editable }: { projectKey: string; storyId: string; editable: boolean }) {
  const files = useFiles(projectKey, 'story', storyId);
  const detach = useDetach(projectKey, 'story', storyId);
  const qc = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const items = files.data ?? [];
  return (
    <Section title="Attachments" label={String(items.length)}>
      {items.length === 0 ? <p className={d.muted}>No files yet.</p> : (
        <ul className={d.list} aria-label="Attachments">
          {items.map((a) => (
            <li key={a.id}>
              <FileCard projectKey={projectKey} id={a.id} name={a.name} size={a.size}
                onRemove={editable ? () => detach(a.id).catch((e) => setError(message(e))) : undefined} />
            </li>
          ))}
        </ul>
      )}
      {editable && (
        <label className={d.muted}>
          {busy ? 'Uploading…' : 'Attach a file'}{' '}
          <input type="file" aria-label="Attach a file" disabled={busy} onChange={async (e) => {
            const file = e.target.files?.[0];
            e.target.value = '';
            if (!file) return;
            setError('');
            setBusy(true);
            try {
              await uploadFile(projectKey, 'story', storyId, file);
              await qc.invalidateQueries({ queryKey: fileKeys.owner(projectKey, 'story', storyId) });
            } catch (err) {
              setError(message(err));
            } finally {
              setBusy(false);
            }
          }} />
        </label>
      )}
      {error && <p role="alert" className={d.error}>{error}</p>}
    </Section>
  );
}

function Section({ title, children, label }: { title: string; children: ReactNode; label?: string }) {
  const id = useId();
  return (
    <section className={d.section} aria-labelledby={id}>
      <h3 id={id} className={d.h3}>{title}{label && <span className={d.count}>{label}</span>}</h3>
      {children}
    </section>
  );
}

function StoryBody({ projectKey, story }: { projectKey: string; story: Story }) {
  const project = useProject(projectKey);
  const editable = story.canEdit && canWrite(project.data?.role);
  const save = useSave(projectKey, story);
  const members = useMembers(projectKey);
  const labels = useLabels(projectKey);
  const sprints = useSprints(projectKey);
  const tree = useDocTree(projectKey);
  const moves = useStoryMoves(projectKey);
  const tactics = (tree.data?.items ?? []).filter((x) => x.type === 'tactic');
  const sprint = sprints.data?.find((x) => x.id === story.sprintId);
  const [title, setTitle] = useState(story.title);
  useEffect(() => setTitle(story.title), [story.title]);
  const labelIds = story.labels.map((l) => l.id);

  return (
    <>
      {editable ? (
        <input className={d.title} aria-label="Title" value={title} maxLength={200} onChange={(e) => setTitle(e.target.value)}
          onBlur={() => { const t = title.trim(); if (t && t !== story.title) save.mutate({ title: t }); else setTitle(story.title); }}
          onKeyDown={(e) => { if (e.key === 'Enter') (e.target as HTMLInputElement).blur(); if (e.key === 'Escape') { e.preventDefault(); setTitle(story.title); } }} />
      ) : <h2 className={d.titleText}>{story.title}</h2>}
      {story.state === 'deleted' && <p className={d.banner} role="status">This story is in Trash.</p>}

      <dl className={d.fields} aria-label="Fields">
        <dt>Status</dt>
        <dd>
          <StatusPill status={story.status} /><StoryMarks story={story} />
          {editable && <Menu label={`Move ${story.ref}`} trigger="Move to…" items={moveItems(moves, story, sprints.data ?? [])} />}
        </dd>
        <dt>Sprint</dt>
        <dd>{sprint ? <Link to={`/${projectKey}/task/-/sprint/${sprint.id}`}>{sprint.title}</Link> : 'Backlog'}</dd>
        <dt><label htmlFor={`${story.id}-assignee`}>Assignee</label></dt>
        <dd>{editable ? (
          <select id={`${story.id}-assignee`} className={f.select} value={story.assignee?.id ?? ''} onChange={(e) => save.mutate({ assigneeId: e.target.value || null })}>
            <option value="">Unassigned</option>
            {(members.data ?? []).filter((m) => m.role !== 'guest').map((m) => <option key={m.user.id} value={m.user.id}>{m.user.displayName}</option>)}
          </select>
        ) : story.assignee?.displayName ?? 'Unassigned'}</dd>
        <dt><label htmlFor={`${story.id}-priority`}>Priority</label></dt>
        <dd>{editable ? (
          <select id={`${story.id}-priority`} className={f.select} value={story.priority} onChange={(e) => save.mutate({ priority: e.target.value })}>
            {PRIORITIES.map((p) => <option key={p} value={p}>{PRIORITY_LABEL[p]}</option>)}
          </select>
        ) : PRIORITY_LABEL[story.priority]}</dd>
        <dt><label htmlFor={`${story.id}-due`}>Due</label></dt>
        <dd>{editable ? (
          <input id={`${story.id}-due`} type="date" className={f.input} value={story.dueDate ?? ''} onChange={(e) => save.mutate({ dueDate: e.target.value || null })} />
        ) : story.dueDate ?? '—'}</dd>
        <dt><label htmlFor={`${story.id}-tactic`}>Tactic</label></dt>
        <dd>{editable ? (
          <select id={`${story.id}-tactic`} className={f.select} value={story.tactic?.id ?? ''} onChange={(e) => save.mutate({ tacticId: e.target.value || null })}>
            <option value="">No tactic</option>
            {tactics.map((t) => <option key={t.id} value={t.id}>{t.title}</option>)}
            {story.tactic && !tactics.some((t) => t.id === story.tactic!.id) && <option value={story.tactic.id}>{story.tactic.title}</option>}
          </select>
        ) : story.tactic?.title ?? '—'}
          {story.tactic && story.tactic.state !== 'active' && <span className={d.muted}> · {story.tactic.state}</span>}</dd>
        <dt>Labels</dt>
        <dd className={d.labels}>{editable ? (labels.data ?? []).map((l) => (
          <label key={l.id} className={d.labelPick}>
            <input type="checkbox" checked={labelIds.includes(l.id)}
              onChange={(e) => save.mutate({ labels: e.target.checked ? [...labelIds, l.id] : labelIds.filter((x) => x !== l.id) })} />
            <span className={d.swatch} style={{ background: l.color }} />{l.name}
          </label>
        )) : story.labels.map((l) => l.name).join(', ') || '—'}</dd>
        <dt>Reporter</dt><dd>{story.reporter?.displayName ?? '—'} · {formatDate(story.createdAt)}</dd>
      </dl>

      {story.waiting && (
        <div className={d.waiting} role="status">
          <span>Waiting for {story.waiting.owner?.displayName ?? 'an Owner or Admin'} to approve {STATUS_LABEL[story.waiting.toStatus]}</span>
          <Decide projectKey={projectKey} approval={story.waiting} />
        </div>
      )}

      <Section title="Description">
        <div className={d.description}>
          <DocEditor projectKey={projectKey} docId={story.id} owner="story" editable={editable} />
        </div>
      </Section>
      <Subtasks projectKey={projectKey} story={story} editable={editable} />
      <Links projectKey={projectKey} story={story} editable={editable} />
      <Attachments projectKey={projectKey} storyId={story.id} editable={editable} />
      <Section title="Mentioned in" label={String(story.mentionedIn?.length ?? 0)}>
        {(story.mentionedIn ?? []).length === 0 ? <p className={d.muted}>No doc mentions this story yet.</p> : (
          <ul className={d.list}>
            {story.mentionedIn!.map((m) => (
              <li key={m.id}><Link to={`/${projectKey}/wiki/${m.slug ?? m.id}`}>{m.title}</Link>{m.state !== 'active' && <span className={d.muted}> · {m.state}</span>}</li>
            ))}
          </ul>
        )}
      </Section>
      <StoryComments projectKey={projectKey} story={story} />
      <Activity projectKey={projectKey} story={story} />
      {moves.dialog}
    </>
  );
}

function useRefresh(projectKey: string, story: Story) {
  const qc = useQueryClient();
  return () => {
    void qc.invalidateQueries({ queryKey: storyKeys.one(projectKey, story.ref) });
    void qc.invalidateQueries({ queryKey: storyKeys.all(projectKey) });
  };
}

function Subtasks({ projectKey, story, editable }: { projectKey: string; story: Story; editable: boolean }) {
  const [title, setTitle] = useState('');
  const refresh = useRefresh(projectKey, story);
  const toast = useToast();
  const run = (p: Promise<unknown>) => p.then(refresh, (e) => toast(message(e), 'error'));
  const subs = story.subtasks ?? [];
  return (
    <Section title="Sub-tasks" label={`${story.subtasksDone}/${story.subtasksTotal}`}>
      <ul className={d.list} aria-label="Sub-tasks">
        {subs.map((x) => (
          <li key={x.id} className={d.subtask}>
            <label>
              <input type="checkbox" checked={x.done} disabled={!editable}
                onChange={(e) => run(call(api.PATCH('/v1/projects/{key}/subtasks/{subtask}', { params: { path: { key: projectKey, subtask: x.id } }, body: { done: e.target.checked } })))} />
              <span className={x.done ? d.done : undefined}>{x.title}</span>
            </label>
            {x.assignee && <span className={d.muted}>{x.assignee.displayName}</span>}
            {editable && <Button size="sm" variant="ghost" icon aria-label={`Remove sub-task ${x.title}`}
              onClick={() => run(call(api.DELETE('/v1/projects/{key}/subtasks/{subtask}', { params: { path: { key: projectKey, subtask: x.id } } })))}>×</Button>}
          </li>
        ))}
      </ul>
      {editable && (
        <form className={d.addRow} onSubmit={(e) => {
          e.preventDefault();
          if (!title.trim()) return;
          void run(call(api.POST('/v1/projects/{key}/stories/{story}/subtasks', { params: { path: { key: projectKey, story: story.ref } }, body: { title: title.trim() } })));
          setTitle('');
        }}>
          <input className={f.input} aria-label="New sub-task" placeholder="Add a sub-task" value={title} maxLength={200} onChange={(e) => setTitle(e.target.value)} />
          <Button size="sm" type="submit" disabled={!title.trim()}>Add</Button>
        </form>
      )}
    </Section>
  );
}

function Links({ projectKey, story, editable }: { projectKey: string; story: Story; editable: boolean }) {
  const [kind, setKind] = useState<'blocks' | 'blocked_by' | 'relates'>('relates');
  const [to, setTo] = useState('');
  const refresh = useRefresh(projectKey, story);
  const toast = useToast();
  const links = story.links ?? [];
  return (
    <Section title="Links" label={String(links.length)}>
      <ul className={d.list} aria-label="Links">
        {links.map((l) => (
          <li key={l.id}>
            <span className={d.muted}>{LINK_LABEL[l.kind]}</span>{' '}
            {l.story.state !== 'deleted'
              ? <Link to={`/${projectKey}/task/${l.story.ref}`}>{l.story.ref}{l.story.title ? ` ${l.story.title}` : ''}</Link>
              : <span>{l.story.ref} <span className={d.muted}>deleted</span></span>}
            {editable && <Button size="sm" variant="ghost" icon aria-label={`Remove link to ${l.story.ref}`}
              onClick={() => call(api.DELETE('/v1/projects/{key}/links/{link}', { params: { path: { key: projectKey, link: l.id } } })).then(refresh, (e) => toast(message(e), 'error'))}>×</Button>}
          </li>
        ))}
      </ul>
      {editable && (
        <form className={d.addRow} onSubmit={(e) => {
          e.preventDefault();
          if (!to.trim()) return;
          call(api.POST('/v1/projects/{key}/stories/{story}/links', { params: { path: { key: projectKey, story: story.ref } }, body: { kind, to: to.trim() } }))
            .then(() => { setTo(''); refresh(); }, (err) => toast(message(err), 'error'));
        }}>
          <select className={f.select} aria-label="Link kind" value={kind} onChange={(e) => setKind(e.target.value as typeof kind)}>
            {(Object.keys(LINK_LABEL) as (keyof typeof LINK_LABEL)[]).map((k) => <option key={k} value={k}>{LINK_LABEL[k]}</option>)}
          </select>
          <input className={f.input} aria-label="Story to link" placeholder="ALPHA-12" value={to} onChange={(e) => setTo(e.target.value)} />
          <Button size="sm" type="submit" disabled={!to.trim()}>Link</Button>
        </form>
      )}
    </Section>
  );
}

type Thread = Schemas['CommentThread'];

/** Comments: Guests included; edit or delete one's own; Owners and Admins delete anyone's (FR-3.6.4, FR-3.6.9). */
function StoryComments({ projectKey, story }: { projectKey: string; story: Story }) {
  const me = useMe();
  const project = useProject(projectKey);
  const qc = useQueryClient();
  const toast = useToast();
  const key = [projectKey, 'story', 'threads', story.id] as const;
  const threads = useQuery({
    queryKey: key,
    queryFn: () => call(api.GET('/v1/projects/{key}/stories/{story}/threads', { params: { path: { key: projectKey, story: story.ref } } })).then((r) => r.items),
  });
  const [body, setBody] = useState('');
  const done = () => qc.invalidateQueries({ queryKey: key });
  const fail = (e: unknown) => toast(message(e), 'error');
  const path = { key: projectKey, story: story.ref };
  const live = story.state !== 'deleted' && project.data?.state === 'active';
  const manage = canManage(project.data?.role);
  const count = (threads.data ?? []).reduce((n, t) => n + t.comments.length, 0);
  return (
    <Section title="Comments" label={String(count)}>
      {(threads.data ?? []).map((t) => (
        <ThreadView key={t.id} thread={t} myId={me.data?.id} manage={manage} live={live}
          onReply={(text) => call(api.POST('/v1/projects/{key}/stories/{story}/threads/{thread}/replies', { params: { path: { ...path, thread: t.id } }, body: { body: text } })).then(done, fail)}
          onEdit={(id, text) => call(api.PATCH('/v1/projects/{key}/stories/{story}/comments/{comment}', { params: { path: { ...path, comment: id } }, body: { body: text } })).then(done, fail)}
          onDelete={(id) => call(api.DELETE('/v1/projects/{key}/stories/{story}/comments/{comment}', { params: { path: { ...path, comment: id } } })).then(done, fail)} />
      ))}
      {live && (
        <form className={d.commentForm} onSubmit={(e) => {
          e.preventDefault();
          if (!body.trim()) return;
          call(api.POST('/v1/projects/{key}/stories/{story}/threads', { params: { path }, body: { body } })).then(() => { setBody(''); void done(); }, fail);
        }}>
          <textarea className={d.textarea} aria-label="New comment" placeholder="Comment; @handle mentions someone" value={body} maxLength={20000}
            onChange={(e) => setBody(e.target.value)} />
          <Button size="sm" variant="primary" type="submit" disabled={!body.trim()}>Comment</Button>
        </form>
      )}
    </Section>
  );
}

function ThreadView({ thread, myId, manage, live, onReply, onEdit, onDelete }: {
  thread: Thread; myId?: string; manage: boolean; live: boolean;
  onReply: (text: string) => Promise<unknown>; onEdit: (id: string, text: string) => Promise<unknown>; onDelete: (id: string) => Promise<unknown>;
}) {
  const [reply, setReply] = useState('');
  const [editing, setEditing] = useState<{ id: string; text: string } | null>(null);
  return (
    <article className={d.thread} aria-label={`Thread by ${thread.createdBy?.displayName ?? 'someone'}`}>
      {thread.comments.map((c) => {
        const mine = !!myId && c.author.id === myId;
        return (
          <div key={c.id} className={d.comment} aria-label={`Comment by ${c.author.displayName}`}>
            <div className={d.commentHead}>
              <strong>{c.author.displayName}</strong>
              <span className={d.muted}>{formatDate(c.createdAt, true)}{c.editedAt ? ' · edited' : ''}</span>
              {live && mine && <Button size="sm" variant="ghost" aria-label={`Edit comment by ${c.author.displayName}`} onClick={() => setEditing({ id: c.id, text: c.bodyMd })}>Edit</Button>}
              {live && (mine || manage) && <Button size="sm" variant="ghost" aria-label={`Delete comment by ${c.author.displayName}`} onClick={() => void onDelete(c.id)}>Delete</Button>}
            </div>
            {editing?.id === c.id ? (
              <form className={d.commentForm} onSubmit={(e) => { e.preventDefault(); void onEdit(c.id, editing.text).then(() => setEditing(null)); }}>
                <textarea className={d.textarea} aria-label="Edit comment" value={editing.text} onChange={(e) => setEditing({ id: c.id, text: e.target.value })} />
                <span className={d.formActions}>
                  <Button size="sm" onClick={() => setEditing(null)}>Cancel</Button>
                  <Button size="sm" variant="primary" type="submit" disabled={!editing.text.trim()}>Save</Button>
                </span>
              </form>
            ) : <p className={d.commentBody}>{c.bodyMd}</p>}
          </div>
        );
      })}
      {live && (
        <form className={d.replyRow} onSubmit={(e) => { e.preventDefault(); if (reply.trim()) void onReply(reply).then(() => setReply('')); }}>
          <input className={f.input} aria-label="Reply" placeholder="Reply" value={reply} onChange={(e) => setReply(e.target.value)} />
          <Button size="sm" type="submit" disabled={!reply.trim()}>Reply</Button>
        </form>
      )}
    </article>
  );
}

const KIND_WORDS: Record<string, string> = {
  created: 'created it', updated: 'changed fields', status: 'moved it', self_approved: 'approved their own move', approval_requested: 'asked to move it',
  approved: 'approved a move', rejected: 'rejected a move', cancelled: 'cancelled a waiting move', moved_back: 'moved it back', planned: 'changed its sprint',
  carried: 'carried it at close', deleted: 'moved it to Trash', restored: 'restored it', imported: 'Imported it from a CSV',
};

/** Who changed what and when; it cannot be edited (FR-3.6.5). */
function Activity({ projectKey, story }: { projectKey: string; story: Story }) {
  const act = useQuery({
    queryKey: [projectKey, 'story', 'activity', story.id],
    queryFn: () => call(api.GET('/v1/projects/{key}/stories/{story}/activity', { params: { path: { key: projectKey, story: story.ref } } })),
  });
  return (
    <Section title="Activity">
      <ul className={d.activity} aria-label="Activity">
        {(act.data?.items ?? []).map((e) => {
          const data = (e.data ?? {}) as Record<string, unknown>;
          const move = typeof data.to === 'string' && typeof data.from === 'string' && data.from in STATUS_LABEL
            ? ` ${STATUS_LABEL[data.from as keyof typeof STATUS_LABEL]} → ${STATUS_LABEL[data.to as keyof typeof STATUS_LABEL]}` : '';
          return (
            <li key={e.id}>
              <span className={d.muted}>{formatDate(e.at, true)}</span>{' '}
              <span>{e.actor?.displayName ?? 'System'}{e.via ? ` via ${e.via}` : ''} {KIND_WORDS[e.kind] ?? e.kind}{move}</span>
            </li>
          );
        })}
      </ul>
    </Section>
  );
}
