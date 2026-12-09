import { useState } from 'react';
import { Link } from 'react-router';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../api/client';
import { call } from '../api/call';
import { useMyEvents } from '../app/events';
import { formatDate } from '../app/projects';
import s from './Bell.module.css';

/**
 * In-app notices: project lifecycle, token expiry, mentions, replies and approvals (FR-1.6.8, FR-1.7.10, FR-2.4.7),
 * and how many approvals wait on me. Live from my own event stream (pma #168); a slow refetch covers a stream that
 * cannot connect.
 */
export function Bell() {
  const [open, setOpen] = useState(false);
  const qc = useQueryClient();
  const live = useMyEvents();
  const notices = useQuery({
    queryKey: ['notifications'],
    queryFn: () => call(api.GET('/v1/me/notifications')),
    refetchInterval: live === 'live' ? false : 60_000,
  });
  const read = useMutation({
    mutationFn: () => call(api.POST('/v1/me/notifications/read', { body: { all: true } })),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['notifications'] }),
  });
  const unread = notices.data?.unread ?? 0;
  const items = notices.data?.items ?? [];
  const waiting = notices.data?.approvalsWaiting ?? 0;

  return (
    <div className={s.wrap} onBlur={(e) => !e.currentTarget.contains(e.relatedTarget) && setOpen(false)}>
      <button type="button" className={s.trigger} aria-haspopup="dialog" aria-expanded={open}
        aria-label={unread ? `Notifications, ${unread} unread` : 'Notifications'} onClick={() => setOpen((o) => !o)}>
        <span aria-hidden="true">🔔</span>
        {unread > 0 && <span className={s.badge} aria-hidden="true">{unread > 99 ? '99+' : unread}</span>}
      </button>
      {open && (
        <div className={s.panel} role="dialog" aria-label="Notifications" onKeyDown={(e) => e.key === 'Escape' && setOpen(false)}>
          <div className={s.head}>
            <strong>Notifications</strong>
            {unread > 0 && <button type="button" className={s.link} onClick={() => read.mutate()}>Mark all read</button>}
          </div>
          {waiting > 0 && (
            <p className={s.waiting} role="status">
              {waiting} {waiting === 1 ? 'approval waits' : 'approvals wait'} on you (Task → Waiting)
            </p>
          )}
          {items.length === 0 ? <p className={s.empty}>Nothing new</p> : (
            <ul className={s.list}>
              {items.map((n) => (
                <li key={n.id} className={n.read ? s.item : `${s.item} ${s.unread}`}>
                  {n.link ? <Link to={n.link} onClick={() => setOpen(false)}>{n.text}</Link> : <span>{n.text}</span>}
                  <span className={s.meta}>
                    {formatDate(n.createdAt, true)}
                    {n.projectKey && <> · <Link to={`/${n.projectKey}`} onClick={() => setOpen(false)}>{n.projectKey}</Link></>}
                    {n.kind === 'token_expiry' && <> · <Link to="/settings/profile" onClick={() => setOpen(false)}>API tokens</Link></>}
                  </span>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
    </div>
  );
}
