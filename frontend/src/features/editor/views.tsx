// React views for blocks without text and for @ chips (FR-2.3.1, FR-2.3.4, FR-2.3.7, FR-2.3.8).
import { createContext, useContext, useEffect, useState } from 'react';
import { Link } from 'react-router';
import { useQuery } from '@tanstack/react-query';
import { NodeViewWrapper, type ReactNodeViewProps } from '@tiptap/react';
import { getDoc } from '../wiki/api';
import { STATUS_LABEL, useFilters, useSprints, useStories, useStory } from '../task/api';
import { FileCard } from '../files/FileCard';
import { fileUrl, uploadFile, type OwnerType } from '../files/api';
import { message } from '../../api/call';
import f from '../files/Files.module.css';
import s from './Editor.module.css';

/** What views need: the project, and live names for chips (members, docs). */
export type EditorContextValue = {
  projectKey: string;
  userName: (id: string) => string | undefined;
  docTitle: (id: string) => { title: string; slug: string } | undefined;
  /** Whose files uploads attach to: the doc, or the story whose description this is. */
  owner?: { type: OwnerType; id: string };
};
export const EditorContext = createContext<EditorContextValue>({ projectKey: '', userName: () => undefined, docTitle: () => undefined });

const dataOf = (p: ReactNodeViewProps) => (p.node.attrs.data ?? {}) as Record<string, unknown>;
const setData = (p: ReactNodeViewProps, patch: Record<string, unknown>) => p.updateAttributes({ data: { ...dataOf(p), ...patch } });
const indentStyle = (p: ReactNodeViewProps) => ({ '--indent': Number(dataOf(p).indent ?? 0) }) as React.CSSProperties;

/** The editor's editable state, followed: a doc shown from IndexedDB turns editable once the server says so. */
function useEditable(p: ReactNodeViewProps) {
  const [editable, setEditable] = useState(p.editor.isEditable);
  useEffect(() => {
    const f = () => setEditable(p.editor.isEditable);
    p.editor.on('update', f);
    p.editor.on('transaction', f);
    return () => { p.editor.off('update', f); p.editor.off('transaction', f); };
  }, [p.editor]);
  return editable;
}

export function DividerView(p: ReactNodeViewProps) {
  return <NodeViewWrapper className={s.atom} data-block="divider" style={indentStyle(p)}><hr className={s.hr} /></NodeViewWrapper>;
}

/** A table: cells are plain text in the block's attributes, edited in place; rows and columns can be added. */
export function TableView(p: ReactNodeViewProps) {
  const rows = (dataOf(p).rows as string[][] | undefined) ?? [['', ''], ['', '']];
  const editable = useEditable(p);
  const [draft, setDraft] = useState(rows);
  useEffect(() => setDraft(rows), [JSON.stringify(rows)]); // eslint-disable-line react-hooks/exhaustive-deps
  const commit = (next: string[][]) => { setDraft(next); if (JSON.stringify(next) !== JSON.stringify(rows)) setData(p, { rows: next }); };
  return (
    <NodeViewWrapper className={`${s.atom} ${p.selected ? s.selected : ''}`} data-block="table" style={indentStyle(p)} contentEditable={false}>
      <table className={s.table}>
        <tbody>
          {draft.map((r, i) => (
            <tr key={i}>
              {r.map((c, j) => {
                const Cell = i === 0 ? 'th' : 'td';
                return (
                  <Cell key={j}>
                    {editable ? (
                      <input aria-label={`Row ${i + 1}, column ${j + 1}`} value={c}
                        onChange={(e) => setDraft(draft.map((rr, ii) => (ii === i ? rr.map((cc, jj) => (jj === j ? e.target.value : cc)) : rr)))}
                        onBlur={() => commit(draft)} />
                    ) : c}
                  </Cell>
                );
              })}
            </tr>
          ))}
        </tbody>
      </table>
      {editable && (
        <div className={s.tableActions}>
          <button type="button" onClick={() => commit([...draft, draft[0].map(() => '')])}>Add row</button>
          <button type="button" onClick={() => commit(draft.map((r) => [...r, '']))}>Add column</button>
        </div>
      )}
    </NodeViewWrapper>
  );
}

