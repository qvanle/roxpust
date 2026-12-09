// Versions and snapshots of a doc (FR-2.5.1 to FR-2.5.7): save, list, open read-only, compare, restore.
import { useState, type ReactNode } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { parseMarkdown, type Block, type Delta } from '@rox/markdown';
import { api } from '../../api/client';
import { call, message, type Schemas } from '../../api/call';
import { formatDate } from '../../app/projects';
import { Button } from '../../components/Button';
import { Dialog } from '../../components/Dialog';
import { Drawer } from '../../components/Drawer';
import f from '../../components/Form.module.css';
import { useToast } from '../../components/Toast';
import { docKeys, type Doc } from './api';
import s from './Wiki.module.css';

type Version = Schemas['DocVersion'];
type Snapshot = Schemas['DocSnapshot'];

const versionKeys = (key: string, doc: string) => [key, 'doc', 'versions', doc] as const;

const KIND: Record<Version['kind'], string> = { named: 'Saved', ratified: 'Ratified', before_restore: 'Automatic' };

/** Save version: a name and an optional note (FR-2.5.1). */
export function SaveVersionDialog({ projectKey, doc, onClose }: { projectKey: string; doc: Doc; onClose: () => void }) {
  const [name, setName] = useState('');
  const [note, setNote] = useState('');
  const qc = useQueryClient();
  const toast = useToast();
  const save = useMutation({
    mutationFn: () => call(api.POST('/v1/projects/{key}/docs/{doc}/versions', { params: { path: { key: projectKey, doc: doc.id } }, body: { name, note: note || undefined } })),
    onSuccess: (v) => { toast(`Version "${v.name}" saved`); void qc.invalidateQueries({ queryKey: versionKeys(projectKey, doc.id) }); onClose(); },
    onError: (e) => toast(message(e), 'error'),
  });
  return (
    <Dialog open title="Save version" onClose={onClose} footer={<>
      <Button variant="ghost" onClick={onClose}>Cancel</Button>
      <Button variant="primary" type="submit" form="save-version" disabled={!name.trim() || save.isPending}>Save</Button>
    </>}>
      <form id="save-version" className={s.form} onSubmit={(e) => { e.preventDefault(); if (name.trim()) save.mutate(); }}>
        <label className={f.field}>
          <span className={f.label}>Name</span>
          <input className={f.input} autoFocus maxLength={200} value={name} onChange={(e) => setName(e.target.value)} />
        </label>
        <label className={f.field}>
          <span className={f.label}>Note (optional)</span>
          <textarea className={f.input} style={{ height: 'auto', padding: 10 }} rows={3} maxLength={2000} value={note} onChange={(e) => setNote(e.target.value)} />
        </label>
      </form>
    </Dialog>
  );
}

