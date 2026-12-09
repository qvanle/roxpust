// The Task page's first tab: what is running, what waits on me, what is next, the backlog, and what changed lately.
import { Link, useParams } from 'react-router';
import { formatDate } from '../../app/projects';
import { Button } from '../../components/Button';
import type { Schemas } from '../../api/call';
import { STATUS_LABEL, useProjectActivity, useSprints, useStorySummary, useVelocity, type Sprint } from './api';
import { useApprovals } from './Waiting';
import s from './Overview.module.css';

type StoryStatus = Schemas['StoryStatus'];

/** Done, then the work in flight, then not started: the order the bar fills in. */
const BAR: { label: string; statuses: StoryStatus[]; tone: string }[] = [
  { label: 'Done', statuses: ['done'], tone: 'green' },
  { label: 'Review', statuses: ['review'], tone: 'blue' },
  { label: 'In progress', statuses: ['specifying', 'implementing'], tone: 'amber' },
  { label: 'Not started', statuses: ['idea', 'refining', 'ready'], tone: 'grey' },
];

export function OverviewPage() {
  const { key = '' } = useParams();
  const sprints = useSprints(key);
  const all = [...(sprints.data ?? [])].sort((a, b) => (a.start ?? '').localeCompare(b.start ?? ''));
  const active = all.filter((x) => x.state === 'active');
  const next = all.find((x) => x.state === 'planned');
  const today = new Date().toLocaleDateString(undefined, { weekday: 'short', month: 'short', day: 'numeric' });
  return (
    <div className={s.page}>
      <div className={s.heading}>
        <h1>Overview</h1>
        <span className={s.muted}>{today} · {active.length === 1 ? '1 sprint running' : `${active.length} sprints running`}</span>
      </div>

      <section aria-label="Active sprints" className={s.sprints}>
        {active.length === 0 && !sprints.isPending && (
          <div className={s.card}><p className={s.muted}>No sprint is running. Start one from its cycle doc once it is ratified.</p></div>
        )}
        {active.map((sp) => <SprintCard key={sp.id} projectKey={key} sprint={sp} />)}
      </section>

      <div className={s.row}>
        <WaitingCard projectKey={key} />
        <UpNext projectKey={key} sprint={next} />
        <BacklogCard projectKey={key} />
      </div>

      <RecentActivity projectKey={key} />
    </div>
  );
}

function SprintCard({ projectKey, sprint }: { projectKey: string; sprint: Sprint }) {
  const sum = useStorySummary(projectKey, sprint.id);
  const total = sum.data?.total ?? sprint.total ?? 0;
  const parts = BAR.map((b) => ({ ...b, n: b.statuses.reduce((t, st) => t + (sum.data?.byStatus[st] ?? 0), 0) }));
  const left = sprint.daysLeft == null ? '' : sprint.daysLeft === 1 ? '1 day left' : `${sprint.daysLeft} days left`;
  return (
    <Link to={`/${projectKey}/task/-/sprint/${sprint.id}`} className={s.card} aria-label={`${sprint.title}, ${left}`}>
      <div className={s.cardTop}>
        <span className={s.badge} data-tone="green">Active</span>
        <strong className={s.sprintName}>{sprint.title}</strong>
        <span className={s.left}>{left}</span>
      </div>
      {sprint.goal && <p className={s.goal}>{sprint.goal}</p>}
      <div className={s.bar} role="img" aria-label={parts.map((p) => `${p.label} ${p.n}`).join(', ')}>
        {total > 0 && parts.map((p) => p.n > 0 && <span key={p.label} data-tone={p.tone} style={{ width: `${(p.n / total) * 100}%` }} />)}
      </div>
      <div className={s.legend}>
        {parts.map((p) => <span key={p.label}><i data-tone={p.tone} aria-hidden="true" />{p.label} {p.n}</span>)}
        <span className={s.count}>{sprint.done ?? parts[0].n} / {total} stories</span>
      </div>
    </Link>
  );
}

function WaitingCard({ projectKey }: { projectKey: string }) {
  const approvals = useApprovals(projectKey);
  const mine = (approvals.data ?? []).filter((a) => a.canDecide);
  return (
    <section className={s.card} aria-labelledby="ov-waiting">
      <h2 id="ov-waiting" className={s.h}>Waiting on you {mine.length > 0 && <span className={s.badge} data-tone="amber">{mine.length}</span>}</h2>
      {mine.length === 0 && <p className={s.muted}>Nothing waits on you.</p>}
      <ul className={s.list}>
        {mine.slice(0, 4).map((a) => (
          <li key={a.id}>
            <Link to={`/${projectKey}/task/${a.story.ref}`} state={{ from: `/${projectKey}/task` }}><span className={s.ref}>{a.story.ref}</span> {a.story.title}</Link>
            <span className={s.muted}>Gate {a.gate}</span>
          </li>
        ))}
      </ul>
      <Link className={s.more} to={`/${projectKey}/task/-/waiting`}>Open Waiting →</Link>
    </section>
  );
}

