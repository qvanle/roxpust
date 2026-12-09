import { useState } from 'react';
import { Link } from 'react-router';
import { useQueryClient } from '@tanstack/react-query';
import { message } from '../../api/call';
import { Button } from '../../components/Button';
import { Dialog } from '../../components/Dialog';
import f from '../../components/Form.module.css';
import { cancelImport, commitImport, startImport, type Import } from '../imports/api';
import { docKeys } from './api';
import s from './Wiki.module.css';

/**
 * Markdown import (FR-2.9): a .md file, a .zip of folders and .md files, or pasted text, under a parent or an area. A
 * preview lists every doc and refusal before anything is written; the user confirms or cancels (FR-2.9.5).
 */
export function ImportDialog({ projectKey, place, placeLabel, onClose }: {
  projectKey: string; place: { parentId?: string; root?: 'chain' | 'free' }; placeLabel: string; onClose: () => void;
}) {
  const qc = useQueryClient();
  const [file, setFile] = useState<File | null>(null);
  const [text, setText] = useState('');
  const [preview, setPreview] = useState<Import | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const fields: Record<string, string> = place.parentId ? { parentId: place.parentId } : { root: place.root ?? 'free' };
  const done = preview?.state === 'committed';

  const run = async (fn: () => Promise<void>) => {
    setError('');
    setBusy(true);
    try { await fn(); } catch (e) { setError(message(e)); } finally { setBusy(false); }
  };
  const close = () => {
    if (preview && preview.state === 'preview') void cancelImport(projectKey, preview.id).catch(() => undefined);
    onClose();
  };

  const footer = done ? <Button variant="primary" onClick={onClose}>Close</Button> : preview ? (
    <>
      <Button variant="ghost" onClick={close}>Cancel</Button>
      <Button variant="primary" disabled={busy || preview.refusals.length > 0} onClick={() => run(async () => {
        const r = await commitImport(projectKey, preview.id);
        setPreview(r);
        await qc.invalidateQueries({ queryKey: docKeys.all(projectKey) });
      })}>Import {preview.docs.length} doc{preview.docs.length === 1 ? '' : 's'}</Button>
    </>
  ) : (
    <>
      <Button variant="ghost" onClick={onClose}>Cancel</Button>
      <Button variant="primary" disabled={busy || (!file && !text.trim())} onClick={() => run(async () => {
        setPreview(await startImport(projectKey, 'markdown', file ? { file } : { text }, fields));
      })}>{busy ? 'Reading…' : 'Preview'}</Button>
    </>
  );

  return (
    <Dialog open title={`Import Markdown into ${placeLabel}`} onClose={close} footer={footer}>
      {!preview && (
        <div className={s.importForm}>
          <label className={f.field}><span className={f.label}>A .md file, or a .zip of folders and .md files</span>
            <input type="file" accept=".md,.markdown,.zip,text/markdown,application/zip" aria-label="Markdown or .zip file"
              onChange={(e) => { setFile(e.target.files?.[0] ?? null); setText(''); }} />
          </label>
          <label className={f.field}><span className={f.label}>Or paste Markdown</span>
            <textarea className={f.input} rows={6} value={text} disabled={!!file} aria-label="Paste Markdown" onChange={(e) => setText(e.target.value)} />
          </label>
        </div>
      )}
      {preview && !done && (
        <>
          <p role="status">{preview.docs.length} doc{preview.docs.length === 1 ? '' : 's'} to create from {preview.fileName}. Nothing is written until you import.</p>
          <ul className={s.importList} aria-label="Docs to create">
            {preview.docs.map((d) => (
              <li key={d.path} style={{ paddingLeft: d.depth * 16 }}>{d.title}{d.files > 0 && <span className={s.muted}> · {d.files} file{d.files === 1 ? '' : 's'}</span>}</li>
            ))}
          </ul>
          {preview.refusals.length > 0 && (
            <div role="alert">
              <p className={f.error}>These cannot be imported here, so nothing will be:</p>
              <ul aria-label="Refused">{preview.refusals.map((r) => <li key={r.file}><strong>{r.file}</strong>: {r.message}</li>)}</ul>
            </div>
          )}
        </>
      )}
      {preview && preview.brokenLinks.length > 0 && (
        <div>
          <p className={s.muted}>Links that lead nowhere; they keep their text:</p>
          <ul aria-label="Broken links">{preview.brokenLinks.map((b, i) => <li key={i}>{b.file}: {b.message}</li>)}</ul>
        </div>
      )}
      {done && (
        <>
          <p role="status">Imported {preview.created.length} doc{preview.created.length === 1 ? '' : 's'}.</p>
          <ul className={s.importList} aria-label="Imported docs">
            {preview.created.map((c) => <li key={c.id}><Link to={`/${projectKey}/wiki/${c.slug}`} onClick={onClose}>{c.title}</Link></li>)}
          </ul>
        </>
      )}
      {error && <p role="alert" className={f.error}>{error}</p>}
    </Dialog>
  );
}