/** The Versions panel: newest first, each opens read-only; compare any two or one with the live doc; restore (FR-2.5.2 to 2.5.4). */
export function VersionsDrawer({ projectKey, doc, canRestore, onClose }: { projectKey: string; doc: Doc; canRestore: boolean; onClose: () => void }) {
  const versions = useQuery({
    queryKey: versionKeys(projectKey, doc.id),
    queryFn: () => call(api.GET('/v1/projects/{key}/docs/{doc}/versions', { params: { path: { key: projectKey, doc: doc.id } } })).then((d) => d.items),
  });
  const [open, setOpen] = useState<Version | null>(null);
  const [compare, setCompare] = useState<{ from: string; to: string } | null>(null);
  const [pick, setPick] = useState<string[]>([]);
  const toast = useToast();
  const restore = useRestore(projectKey, doc, 'version');
  const name = (id: string) => (id === 'live' ? 'Live doc' : versions.data?.find((v) => v.id === id)?.name ?? 'Version');

  const toggle = (id: string) => setPick((p) => (p.includes(id) ? p.filter((x) => x !== id) : [...p, id].slice(-2)));
  return (
    <Drawer open title="Versions" onClose={onClose}>
      {compare ? (
        <CompareView projectKey={projectKey} doc={doc} from={compare.from} to={compare.to}
          label={`${name(compare.from)} → ${name(compare.to)}`} onBack={() => setCompare(null)} />
      ) : open ? (
        <VersionView projectKey={projectKey} doc={doc} v={open} onBack={() => setOpen(null)}
          restore={canRestore ? () => restore.mutate(open.id, { onSuccess: () => { toast(`Restored "${open.name}"`); onClose(); } }) : undefined}
          compareLive={() => setCompare({ from: open.id, to: 'live' })} />
      ) : (
        <>
          {versions.isPending && <p className={s.muted}>Loading…</p>}
          {versions.data?.length === 0 && <p className={s.muted}>No versions yet. Save one to keep the doc as it is now.</p>}
          {!!versions.data?.length && (
            <>
              <p className={s.muted}>Tick two to compare them, or one to compare with the live doc.</p>
              <ol className={s.versions} aria-label="Versions">
                {versions.data.map((v) => (
                  <li key={v.id}>
                    <input type="checkbox" aria-label={`Compare ${v.name}`} checked={pick.includes(v.id)} onChange={() => toggle(v.id)} />
                    <button type="button" className={s.versionOpen} onClick={() => setOpen(v)}>
                      <strong>{v.name}</strong>
                      <span className={s.muted}>{KIND[v.kind]} · {v.createdBy?.displayName ?? 'System'}{v.createdVia ? ` via token ${v.createdVia}` : ''} · {formatDate(v.createdAt, true)}</span>
                      {v.note && <span>{v.note}</span>}
                    </button>
                  </li>
                ))}
              </ol>
              <div className={s.actions}>
                <Button size="sm" disabled={pick.length === 0}
                  onClick={() => {
                    // older first: the list is newest first
                    const order = versions.data!.map((v) => v.id);
                    const [a, b] = [...pick].sort((x, y) => order.indexOf(y) - order.indexOf(x));
                    setCompare(pick.length === 2 ? { from: a, to: b } : { from: a, to: 'live' });
                  }}>{pick.length === 2 ? 'Compare the two' : 'Compare with live'}</Button>
              </div>
            </>
          )}
        </>
      )}
    </Drawer>
  );
}

function VersionView({ projectKey, doc, v, onBack, restore, compareLive }: {
  projectKey: string; doc: Doc; v: Version; onBack: () => void; restore?: () => void; compareLive: () => void;
}) {
  const [confirm, setConfirm] = useState(false);
  const content = useQuery({
    queryKey: [...versionKeys(projectKey, doc.id), v.id],
    queryFn: () => call(api.GET('/v1/projects/{key}/docs/{doc}/versions/{version}', { params: { path: { key: projectKey, doc: doc.id, version: v.id } } })),
  });
  return (
    <section aria-label={`Version ${v.name}`} className={s.preview}>
      <div className={s.actions}>
        <Button size="sm" variant="ghost" onClick={onBack}>← All versions</Button>
        <Button size="sm" onClick={compareLive}>Compare with live</Button>
        {restore && <Button size="sm" variant="primary" onClick={() => setConfirm(true)}>Restore</Button>}
      </div>
      <h3>{v.name}</h3>
      <p className={s.muted}>{v.title} · {v.createdBy?.displayName ?? 'System'} · {formatDate(v.createdAt, true)}</p>
      {v.note && <p>{v.note}</p>}
      {content.data ? <MarkdownView markdown={content.data.markdown} /> : <p className={s.muted}>Loading…</p>}
      {confirm && restore && (
        <Dialog open title={`Restore "${v.name}"?`} onClose={() => setConfirm(false)} footer={<>
          <Button variant="ghost" onClick={() => setConfirm(false)}>Cancel</Button>
          <Button variant="primary" onClick={() => { setConfirm(false); restore(); }}>Restore</Button>
        </>}>
          <p>The doc becomes this version for everyone now. What is there now is kept as the version "Before restore".</p>
        </Dialog>
      )}
    </section>
  );
}