function UpNext({ projectKey, sprint }: { projectKey: string; sprint?: Sprint }) {
  const velocity = useVelocity(projectKey, sprint?.planId ?? undefined);
  const avg = velocity.data?.average;
  const range = sprint?.start && sprint.end ? `${formatDate(sprint.start)} – ${formatDate(sprint.end)}` : 'No dates yet';
  return (
    <section className={s.card} aria-labelledby="ov-next">
      <h2 id="ov-next" className={s.h}>Up next</h2>
      {!sprint && <p className={s.muted}>No planned sprint. Add one with New sprint.</p>}
      {sprint && (
        <ul className={s.list}>
          <li><Link to={`/${projectKey}/task/-/sprint/${sprint.id}`}><i className={s.planned} aria-hidden="true" />{sprint.title}</Link><span className={s.muted}>{range}</span></li>
          {!sprint.ratified && (
            <li><span className={s.warn}>Its cycle doc is Draft: ratify it to start on time.</span>
              <Link to={`/${projectKey}/wiki/${sprint.slug ?? sprint.cycleId}`}>Open</Link></li>
          )}
          {avg != null && <li><span className={s.muted}>Plan velocity</span><strong>{Math.round(avg * 10) / 10} stories / sprint</strong></li>}
        </ul>
      )}
    </section>
  );
}

function BacklogCard({ projectKey }: { projectKey: string }) {
  const sum = useStorySummary(projectKey, 'none');
  const d = sum.data;
  return (
    <section className={s.card} aria-labelledby="ov-backlog">
      <h2 id="ov-backlog" className={s.h}>Backlog</h2>
      <dl className={s.stats}>
        <div><dd>{d?.total ?? '–'}</dd><dt>stories</dt></div>
        <div><dd>{d?.byStatus.ready ?? '–'}</dd><dt>Ready</dt></div>
        <div><dd data-tone={d && d.byPriority.urgent > 0 ? 'red' : undefined}>{d?.byPriority.urgent ?? '–'}</dd><dt>urgent</dt></div>
      </dl>
      <Link className={s.more} to={`/${projectKey}/task/-/backlog`}>Plan the next sprint →</Link>
    </section>
  );
}

function RecentActivity({ projectKey }: { projectKey: string }) {
  const feed = useProjectActivity(projectKey);
  const items = feed.data?.pages.flatMap((p) => p.items) ?? [];
  return (
    <section className={s.card} aria-labelledby="ov-activity">
      <h2 id="ov-activity" className={s.h}>Recent activity</h2>
      {items.length === 0 && !feed.isPending && <p className={s.muted}>Nothing has happened yet.</p>}
      <ul className={s.list} aria-label="Recent activity">
        {items.map((e) => (
          <li key={e.id}>
            <span><strong>{e.actor?.displayName ?? 'Someone'}</strong>{e.via ? ` via token ${e.via}` : ''} {what(e)}{' '}
              {e.story && <Link to={`/${projectKey}/task/${e.story.ref}`} state={{ from: `/${projectKey}/task` }}><span className={s.ref}>{e.story.ref}</span> {e.story.title}</Link>}</span>
            <time className={s.muted} dateTime={e.at} title={formatDate(e.at, true)}>{ago(e.at)}</time>
          </li>
        ))}
      </ul>
      {feed.hasNextPage && <Button size="sm" variant="ghost" disabled={feed.isFetchingNextPage} onClick={() => void feed.fetchNextPage()}>Show more</Button>}
    </section>
  );
}

type Entry = Schemas['StoryActivity'];

/** One history entry as a phrase: "moved … to Review", "approved Gate 2 on …". */
export function what(e: Entry): string {
  const d = (e.data ?? {}) as Record<string, unknown>;
  const st = (v: unknown) => (typeof v === 'string' && v in STATUS_LABEL ? STATUS_LABEL[v as StoryStatus] : String(v ?? ''));
  switch (e.kind) {
    case 'created': return 'created';
    case 'updated': return 'edited';
    case 'status': return `moved to ${st(d.to)}:`;
    case 'approval_requested': return `asked Gate ${d.gate ?? ''} to move to ${st(d.to)}:`.replace('Gate  ', 'a gate ');
    case 'approved': return `approved${d.gate ? ` Gate ${d.gate}` : ''} on`;
    case 'rejected': return `rejected${d.gate ? ` Gate ${d.gate}` : ''} on`;
    case 'self_approved': return `moved to ${st(d.to)} (own gate):`;
    case 'cancelled': return 'cancelled a request on';
    case 'moved_back': return `moved back to ${st(d.to)}:`;
    case 'planned': return d.sprint ? 'planned into a sprint:' : 'moved to the backlog:';
    case 'ranked': return 'reordered';
    case 'deleted': return 'deleted';
    case 'restored': return 'restored';
    case 'imported': return 'imported';
    default:
      if (e.kind.startsWith('subtask')) return 'changed a sub-task of';
      if (e.kind.startsWith('link')) return 'changed a link of';
      return e.kind.replace(/_/g, ' ');
  }
}

/** "8 min ago", "3 h ago", "Yesterday", or the date. */
export function ago(at: string, now = Date.now()): string {
  const m = Math.max(0, Math.round((now - new Date(at).getTime()) / 60_000));
  if (m < 1) return 'just now';
  if (m < 60) return `${m} min ago`;
  const h = Math.round(m / 60);
  if (h < 24) return `${h} h ago`;
  if (h < 48) return 'Yesterday';
  return formatDate(at);
}