/** Picks a file and uploads it to the editor's owner; the block then holds the attachment (FR-2.7.5). */
function Picker({ p, accept, label, onDone }: { p: ReactNodeViewProps; accept?: string; label: string; onDone: (a: { id: string; name: string; size: number }) => void }) {
  const ctx = useContext(EditorContext);
  const editable = useEditable(p);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  if (!editable || !ctx.owner) return <span className={s.muted}>No file yet</span>;
  const owner = ctx.owner;
  return (
    <span className={f.picker}>
      <label>
        <span className={s.muted}>{busy ? 'Uploading…' : label}</span>{' '}
        <input type="file" accept={accept} disabled={busy} aria-label={label} onChange={async (e) => {
          const file = e.target.files?.[0];
          e.target.value = '';
          if (!file) return;
          setError('');
          setBusy(true);
          try {
            const a = await uploadFile(ctx.projectKey, owner.type, owner.id, file);
            onDone({ id: a.id, name: a.name, size: a.size });
          } catch (err) {
            setError(message(err));
          } finally {
            setBusy(false);
          }
        }} />
      </label>
      {error && <span role="alert" className={f.error}>{error}</span>}
    </span>
  );
}

/** An image block: the picture, read through the app (FR-2.7.5, FR-2.7.6); empty, it offers an upload. */
export function ImageView(p: ReactNodeViewProps) {
  const d = dataOf(p);
  const { projectKey } = useContext(EditorContext);
  const id = d.attachmentId as string | null | undefined;
  const src = d.src as string | undefined;
  return (
    <NodeViewWrapper className={`${s.atom} ${p.selected ? s.selected : ''}`} data-block="image" style={indentStyle(p)} contentEditable={false}>
      {id || src
        ? <img className={f.image} src={id ? fileUrl(projectKey, id) : src} alt={String(d.alt ?? '')} loading="lazy" />
        : <span className={s.card}><span aria-hidden>🖼</span> <Picker p={p} accept="image/*" label="Choose an image" onDone={(a) => setData(p, { attachmentId: a.id, alt: d.alt || a.name })} /></span>}
    </NodeViewWrapper>
  );
}

/** A file block: a card with name, size and download; empty, it offers an upload. */
export function FileView(p: ReactNodeViewProps) {
  const d = dataOf(p);
  const { projectKey } = useContext(EditorContext);
  const id = d.attachmentId as string | null | undefined;
  return (
    <NodeViewWrapper className={`${s.atom} ${p.selected ? s.selected : ''}`} data-block="file" style={indentStyle(p)} contentEditable={false}>
      {id
        ? <FileCard projectKey={projectKey} id={id} name={String(d.name || 'File')} size={d.size as number | null | undefined} />
        : <span className={s.card}><span aria-hidden>📎</span> <Picker p={p} label="Choose a file" onDone={(a) => setData(p, { attachmentId: a.id, name: a.name, size: a.size })} /></span>}
    </NodeViewWrapper>
  );
}

/** "archived" or "deleted" beside a link to a doc that left the tree, so it never just breaks (FR-2.5.11). */
function DocState({ state }: { state?: string }) {
  if (state !== 'archived' && state !== 'deleted') return null;
  return <span className={s.docState} data-doc-state={state}>{state}</span>;
}

function useDocRef(project: string, doc: string, enabled = true) {
  return useQuery({
    queryKey: [project, 'doc', 'one', doc],
    queryFn: () => getDoc(project, doc),
    enabled: !!doc && enabled,
    retry: false,
  });
}