/** Added and removed text, word by word (FR-2.5.3). */
function CompareView({ projectKey, doc, from, to, label, onBack }: { projectKey: string; doc: Doc; from: string; to: string; label: string; onBack: () => void }) {
  const diff = useQuery({
    queryKey: [...versionKeys(projectKey, doc.id), 'diff', from, to],
    queryFn: () => call(api.GET('/v1/projects/{key}/docs/{doc}/diff', { params: { path: { key: projectKey, doc: doc.id }, query: { from, to } } })),
  });
  return (
    <section aria-label="Compare" className={s.preview}>
      <div className={s.actions}><Button size="sm" variant="ghost" onClick={onBack}>← Back</Button></div>
      <h3>{label}</h3>
      {diff.error && <p role="alert">{message(diff.error)}</p>}
      {diff.data && (
        diff.data.parts.every((p) => p.op === 'eq') ? <p className={s.muted}>No differences</p> : (
          <pre className={s.diff}>
            {diff.data.parts.map((p, i) => p.op === 'ins' ? <ins key={i}>{p.text}</ins> : p.op === 'del' ? <del key={i}>{p.text}</del> : <span key={i}>{p.text}</span>)}
          </pre>
        )
      )}
    </section>
  );
}

/** Snapshots for Owners and Admins: preview a day, restore it (FR-2.5.7). */
export function SnapshotsDrawer({ projectKey, doc, onClose }: { projectKey: string; doc: Doc; onClose: () => void }) {
  const list = useQuery({
    queryKey: [projectKey, 'doc', 'snapshots', doc.id],
    queryFn: () => call(api.GET('/v1/projects/{key}/docs/{doc}/snapshots', { params: { path: { key: projectKey, doc: doc.id } } })).then((d) => d.items),
  });
  const [open, setOpen] = useState<Snapshot | null>(null);
  const [confirm, setConfirm] = useState(false);
  const toast = useToast();
  const restore = useRestore(projectKey, doc, 'snapshot');
  const content = useQuery({
    enabled: !!open,
    queryKey: [projectKey, 'doc', 'snapshots', doc.id, open?.id],
    queryFn: () => call(api.GET('/v1/projects/{key}/docs/{doc}/snapshots/{snapshot}', { params: { path: { key: projectKey, doc: doc.id, snapshot: open!.id } } })),
  });
  return (
    <Drawer open title="Snapshots" onClose={onClose}>
      {open ? (
        <section aria-label={`Snapshot of ${open.day}`} className={s.preview}>
          <div className={s.actions}>
            <Button size="sm" variant="ghost" onClick={() => setOpen(null)}>← All snapshots</Button>
            <Button size="sm" variant="primary" onClick={() => setConfirm(true)}>Restore</Button>
          </div>
          <h3>{formatDate(open.day)}</h3>
          {content.data ? <MarkdownView markdown={content.data.markdown} /> : <p className={s.muted}>Loading…</p>}
          {confirm && (
            <Dialog open title={`Restore the snapshot of ${formatDate(open.day)}?`} onClose={() => setConfirm(false)} footer={<>
              <Button variant="ghost" onClick={() => setConfirm(false)}>Cancel</Button>
              <Button variant="primary" onClick={() => { setConfirm(false); restore.mutate(open.id, { onSuccess: () => { toast('Snapshot restored'); onClose(); } }); }}>Restore</Button>
            </>}>
              <p>The doc becomes this snapshot for everyone now. What is there now is kept as the version "Before restore".</p>
            </Dialog>
          )}
        </section>
      ) : (
        <>
          <p className={s.muted}>One a day for each day the doc changed, kept 30 days. They are not listed in Versions.</p>
          {list.data?.length === 0 && <p className={s.muted}>No snapshots yet</p>}
          <ol className={s.versions} aria-label="Snapshots">
            {list.data?.map((sn) => (
              <li key={sn.id}>
                <button type="button" className={s.versionOpen} onClick={() => setOpen(sn)}>
                  <strong>{formatDate(sn.day)}</strong><span className={s.muted}>{sn.title}</span>
                </button>
              </li>
            ))}
          </ol>
        </>
      )}
    </Drawer>
  );
}

