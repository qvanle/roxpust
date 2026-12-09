// Archive and Trash (FR-2.5.8, FR-2.5.9): archived docs leave the tree and are listed here, read-only; deleted docs wait
// 7 days in Trash, where Owners and Admins restore them or empty Trash.
import { useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../../api/client';
import { ApiError, call, message, type Schemas } from '../../api/call';
import { formatDate } from '../../app/projects';
import { Button } from '../../components/Button';
import { Dialog } from '../../components/Dialog';
import { useToast } from '../../components/Toast';
import { docKeys } from './api';
import s from './Wiki.module.css';

type Item = Schemas['BinItem'];

const went = (i: Item) => (i.children ? ` and ${i.children} under it` : '');

export function ArchivePage() {
  const { key = '' } = useParams();
  const list = useQuery({
    queryKey: [...docKeys.all(key), 'archived'],
    queryFn: () => call(api.GET('/v1/projects/{key}/docs/archived', { params: { path: { key } } })).then((d) => d.items),
  });
  return (
    <section className={s.doc} aria-labelledby="archive-h">
      <h1 id="archive-h" className={s.title}>Archive</h1>
      <p className={s.muted}>Archived docs are read-only and hidden from the tree. Open one to unarchive it.</p>
      {list.error && <p role="alert">{message(list.error)}</p>}
      {list.data?.length === 0 && <p className={s.muted}>Nothing is archived</p>}
      {!!list.data?.length && (
        <table className={s.bin} aria-label="Archived docs">
          <thead><tr><th>Doc</th><th>Archived</th><th>By</th></tr></thead>
          <tbody>
            {list.data.map((i) => (
              <tr key={i.id}>
                <td><Link to={`/${key}/wiki/${i.slug ?? i.id}`}>{i.title}</Link>{went(i) && <span className={s.muted}>{went(i)}</span>}</td>
                <td>{formatDate(i.at, true)}</td>
                <td>{i.by?.displayName ?? '—'}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

export function TrashPage() {
  const { key = '' } = useParams();
  const qc = useQueryClient();
  const toast = useToast();
  const navigate = useNavigate();
  const [confirm, setConfirm] = useState(false);
  const list = useQuery({
    queryKey: [...docKeys.all(key), 'trash'],
    queryFn: () => call(api.GET('/v1/projects/{key}/trash', { params: { path: { key } } })).then((d) => d.items),
    retry: false,
  });
  const done = () => qc.invalidateQueries({ queryKey: docKeys.all(key) });
  const restore = useMutation({
    mutationFn: (i: Item) => i.kind === 'story'
      ? call(api.POST('/v1/projects/{key}/stories/{story}/restore', { params: { path: { key, story: i.ref ?? i.id } } }))
        .then((st) => ({ title: `${st.ref} ${st.title}`, to: `/${key}/task/${st.ref}` }))
      : call(api.POST('/v1/projects/{key}/trash/{id}/restore', { params: { path: { key, id: i.id } } }))
        .then((d) => ({ title: d.title, to: `/${key}/wiki/${d.slug}` })),
    onSuccess: (d) => { toast(`${d.title} restored`); void done(); void qc.invalidateQueries({ queryKey: [key, 'story'] }); navigate(d.to); },
    onError: (e) => toast(message(e), 'error'),
  });
  const empty = useMutation({
    mutationFn: () => call(api.DELETE('/v1/projects/{key}/trash', { params: { path: { key } } })),
    onSuccess: () => { toast('Trash emptied'); void done(); },
    onError: (e) => toast(message(e), 'error'),
  });
  const refused = list.error instanceof ApiError && list.error.status === 403;
  return (
    <section className={s.doc} aria-labelledby="trash-h">
      <div className={s.titleRow}>
        <h1 id="trash-h" className={s.title}>Trash</h1>
        {!!list.data?.length && <Button variant="danger" onClick={() => setConfirm(true)}>Empty Trash</Button>}
      </div>
      {refused ? <p className={s.muted}>Only Owners and Admins open Trash. Ask one to restore a doc.</p> : (
        <p className={s.muted}>Deleted docs and stories stay here 7 days, then they are erased; docs go with their versions and snapshots.</p>
      )}
      {list.error && !refused && <p role="alert">{message(list.error)}</p>}
      {list.data?.length === 0 && <p className={s.muted}>Trash is empty</p>}
      {!!list.data?.length && (
        <table className={s.bin} aria-label="In Trash">
          <thead><tr><th>Doc or story</th><th>Deleted</th><th>By</th><th>Erased</th><th><span className="sr-only">Actions</span></th></tr></thead>
          <tbody>
            {list.data.map((i) => (
              <tr key={i.id}>
                <td>{i.kind === 'story' && <span className={s.muted}>{i.ref} </span>}{i.title}{went(i) && <span className={s.muted}>{went(i)}</span>}</td>
                <td>{formatDate(i.at, true)}</td>
                <td>{i.by?.displayName ?? '—'}</td>
                <td>{formatDate(i.purgeAt)}</td>
                <td><Button size="sm" aria-label={`Restore ${i.title}`} disabled={restore.isPending} onClick={() => restore.mutate(i)}>Restore</Button></td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {confirm && (
        <Dialog open title="Empty Trash?" onClose={() => setConfirm(false)} footer={<>
          <Button variant="ghost" onClick={() => setConfirm(false)}>Cancel</Button>
          <Button variant="danger" onClick={() => { setConfirm(false); empty.mutate(); }}>Erase all</Button>
        </>}>
          <p>Every doc and story in Trash is erased now, docs with their versions and snapshots. This cannot be undone.</p>
        </Dialog>
      )}
    </section>
  );
}