/** A card for another doc, in this project or another the reader is in; anyone else sees "Restricted doc" (FR-2.3.7). */
export function DocLinkView(p: ReactNodeViewProps) {
  const ctx = useContext(EditorContext);
  const d = dataOf(p);
  const project = String(d.project || ctx.projectKey);
  const doc = String(d.doc || '');
  const q = useDocRef(project, doc);
  return (
    <NodeViewWrapper className={`${s.atom} ${s.card} ${p.selected ? s.selected : ''}`} data-block="doc_link" style={indentStyle(p)} contentEditable={false}>
      <span aria-hidden>📄</span>
      {!doc ? <span className={s.muted}>No doc chosen</span>
        : q.isPending ? <span className={s.muted}>Loading…</span>
          : q.data ? (
            <Link to={`/${project}/wiki/${q.data.slug}`} className={s.cardLink}>
              {q.data.title}{project !== ctx.projectKey && <span className={s.muted}> · {project}</span>}
            </Link>
          ) : <span className={s.restricted}>Restricted doc</span>}
      {q.data && <DocState state={q.data.state} />}
    </NodeViewWrapper>
  );
}

/**
 * A Task list block: a saved filter's stories as live, read-only rows (FR-2.3.8). Whoever can edit the doc picks the
 * filter; a deleted filter says so rather than showing nothing.
 */
export function TaskListView(p: ReactNodeViewProps) {
  return dataOf(p).sprint === 'cycle' ? <CycleTaskList p={p} /> : <FilterTaskList p={p} />;
}

/** In a cycle's Scope: the stories of the cycle's own sprint, live (FR-2.6.6). */
function CycleTaskList({ p }: { p: ReactNodeViewProps }) {
  const ctx = useContext(EditorContext);
  const here = useDocRef(ctx.projectKey, ctx.owner?.type === 'doc' ? ctx.owner.id : '');
  const sprints = useSprints(ctx.projectKey);
  const cycleId = here.data?.parentId;
  const sprint = sprints.data?.find((x) => x.cycleId === cycleId);
  const rows = useStories(ctx.projectKey, { sprint: sprint?.id }, !!sprint);
  const name = sprint ? `${sprint.title}'s sprint` : 'This cycle\'s sprint';
  return (
    <NodeViewWrapper className={`${s.atom} ${s.taskList} ${p.selected ? s.selected : ''}`} data-block="task_list" style={indentStyle(p)} contentEditable={false}>
      <div className={s.taskListHead}>
        <span aria-hidden>☑</span>
        {sprint ? <Link to={`/${ctx.projectKey}/task/-/sprint/${sprint.id}`}><strong>{name}</strong></Link> : <strong>{name}</strong>}
        {rows.data && <span className={s.muted}>{rows.data.length} {rows.data.length === 1 ? 'story' : 'stories'}</span>}
      </div>
      {here.isPending || sprints.isPending ? <span className={s.muted}>Loading…</span>
        : !sprint ? <span className={s.muted}>This doc is not in a cycle with a sprint</span>
          : <StoryRows rows={rows} label={name} />}
    </NodeViewWrapper>
  );
}

function StoryRows({ rows, label }: { rows: ReturnType<typeof useStories>; label: string }) {
  const ctx = useContext(EditorContext);
  return rows.isPending ? <span className={s.muted}>Loading…</span>
    : rows.isError ? <span className={s.muted}>The list could not be loaded</span>
      : rows.data.length === 0 ? <span className={s.muted}>No stories yet</span> : (
        <table className={s.taskTable} aria-label={`Task list: ${label}`}>
          <thead><tr><th>ID</th><th>Title</th><th>Assignee</th><th>Status</th></tr></thead>
          <tbody>
            {rows.data.map((st) => (
              <tr key={st.id}>
                <td className={s.muted}>{st.ref}</td>
                <td><Link to={`/${ctx.projectKey}/task/${st.ref}`}>{st.title}</Link></td>
                <td>{st.assignee?.displayName ?? '—'}</td>
                <td>{STATUS_LABEL[st.status]}</td>
              </tr>
            ))}
          </tbody>
        </table>
      );
}