function useRestore(projectKey: string, doc: Doc, kind: 'version' | 'snapshot') {
  const qc = useQueryClient();
  const toast = useToast();
  return useMutation({
    mutationFn: (id: string) => call(kind === 'version'
      ? api.POST('/v1/projects/{key}/docs/{doc}/versions/{version}/restore', { params: { path: { key: projectKey, doc: doc.id, version: id } } })
      : api.POST('/v1/projects/{key}/docs/{doc}/snapshots/{snapshot}/restore', { params: { path: { key: projectKey, doc: doc.id, snapshot: id } } })),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: versionKeys(projectKey, doc.id) });
      void qc.invalidateQueries({ queryKey: docKeys.all(projectKey) });
    },
    onError: (e) => toast(message(e), 'error'),
  });
}

/** A doc's Markdown shown read-only, block by block, with its marks. */
export function MarkdownView({ markdown }: { markdown: string }) {
  const blocks = parseMarkdown(markdown);
  if (!blocks.length) return <p className={s.muted}>Empty</p>;
  return <div className={s.readonly}>{blocks.map((b, i) => <BlockView key={i} b={b} />)}</div>;
}

function BlockView({ b }: { b: Block }) {
  const t = inline(b.text);
  switch (b.type) {
    case 'heading': {
      const level = Number(b.attrs.level ?? 1);
      return level === 1 ? <h1>{t}</h1> : level === 2 ? <h2>{t}</h2> : <h3>{t}</h3>;
    }
    case 'bullet': return <ul><li>{t}</li></ul>;
    case 'numbered': return <ol><li>{t}</li></ol>;
    case 'check': return <p>{b.attrs.checked ? '☑' : '☐'} {t}</p>;
    case 'quote': return <blockquote>{t}</blockquote>;
    case 'code': return <pre><code>{b.text.map((o) => (typeof o.insert === 'string' ? o.insert : '')).join('')}</code></pre>;
    case 'divider': return <hr />;
    case 'callout': return <p className={s.callout}>{String(b.attrs.icon ?? '💡')} {t}</p>;
    case 'table': {
      const rows = (b.attrs.rows as string[][] | undefined) ?? [];
      return <table><tbody>{rows.map((r, i) => <tr key={i}>{r.map((c, j) => <td key={j}>{c}</td>)}</tr>)}</tbody></table>;
    }
    case 'doc_link': return <p>📄 Doc link</p>;
    case 'image': return <p className={s.muted}>[image{b.attrs.alt ? `: ${String(b.attrs.alt)}` : ''}]</p>;
    case 'file': return <p className={s.muted}>[file{b.attrs.name ? `: ${String(b.attrs.name)}` : ''}]</p>;
    case 'task_list': return <p className={s.muted}>[task list]</p>;
    default: return <p>{t}</p>;
  }
}

function inline(d: Delta): ReactNode[] {
  return d.map((o, i) => {
    let n: ReactNode = typeof o.insert === 'string' ? o.insert : `@${o.insert.mention.label}`;
    const a = o.attributes ?? {};
    if (a.code) n = <code>{n}</code>;
    if (a.bold) n = <strong>{n}</strong>;
    if (a.italic) n = <em>{n}</em>;
    if (a.strike) n = <s>{n}</s>;
    if (a.highlight) n = <mark>{n}</mark>;
    if (a.link) n = <a href={a.link} rel="noreferrer noopener" target="_blank">{n}</a>;
    return <span key={i}>{n}</span>;
  });
}
