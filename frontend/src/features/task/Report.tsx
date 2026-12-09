// A sprint's Report view (FR-3.5): the summary, the burndown, the plan's velocity and the cycle's report docs. Each
// chart shows values on hover and has a table view (FR-3.5.6).
import { useState } from 'react';
import { Link } from 'react-router';
import { useQuery } from '@tanstack/react-query';
import { api } from '../../api/client';
import { call, message, type Schemas } from '../../api/call';
import { formatDate } from '../../app/projects';
import { Button } from '../../components/Button';
import type { Sprint } from './api';
import s from './Task.module.css';

type Burndown = Schemas['Burndown'];
type Velocity = Schemas['Velocity'];

const W = 720;
const H = 240;
const PAD = { l: 36, r: 16, t: 16, b: 28 };
const KIND: Record<string, string> = { kickoff: 'Kickoff', daily: 'Daily', review: 'Review' };
const day = (d: string) => new Date(`${d}T00:00:00`).toLocaleDateString(undefined, { day: 'numeric', month: 'short' });

export function SprintReport({ projectKey, sprint }: { projectKey: string; sprint: Sprint }) {
  const burn = useQuery({
    queryKey: [projectKey, 'sprint', 'burndown', sprint.id],
    queryFn: () => call(api.GET('/v1/projects/{key}/sprints/{sprint}/burndown', { params: { path: { key: projectKey, sprint: sprint.id } } })),
  });
  const velocity = useQuery({
    queryKey: [projectKey, 'sprint', 'velocity', sprint.planId],
    queryFn: () => call(api.GET('/v1/projects/{key}/plans/{plan}/velocity', { params: { path: { key: projectKey, plan: sprint.planId } } })),
  });
  const reports = useQuery({
    queryKey: [projectKey, 'sprint', 'reports', sprint.id],
    queryFn: () => call(api.GET('/v1/projects/{key}/sprints/{sprint}/reports', { params: { path: { key: projectKey, sprint: sprint.id } } })),
  });
  return (
    <div className={s.report}>
      {burn.data && <Summary b={burn.data} />}
      <section aria-labelledby="burn-h" className={s.reportBlock}>
        <h2 id="burn-h" className={s.h2}>Burndown {burn.data?.frozen && <span className={s.muted}>· as it stood at close</span>}</h2>
        {burn.isError ? <p role="alert">{message(burn.error)}</p> : burn.data ? <BurndownChart b={burn.data} /> : <p className={s.muted}>Loading…</p>}
      </section>
      <section aria-labelledby="vel-h" className={s.reportBlock}>
        <h2 id="vel-h" className={s.h2}>Velocity</h2>
        {velocity.isError ? <p role="alert">{message(velocity.error)}</p> : velocity.data ? <VelocityChart v={velocity.data} /> : <p className={s.muted}>Loading…</p>}
      </section>
      <section aria-labelledby="rep-h" className={s.reportBlock}>
        <h2 id="rep-h" className={s.h2}>Reports</h2>
        <table className={s.table} aria-label="Reports">
          <thead><tr><th>Type</th><th>Doc</th><th>Date</th><th>Author</th></tr></thead>
          <tbody>
            {(reports.data?.items ?? []).map((r) => (
              <tr key={r.id}>
                <td>{KIND[r.kind]}</td>
                <td><Link to={`/${projectKey}/wiki/${r.slug}`}>{r.title}</Link></td>
                <td>{formatDate(r.createdAt)}</td>
                <td>{r.author?.displayName ?? '—'}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>
    </div>
  );
}

/** Done, carried over, returned to the backlog, and the average days from Ready to Done (FR-3.5.7). */
function Summary({ b }: { b: Burndown }) {
  const m = b.summary;
  return (
    <dl className={s.summary} aria-label="Summary">
      <div><dt>Done</dt><dd>{m.done}</dd></div>
      <div><dt>Carried over</dt><dd>{m.carried ?? '—'}</dd></div>
      <div><dt>Returned</dt><dd>{m.returned ?? '—'}</dd></div>
      <div><dt>Ready to Done</dt><dd>{m.readyToDoneDays != null ? `${m.readyToDoneDays} days on average` : '—'}</dd></div>
    </dl>
  );
}

function useTableToggle(name: string) {
  const [table, setTable] = useState(false);
  const button = (
    <Button size="sm" aria-pressed={table} onClick={() => setTable((t) => !t)}>{table ? `${name} as a chart` : 'Table view'}</Button>
  );
  return { table, button };
}

/** Open stories per day against the ideal line; a rise is marked "+N added" (FR-3.5.1, FR-3.5.2). */
function BurndownChart({ b }: { b: Burndown }) {
  const { table, button } = useTableToggle('Burndown');
  const [hover, setHover] = useState<number | null>(null);
  const span = b.start && b.end ? Math.round((new Date(`${b.end}T00:00:00`).getTime() - new Date(`${b.start}T00:00:00`).getTime()) / 86_400_000) + 1 : b.points.length;
  const max = Math.max(1, b.scope, ...b.points.map((p) => p.open));
  const x = (i: number) => PAD.l + ((W - PAD.l - PAD.r) * (i + 1)) / Math.max(1, span);
  const y = (v: number) => PAD.t + (H - PAD.t - PAD.b) * (1 - v / max);
  const path = [`M ${PAD.l} ${y(b.scope)}`, ...b.points.map((p, i) => `L ${x(i)} ${y(p.open)}`)].join(' ');
  const last = b.points.at(-1);
  return (
    <div>
      <div className={s.chartBar}>{button}<span className={s.muted}>Days counted in {b.zone}</span></div>
      {table ? (
        <table className={s.table} aria-label="Burndown">
          <thead><tr><th>Day</th><th>Open</th><th>Added</th></tr></thead>
          <tbody>
            <tr><td>Start</td><td>{b.scope}</td><td /></tr>
            {b.points.map((p) => <tr key={p.day}><td>{day(p.day)}</td><td>{p.open}</td><td>{p.added || ''}</td></tr>)}
          </tbody>
        </table>
      ) : (
        <div className={s.chartWrap}>
          <svg viewBox={`0 0 ${W} ${H}`} className={s.chart} role="img"
            aria-label={`Burndown: ${b.scope} open at the start${last ? `, ${last.open} open on ${day(last.day)}` : ''}. Table view lists every day.`}>
            {[0, Math.round(max / 2), max].map((v) => (
              <g key={v}>
                <line x1={PAD.l} x2={W - PAD.r} y1={y(v)} y2={y(v)} className={s.gridLine} />
                <text x={PAD.l - 6} y={y(v) + 4} textAnchor="end" className={s.axis}>{v}</text>
              </g>
            ))}
            <line x1={PAD.l} y1={y(b.scope)} x2={x(span - 1)} y2={y(0)} className={s.ideal} />
            <path d={path} className={s.burnLine} />
            {b.points.map((p, i) => (
              <g key={p.day}>
                {p.added > 0 && <text x={x(i)} y={y(p.open) - 12} textAnchor="middle" className={s.addedMark}>+{p.added} added</text>}
                <circle cx={x(i)} cy={y(p.open)} r={hover === i ? 6 : 4} className={s.burnPoint} data-day={p.day}
                  tabIndex={0} aria-label={`${day(p.day)}: ${p.open} open`}
                  onMouseEnter={() => setHover(i)} onMouseLeave={() => setHover(null)} onFocus={() => setHover(i)} onBlur={() => setHover(null)} />
              </g>
            ))}
            {b.points.length > 0 && [0, b.points.length - 1].map((i) => (
              <text key={i} x={x(i)} y={H - 8} textAnchor="middle" className={s.axis}>{day(b.points[i].day)}</text>
            ))}
          </svg>
          {hover != null && b.points[hover] && (
            <div role="tooltip" className={s.tip} style={{ left: `${(x(hover) / W) * 100}%`, top: `${(y(b.points[hover].open) / H) * 100}%` }}>
              {day(b.points[hover].day)}: {b.points[hover].open} open{b.points[hover].added ? `, +${b.points[hover].added} added` : ''}
            </div>
          )}
        </div>
      )}
    </div>
  );
}

/** Stories done in each of the plan's last 6 closed sprints, and the average (FR-3.5.3). */
function VelocityChart({ v }: { v: Velocity }) {
  const { table, button } = useTableToggle('Velocity');
  const [hover, setHover] = useState<number | null>(null);
  if (v.items.length === 0) return <p className={s.muted}>No closed sprint in this plan yet.</p>;
  const max = Math.max(1, ...v.items.map((b) => b.done));
  const slot = (W - PAD.l - PAD.r) / v.items.length;
  const y = (n: number) => PAD.t + (H - PAD.t - PAD.b) * (1 - n / max);
  return (
    <div>
      <div className={s.chartBar}>{button}<span>Average <strong>{v.average}</strong> a sprint</span></div>
      {table ? (
        <table className={s.table} aria-label="Velocity">
          <thead><tr><th>Sprint</th><th>Done</th></tr></thead>
          <tbody>{v.items.map((b) => <tr key={b.sprintId}><td>{b.title}</td><td>{b.done}</td></tr>)}</tbody>
        </table>
      ) : (
        <div className={s.chartWrap}>
          <svg viewBox={`0 0 ${W} ${H}`} className={s.chart} role="img"
            aria-label={`Velocity: ${v.items.map((b) => `Cycle ${b.number} ${b.done}`).join(', ')}; average ${v.average}`}>
            <line x1={PAD.l} x2={W - PAD.r} y1={y(v.average)} y2={y(v.average)} className={s.ideal} />
            {v.items.map((b, i) => (
              <g key={b.sprintId}>
                <rect x={PAD.l + i * slot + slot * 0.2} width={slot * 0.6} y={y(b.done)} height={H - PAD.b - y(b.done)} className={s.bar}
                  data-done={b.done} tabIndex={0} aria-label={`Cycle ${b.number}: ${b.done} done`}
                  onMouseEnter={() => setHover(i)} onMouseLeave={() => setHover(null)} onFocus={() => setHover(i)} onBlur={() => setHover(null)} />
                <text x={PAD.l + i * slot + slot / 2} y={y(b.done) - 6} textAnchor="middle" className={s.axis}>{b.done}</text>
                <text x={PAD.l + i * slot + slot / 2} y={H - 8} textAnchor="middle" className={s.axis}>Cycle {b.number}</text>
              </g>
            ))}
          </svg>
          {hover != null && (
            <div role="tooltip" className={s.tip} style={{ left: `${((PAD.l + hover * slot + slot / 2) / W) * 100}%`, top: `${(y(v.items[hover].done) / H) * 100}%` }}>
              {v.items[hover].title}: {v.items[hover].done} done
            </div>
          )}
        </div>
      )}
    </div>
  );
}
