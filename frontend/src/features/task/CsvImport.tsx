import { useState } from 'react';
import { Link } from 'react-router';
import { useQueryClient } from '@tanstack/react-query';
import { message } from '../../api/call';
import { Button } from '../../components/Button';
import { Dialog } from '../../components/Dialog';
import f from '../../components/Form.module.css';
import { cancelImport, commitImport, mapImport, startImport, type Import } from '../imports/api';
import s from './Task.module.css';

const FIELDS: [string, string][] = [
  ['title', 'Title'], ['description', 'Description'], ['status', 'Status'], ['assignee', 'Assignee (email or handle)'], ['priority', 'Priority'],
  ['labels', 'Labels'], ['due_date', 'Due date'], ['tactic', 'Tactic'], ['vikunja_id', 'Vikunja ID'],
];

/**
 * CSV import from Vikunja (FR-3.8), for Owners and Admins: upload, map the columns, look at every row with its reason
 * if it fails and a warning if its title exists, untick rows, then import all of them or none.
 */
export function CsvImportDialog({ projectKey, onClose }: { projectKey: string; onClose: () => void }) {
  const qc = useQueryClient();
  const [file, setFile] = useState<File | null>(null);
  const [imp, setImp] = useState<Import | null>(null);
  const [mapping, setMapping] = useState<Record<string, string>>({});
  const [step, setStep] = useState<'upload' | 'map' | 'rows' | 'done'>('upload');
  const [skip, setSkip] = useState<Set<number>>(new Set());
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const run = async (fn: () => Promise<void>) => {
    setError('');
    setBusy(true);
    try { await fn(); } catch (e) { setError(message(e)); } finally { setBusy(false); }
  };
  const close = () => {
    if (imp && imp.state === 'preview') void cancelImport(projectKey, imp.id).catch(() => undefined);
    onClose();
  };
  const csv = imp?.csv;
  const rows = csv?.rows ?? [];
  const count = rows.filter((r) => !skip.has(r.row)).length;

  const footer = {
    upload: <><Button variant="ghost" onClick={onClose}>Cancel</Button>
      <Button variant="primary" disabled={!file || busy} onClick={() => run(async () => {
        const r = await startImport(projectKey, 'csv', { file: file! });
        setImp(r);
        setMapping({ ...(r.csv?.mapping ?? {}) });
        setStep('map');
      })}>{busy ? 'Reading…' : 'Next'}</Button></>,
    map: <><Button variant="ghost" onClick={close}>Cancel</Button>
      <Button variant="primary" disabled={busy || !mapping.title} onClick={() => run(async () => {
        const r = await mapImport(projectKey, imp!.id, mapping);
        setImp(r);
        setSkip(new Set());
        setStep('rows');
      })}>Preview</Button></>,
    rows: <><Button variant="ghost" onClick={() => setStep('map')}>Back</Button>
      <Button variant="primary" disabled={busy || count === 0} onClick={() => run(async () => {
        const r = await commitImport(projectKey, imp!.id, { mapping, skip: [...skip] });
        setImp(r);
        setStep('done');
        await qc.invalidateQueries({ queryKey: [projectKey, 'story'] });
      })}>Import {count} {count === 1 ? 'story' : 'stories'}</Button></>,
    done: <Button variant="primary" onClick={onClose}>Close</Button>,
  }[step];

  return (
    <Dialog open title="Import stories from CSV" onClose={close} footer={footer}>
      {step === 'upload' && (
        <label className={f.field}><span className={f.label}>A CSV export from Vikunja, with a header row</span>
          <input type="file" accept=".csv,text/csv" aria-label="CSV file" onChange={(e) => setFile(e.target.files?.[0] ?? null)} />
        </label>
      )}
      {step === 'map' && csv && (
        <div className={s.importMap} role="group" aria-label="Map columns">
          <p className={s.muted}>{csv.total} rows in {imp!.fileName}. Pick the column for each field.</p>
          {FIELDS.map(([field, label]) => (
            <label key={field} className={f.field}><span className={f.label}>{label}</span>
              <select className={f.select} value={mapping[field] ?? ''} aria-label={label}
                onChange={(e) => setMapping((m) => { const n = { ...m }; if (e.target.value) n[field] = e.target.value; else delete n[field]; return n; })}>
                <option value="">Not imported</option>
                {csv.columns.map((c) => <option key={c} value={c}>{c}</option>)}
              </select>
            </label>
          ))}
        </div>
      )}
      {step === 'rows' && csv && (
        <>
          <p role="status">{csv.total - csv.failing} of {csv.total} rows can be imported{csv.failing ? `; ${csv.failing} failing` : ''}. Nothing is written until you import.</p>
          <div className={s.importRows}>
            <table className={s.table} aria-label="Rows">
              <thead><tr><th>Import</th><th>Row</th><th>Title</th><th>Status</th><th>Assignee</th><th>Notes</th></tr></thead>
              <tbody>
                {rows.map((r) => (
                  <tr key={r.row} data-row={r.row} data-failing={r.error ? 'true' : undefined}>
                    <td><input type="checkbox" aria-label={`Import row ${r.row}`} checked={!skip.has(r.row)}
                      onChange={(e) => setSkip((x) => { const n = new Set(x); if (e.target.checked) n.delete(r.row); else n.add(r.row); return n; })} /></td>
                    <td>{r.row}</td><td>{r.title}</td><td>{r.status}</td><td>{r.assignee ?? ''}</td>
                    <td>
                      {r.error && <span className={f.error}>{r.error}</span>}
                      {r.duplicate && <span className={s.muted}> A story with this title exists</span>}
                      {r.newLabels && r.newLabels.length > 0 && <span className={s.muted}> New label {r.newLabels.join(', ')}</span>}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </>
      )}
      {step === 'done' && imp && (
        <>
          <p role="status">Imported {imp.created.length} {imp.created.length === 1 ? 'story' : 'stories'}.</p>
          <ul aria-label="Imported stories" className={s.importDone}>
            {imp.created.map((c) => <li key={c.id}><Link to={`/${projectKey}/task/${c.ref}`} onClick={onClose}>{c.ref}</Link> {c.title}</li>)}
          </ul>
        </>
      )}
      {error && <p role="alert" className={f.error}>{error}</p>}
    </Dialog>
  );
}
