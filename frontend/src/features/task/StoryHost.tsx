// /<key>/task/<ID>: the story drawer over the page it was opened from (FR-3.6.1, FR-3.6.7, FR-3.6.8). Opened by a
// link, it sits over that page; opened cold, over the story's sprint board, or over the backlog.
import { useCallback, useEffect, useState } from 'react';
import { useLocation, useNavigate, useParams } from 'react-router';
import { message } from '../../api/call';
import { Button } from '../../components/Button';
import { useStory } from './api';
import { OverviewPage } from './Overview';
import { BacklogPage } from './Backlog';
import { SprintPage } from './Sprint';
import { StoryDrawer } from './StoryDrawer';
import d from './StoryDrawer.module.css';

/** Gives focus back to the card or row once the drawer is gone and the page has it on screen again. */
function focusLater(ref: string, tries = 60) {
  const el = document.querySelector<HTMLElement>(`[data-ref="${CSS.escape(ref)}"]`);
  if (el && !document.querySelector('[data-drawer]')) { el.focus(); return; }
  if (tries > 0) setTimeout(() => focusLater(ref, tries - 1), 30);
}

/** The stories around this one: its column on a board, its table elsewhere, in the order on screen. */
function useNeighbours(ref: string) {
  const [around, setAround] = useState<{ prev?: string; next?: string }>({});
  useEffect(() => {
    const read = () => {
      const el = document.querySelector<HTMLElement>(`[data-ref="${CSS.escape(ref)}"]`);
      const box = el?.closest('[role="list"]') ?? el?.closest('table');
      const refs = box ? Array.from(box.querySelectorAll<HTMLElement>('[data-ref]')).map((x) => x.dataset.ref!) : [];
      const i = refs.indexOf(ref);
      const next = { prev: i > 0 ? refs[i - 1] : undefined, next: i >= 0 && i < refs.length - 1 ? refs[i + 1] : undefined };
      setAround((a) => (a.prev === next.prev && a.next === next.next ? a : next));
    };
    read();
    const obs = new MutationObserver(read);
    obs.observe(document.body, { childList: true, subtree: true });
    return () => obs.disconnect();
  }, [ref]);
  return around;
}

export function StoryHost() {
  const { key = '', ref = '' } = useParams();
  const location = useLocation();
  const navigate = useNavigate();
  const story = useStory(key, ref);
  const from = (location.state as { from?: string } | null)?.from;
  const sprintFrom = from?.match(/\/task\/-\/sprint\/([^/]+)(\/list)?$/);
  const coldSprint = !from && story.data?.sprintId;
  const back = from ?? (coldSprint ? `/${key}/task/-/sprint/${story.data!.sprintId}` : `/${key}/task/-/backlog`);
  const fromOverview = !!from && /\/task\/?$/.test(from);
  const around = useNeighbours(story.data?.ref ?? ref);

  const close = useCallback(() => {
    const r = story.data?.ref ?? ref;
    navigate(back.replace(/^\/[^/]+/, `/${key}`));
    focusLater(r);
  }, [navigate, back, key, ref, story.data?.ref]);
  const step = (to: string) => navigate(`/${key}/task/${to}`, { state: { from: back } });

  const base = sprintFrom ? <SprintPage view={sprintFrom[2] ? 'list' : 'board'} sprintId={sprintFrom[1]} />
    : coldSprint ? <SprintPage view="board" sprintId={story.data!.sprintId!} />
      : fromOverview ? <OverviewPage />
        : story.isPending && !from ? null : <BacklogPage />;

  return (
    <>
      {base}
      {story.data ? (
        <StoryDrawer projectKey={key} story={story.data} onClose={close} prev={around.prev} next={around.next} onStep={step} />
      ) : story.isError ? (
        <>
          <div className={d.scrim} onClick={close} aria-hidden="true" />
          <aside className={d.drawer} role="dialog" aria-label={ref}>
            <header className={d.head}><span className={d.ref}>{ref}</span><Button size="sm" variant="ghost" icon aria-label="Close" onClick={close}>×</Button></header>
            <div className={d.body}><p role="alert">{message(story.error)}</p></div>
          </aside>
        </>
      ) : null}
    </>
  );
}
