import { useEffect, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { BASE } from './base';

export type LiveState = 'connecting' | 'live' | 'offline';

const TOPICS = ['doc', 'story', 'sprint', 'approval', 'member', 'project', 'notification'] as const;

/**
 * The project's live notices (TD-3 Live channels). Each event names a topic; queries under [key, topic] are
 * refetched. The browser reconnects by itself with Last-Event-ID, so nothing is missed.
 */
export function useProjectEvents(key: string | undefined): LiveState {
  const qc = useQueryClient();
  const [state, setState] = useState<LiveState>('connecting');

  useEffect(() => {
    if (!key || typeof EventSource === 'undefined') return;
    const es = new EventSource(`${BASE}api/v1/projects/${encodeURIComponent(key)}/events`, { withCredentials: true });
    es.onopen = () => setState('live');
    es.onerror = () => setState(es.readyState === EventSource.CLOSED ? 'offline' : 'connecting');
    const onEvent = (e: MessageEvent) => {
      void qc.invalidateQueries({ queryKey: [key, e.type] });
      // a sprint's header counts its stories, and its name and dates are its cycle doc's
      if (e.type === 'story' || e.type === 'doc') void qc.invalidateQueries({ queryKey: [key, 'sprint'] });
    };
    TOPICS.forEach((t) => es.addEventListener(t, onEvent));
    return () => es.close();
  }, [key, qc]);

  return state;
}

/**
 * The signed-in user's own live notices (pma #168): a notice for them, read in another tab, or an approval they own
 * changing refetches the bell at once. The browser reconnects by itself with Last-Event-ID.
 */
export function useMyEvents(): LiveState {
  const qc = useQueryClient();
  const [state, setState] = useState<LiveState>('connecting');

  useEffect(() => {
    if (typeof EventSource === 'undefined') return;
    const es = new EventSource(`${BASE}api/v1/me/events`, { withCredentials: true });
    es.onopen = () => {
      setState('live');
      void qc.invalidateQueries({ queryKey: ['notifications'] });   // anything missed while it was closed
    };
    es.onerror = () => setState(es.readyState === EventSource.CLOSED ? 'offline' : 'connecting');
    const onEvent = () => void qc.invalidateQueries({ queryKey: ['notifications'] });
    es.addEventListener('notification', onEvent);
    es.addEventListener('approval', onEvent);
    return () => es.close();
  }, [qc]);

  return state;
}
