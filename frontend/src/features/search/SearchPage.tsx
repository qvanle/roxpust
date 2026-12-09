import { useId } from 'react';
import { Link, useParams, useSearchParams } from 'react-router';
import { message } from '../../api/call';
import f from '../../components/Form.module.css';
import { STATUS_LABEL } from '../task/api';
import { useSearch, type SearchHit } from './api';
import s from './Search.module.css';

const TYPES: [string, string][] = [
  ['', 'Any type'], ['pillar', 'Pillar'], ['strategy', 'Strategy'], ['tactic', 'Tactic'], ['plan', 'Plan'], ['cycle', 'Cycle'],
  ['subdoc', 'Sub-doc'], ['free', 'Free doc'], ['story', 'Story'],
];
const STATUSES: [string, string][] = [['', 'Any status'], ['draft', 'Draft'], ['ratified', 'Ratified'],
  ...Object.entries(STATUS_LABEL) as [string, string][]];

/** Search results with filters (FR-2.7.1, FR-2.7.2); the query and filters live in the URL, so a search can be shared. */
export function SearchPage() {
  const { key = '' } = useParams();
  const [params, setParams] = useSearchParams();
  const q = params.get('q') ?? '';
  const filters = { type: params.get('type') ?? '', author: params.get('author') ?? '', status: params.get('status') ?? '', archived: params.get('archived') === 'true' };
  const results = useSearch(key, q, filters);
  const set = (name: string, value: string) => {
    const next = new URLSearchParams(params);
    if (value) next.set(name, value);
    else next.delete(name);
    setParams(next, { replace: true });
  };
  const ids = { type: useId(), author: useId(), status: useId() };
  const items = results.data ?? [];

  return (
    <div className={s.page}>
      <h1 className={s.h1}>Search</h1>
      <form role="search" className={f.row} onSubmit={(e) => e.preventDefault()}>
        <input className={`${f.input} ${s.q}`} type="search" aria-label="Search this project" value={q} autoFocus
          onChange={(e) => set('q', e.target.value)} placeholder="Words, a doc title or a story ID" />
        <label className={f.field} htmlFor={ids.type}><span className={f.label}>Type</span>
          <select id={ids.type} className={f.select} value={filters.type} onChange={(e) => set('type', e.target.value)}>
            {TYPES.map(([v, l]) => <option key={v} value={v}>{l}</option>)}
          </select>
        </label>
        <label className={f.field} htmlFor={ids.author}><span className={f.label}>Author</span>
          <input id={ids.author} className={f.input} value={filters.author} placeholder="handle" onChange={(e) => set('author', e.target.value)} />
        </label>
        <label className={f.field} htmlFor={ids.status}><span className={f.label}>Status</span>
          <select id={ids.status} className={f.select} value={filters.status} onChange={(e) => set('status', e.target.value)}>
            {STATUSES.map(([v, l]) => <option key={v} value={v}>{l}</option>)}
          </select>
        </label>
        <label className={f.check}>
          <input type="checkbox" checked={filters.archived} onChange={(e) => set('archived', e.target.checked ? 'true' : '')} /> Archived
        </label>
      </form>
      {results.isError && <p role="alert" className={f.error}>{message(results.error)}</p>}
      {q.trim() && results.isSuccess && (
        <p className={s.count} role="status">{items.length === 0 ? 'Nothing found' : `${items.length} result${items.length === 1 ? '' : 's'}`}</p>
      )}
      <ol className={s.list} aria-label="Results">
        {items.map((h) => <Hit key={h.id} projectKey={key} hit={h} />)}
      </ol>
    </div>
  );
}

function Hit({ projectKey, hit }: { projectKey: string; hit: SearchHit }) {
  const to = hit.kind === 'story' ? `/${projectKey}/task/${hit.ref}` : `/${projectKey}/wiki/${hit.slug}`;
  const typeLabel = hit.kind === 'story' ? `Story ${hit.ref}` : TYPES.find(([v]) => v === hit.type)?.[1] ?? hit.type;
  return (
    <li className={s.hit} data-kind={hit.kind}>
      <Link to={to} className={s.title}>{hit.title}</Link>
      <span className={s.meta}>{typeLabel}{hit.status ? ` · ${statusLabel(hit.status)}` : ''}{hit.archived ? ' · archived' : ''}</span>
      {hit.snippet.length > 0 && (
        <p className={s.snippet}>{hit.snippet.map((p, i) => (p.hit ? <mark key={i}>{p.text}</mark> : <span key={i}>{p.text}</span>))}</p>
      )}
    </li>
  );
}

/** A doc's status (Draft, Ratified) or a story's (Idea … Done), as a word. */
function statusLabel(status: string) {
  if (status === 'draft') return 'Draft';
  if (status === 'ratified') return 'Ratified';
  return STATUS_LABEL[status as keyof typeof STATUS_LABEL] ?? status;
}
