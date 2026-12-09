// The Waiting list (FR-3.2.9): every move that waits for a gate owner, with approve and reject for whoever decides it.
import { useState } from 'react';
import { Link, useParams } from 'react-router';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../../api/client';
import { call, message, type Schemas } from '../../api/call';
import { Button } from '../../components/Button';
import { Dialog } from '../../components/Dialog';
import { useToast } from '../../components/Toast';
import f from '../../components/Form.module.css';
import { STATUS_LABEL, storyKeys } from './api';
import s from './Task.module.css';

export type Approval = Schemas['Approval'];

/** Approvals live under [key, 'approval'] and [key, 'story'], which approval.* and story.* events refetch. */
export function useApprovals(key: string, story?: string) {
  return useQuery({
    queryKey: [key, 'approval', 'list', story ?? ''] as const,
    queryFn: () => call(api.GET('/v1/projects/{key}/approvals', { params: { path: { key }, query: { state: 'pending', story } } })).then((d) => d.items),
  });
}

/** "3 h" or "2 d": how long a request has waited. */
export function waited(at: string, now = Date.now()): string {
  const m = Math.max(0, Math.round((now - new Date(at).getTime()) / 60_000));
  if (m < 60) return `${m} min`;
  const h = Math.round(m / 60);
  return h < 48 ? `${h} h` : `${Math.round(h / 24)} d`;
}

export function useDecide(key: string) {
  const qc = useQueryClient();
  const toast = useToast();
  return useMutation({
    mutationFn: ({ id, approve, note }: { id: string; approve: boolean; note?: string }) => approve
      ? call(api.POST('/v1/projects/{key}/approvals/{approval}/approve', { params: { path: { key, approval: id } }, body: { note } }))
      : call(api.POST('/v1/projects/{key}/approvals/{approval}/reject', { params: { path: { key, approval: id } }, body: { note } })),
    onSuccess: (r, v) => {
      toast(v.approve ? `${r.story.ref} moved to ${STATUS_LABEL[r.story.status]}` : `${r.story.ref} stays in ${STATUS_LABEL[r.story.status]}`);
      void qc.invalidateQueries({ queryKey: [key, 'approval'] });
      void qc.invalidateQueries({ queryKey: storyKeys.all(key) });
    },
    onError: (e) => toast(message(e), 'error'),
  });
}

/** Approve, or reject with a note that becomes a comment on the story (FR-3.2.5). */
export function Decide({ projectKey, approval }: { projectKey: string; approval: Approval }) {
  const decide = useDecide(projectKey);
  const [rejecting, setRejecting] = useState(false);
  const [note, setNote] = useState('');
  if (!approval.canDecide) return null;
  const what = `${approval.story.ref} to ${STATUS_LABEL[approval.toStatus]}`;
  return (
    <div className={s.rowActions}>
      <Button size="sm" variant="primary" aria-label={`Approve ${what}`} disabled={decide.isPending}
        onClick={() => decide.mutate({ id: approval.id, approve: true })}>Approve</Button>
      <Button size="sm" aria-label={`Reject ${what}`} disabled={decide.isPending} onClick={() => setRejecting(true)}>Reject</Button>
      {rejecting && (
        <Dialog open title={`Reject ${what}?`} onClose={() => setRejecting(false)} footer={<>
          <Button variant="ghost" onClick={() => setRejecting(false)}>Cancel</Button>
          <Button variant="danger" onClick={() => { setRejecting(false); decide.mutate({ id: approval.id, approve: false, note }); }}>Reject</Button>
        </>}>
          <label className={f.label} htmlFor="reject-note">Note, posted as your comment on the story</label>
          <textarea id="reject-note" className={f.input} style={{ height: 'auto', padding: 10 }} rows={3} maxLength={2000} value={note}
            onChange={(e) => setNote(e.target.value)} />
        </Dialog>
      )}
    </div>
  );
}

export function WaitingPage() {
  const { key = '' } = useParams();
  const list = useApprovals(key);
  return (
    <section className={s.page} aria-labelledby="waiting-h">
      <h1 id="waiting-h" className={s.title}>Waiting</h1>
      <p className={s.muted}>Moves that wait for a gate owner's approval. The story keeps its status until then.</p>
      {list.error && <p role="alert">{message(list.error)}</p>}
      {list.data?.length === 0 && <p className={s.muted}>Nothing is waiting</p>}
      {!!list.data?.length && (
        <table className={s.table} aria-label="Waiting approvals">
          <thead><tr><th>Gate</th><th>Story</th><th>Move</th><th>Asked by</th><th>Owner</th><th>Waiting</th><th><span className="sr-only">Actions</span></th></tr></thead>
          <tbody>
            {list.data.map((a) => (
              <tr key={a.id}>
                <td>Gate {a.gate}</td>
                <td>
                  <span className={s.ref}>{a.story.ref}</span>{' '}
                  <Link className={s.storyLink} to={`/${key}/task/${a.story.ref}`}>{a.story.title}</Link>
                  {a.blocked && <> <span className={s.blocked}>Blocked by {a.blockedBy?.map((b) => b.ref).join(', ')}</span></>}
                </td>
                <td>{STATUS_LABEL[a.fromStatus]} → {STATUS_LABEL[a.toStatus]}</td>
                <td>{a.requestedBy?.displayName ?? '—'}{a.requestedVia && <span className={s.muted}> via token {a.requestedVia}</span>}</td>
                <td>{a.owner?.displayName ?? <span className={s.muted}>No owner: Owners and Admins</span>}</td>
                <td>{waited(a.requestedAt)}</td>
                <td><Decide projectKey={key} approval={a} /></td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}