function FilterTaskList({ p }: { p: ReactNodeViewProps }) {
  const ctx = useContext(EditorContext);
  const d = dataOf(p);
  const editable = useEditable(p);
  const filterId = typeof d.filter === 'string' ? d.filter : '';
  const filters = useFilters(ctx.projectKey);
  const chosen = filters.data?.find((x) => x.id === filterId);
  const rows = useStories(ctx.projectKey, { filter: filterId }, !!filterId && !!chosen);
  const gone = !!filterId && filters.isSuccess && !chosen;
  return (
    <NodeViewWrapper className={`${s.atom} ${s.taskList} ${p.selected ? s.selected : ''}`} data-block="task_list" style={indentStyle(p)} contentEditable={false}>
      <div className={s.taskListHead}>
        <span aria-hidden>☑</span>
        {editable ? (
          <select aria-label="Saved filter for this list" value={filterId} onChange={(e) => setData(p, { filter: e.target.value || null })}>
            <option value="">Choose a saved filter…</option>
            {(filters.data ?? []).map((x) => <option key={x.id} value={x.id}>{x.name}</option>)}
          </select>
        ) : <strong>{chosen?.name ?? 'Task list'}</strong>}
        {chosen && rows.data && <span className={s.muted}>{rows.data.length} {rows.data.length === 1 ? 'story' : 'stories'}</span>}
      </div>
      {!filterId ? <span className={s.muted}>No saved filter chosen</span>
        : gone ? <span className={s.muted}>This saved filter was deleted</span>
          : rows.isPending ? <span className={s.muted}>Loading…</span>
            : rows.isError ? <span className={s.muted}>The list could not be loaded</span>
              : rows.data.length === 0 ? <span className={s.muted}>No story matches this filter</span> : (
                <table className={s.taskTable} aria-label={`Task list: ${chosen?.name ?? ''}`}>
                  <thead><tr><th>ID</th><th>Title</th><th>Assignee</th><th>Status</th></tr></thead>
                  <tbody>
                    {rows.data.map((st) => (
                      <tr key={st.id}>
                        <td className={s.muted}>{st.ref}</td>
                        <td><Link to={`/${ctx.projectKey}/task/${st.ref}`}>{st.title}</Link></td>
                        <td>{st.assignee?.displayName ?? '—'}</td>
                        <td>{STATUS_LABEL[st.status]}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
    </NodeViewWrapper>
  );
}

/** A doc chip: from the tree while the doc is in it, else read once to say it is archived or deleted (FR-2.5.11). */
function DocChip({ id, label }: { id: string; label: string }) {
  const ctx = useContext(EditorContext);
  const d = ctx.docTitle(id);
  const q = useDocRef(ctx.projectKey, id, !d);
  const title = d?.title ?? q.data?.title ?? label;
  return (
    <NodeViewWrapper as="span" className={s.chip} data-mention="" data-kind="doc">
      <Link to={`/${ctx.projectKey}/wiki/${d?.slug ?? q.data?.slug ?? id}`}>{title}</Link>
      {!d && <DocState state={q.data?.state} />}
    </NodeViewWrapper>
  );
}

/** A story chip: its current ID and title, a link to its drawer; one in Trash or erased says "deleted" (FR-3.1.11). */
function StoryChip({ id, label }: { id: string; label: string }) {
  const ctx = useContext(EditorContext);
  const q = useStory(ctx.projectKey, id);
  const st = q.data;
  const gone = q.isError || st?.state === 'deleted';
  return (
    <NodeViewWrapper as="span" className={s.chip} data-mention="" data-kind="story">
      {st && !q.isError
        ? <Link to={`/${ctx.projectKey}/task/${st.ref}`}><span className={s.muted}>{st.ref}</span> {st.title}</Link>
        : <span>{label}</span>}
      {gone && <span className={s.docState} data-doc-state="deleted">deleted</span>}
    </NodeViewWrapper>
  );
}

/** An @ chip: the current name of the member or doc it points at, a link (FR-2.3.4). */
export function MentionView(p: ReactNodeViewProps) {
  const ctx = useContext(EditorContext);
  const { kind, id, label } = p.node.attrs as { kind: string; id: string; label: string };
  if (kind === 'doc') return <DocChip id={id} label={label} />;
  if (kind === 'story') return <StoryChip id={id} label={label} />;
  const name = ctx.userName(id) ?? label;
  return <NodeViewWrapper as="span" className={s.chip} data-mention="" data-kind={kind}><span>@{name}</span></NodeViewWrapper>;
}
