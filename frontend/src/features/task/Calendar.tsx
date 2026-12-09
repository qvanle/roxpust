// The calendar (FR-3.4.5): every sprint as a bar on a timeline, coloured by plan, with Planned, Active or Closed shown
// by word and shape. Views from a week to a year, an agenda, and custom ranges kept in the address (so a view is a
// link) and saved by name in this browser. A sprint's dates live in its cycle doc: dragging a bar's edge edits them.
import { useMemo, useRef, useState } from 'react';
import { Link, useParams, useSearchParams } from 'react-router';
import { message } from '../../api/call';
import { Button } from '../../components/Button';
import { useToast } from '../../components/Toast';
import { useDocTree, useUpdateDoc } from '../wiki/api';
import { useSprints, type Sprint } from './api';
import { SprintState, formatRange } from './Sprint';
import s from './Calendar.module.css';

const PLAN_COLORS = ['var(--indigo)', 'var(--moss)', 'var(--ember)', 'var(--violet)', 'var(--teal)', 'var(--rose)'];
const DAY = 86_400_000;
const VIEWS = [['week', 'Week'], ['2weeks', '2 weeks'], ['month', 'Month'], ['quarter', 'Quarter'], ['year', 'Year'], ['agenda', 'Agenda'], ['custom', 'Custom…']] as const;
type View = (typeof VIEWS)[number][0];
type Unit = 'day' | 'week' | 'month';
type State = Sprint['state'];
const STATES: State[] = ['active', 'planned', 'closed'];
const STATE_LABEL: Record<State, string> = { active: 'Active', planned: 'Planned', closed: 'Closed' };

const toDate = (d: string) => new Date(`${d}T00:00:00`);
const iso = (d: Date) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
const addDays = (d: Date, n: number) => new Date(d.getFullYear(), d.getMonth(), d.getDate() + n);
const short = (d: Date) => d.toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
const dayCount = (a: Date, b: Date) => Math.round((b.getTime() - a.getTime()) / DAY);

/** The window a view shows: [from, to) and the column unit. */
export function windowOf(view: View, at: Date, custom: { from?: string; to?: string; cols?: string }): { from: Date; to: Date; unit: Unit } {
  const y = at.getFullYear(), m = at.getMonth();
  switch (view) {
    case 'week': case '2weeks': {
      const from = addDays(at, -((at.getDay() + 6) % 7));
      return { from, to: addDays(from, view === 'week' ? 7 : 14), unit: 'day' };
    }
    case 'month': case 'agenda': return { from: new Date(y, m, 1), to: new Date(y, m + 1, 1), unit: 'day' };
    case 'quarter': { const q = m - (m % 3); return { from: new Date(y, q, 1), to: new Date(y, q + 3, 1), unit: 'week' }; }
    case 'year': return { from: new Date(y, 0, 1), to: new Date(y + 1, 0, 1), unit: 'month' };
    case 'custom': {
      const from = custom.from ? toDate(custom.from) : new Date(y, m, 1);
      let to = custom.to ? addDays(toDate(custom.to), 1) : new Date(y, m + 3, 1);
      if (to <= from) to = addDays(from, 1);
      const days = dayCount(from, to);
      const unit = custom.cols === 'day' || custom.cols === 'week' || custom.cols === 'month' ? custom.cols : days <= 45 ? 'day' : days <= 200 ? 'week' : 'month';
      return { from, to, unit };
    }
  }
}

function columns(from: Date, to: Date, unit: Unit) {
  const out: { at: Date; end: Date }[] = [];
  let d = unit === 'month' ? new Date(from.getFullYear(), from.getMonth(), 1) : from;
  while (d < to) {
    const next = unit === 'day' ? addDays(d, 1) : unit === 'week' ? addDays(d, 7) : new Date(d.getFullYear(), d.getMonth() + 1, 1);
    out.push({ at: d < from ? from : d, end: next > to ? to : next });
    d = next;
  }
  return out;
}

type Saved = { name: string; params: string };
const savedKey = (key: string) => `rox.calendar.views.${key}`;
function readSaved(key: string): Saved[] {
  try { return JSON.parse(localStorage.getItem(savedKey(key)) ?? '[]') as Saved[]; } catch { return []; }
}

export function CalendarPage() {
  const { key = '' } = useParams();
  const sprints = useSprints(key);
  const tree = useDocTree(key);
  const [params, setParams] = useSearchParams();
  const view = (VIEWS.some(([v]) => v === params.get('view')) ? params.get('view') : 'month') as View;
  const at = params.get('at') ? toDate(params.get('at')!) : new Date();
  const custom = { from: params.get('from') ?? undefined, to: params.get('to') ?? undefined, cols: params.get('cols') ?? undefined };
  const rows = (params.get('rows') ?? 'plan') as 'plan' | 'status' | 'one';
  const show = (params.get('show')?.split(',').filter((x): x is State => STATES.includes(x as State))) ?? STATES;
  const { from, to, unit } = windowOf(view, at, custom);
  const span = to.getTime() - from.getTime();
  const set = (patch: Record<string, string | null>) => {
    const next = new URLSearchParams(params);
    for (const [k, v] of Object.entries(patch)) if (v == null) next.delete(k); else next.set(k, v);
    setParams(next, { replace: true });
  };

  const plans = useMemo(() => (tree.data?.items ?? []).filter((d) => d.type === 'plan'), [tree.data]);
  const color = (sp: Sprint) => PLAN_COLORS[Math.max(0, plans.findIndex((p) => p.id === sp.planId)) % PLAN_COLORS.length];
  const planName = (id?: string | null) => plans.find((p) => p.id === id)?.title ?? 'No plan';

  // a bar being dragged shows its new dates before they are saved
  const [preview, setPreview] = useState<{ id: string; start: string; end: string } | null>(null);
  const server = new Map((sprints.data ?? []).map((sp) => [sp.id, { start: sp.start ?? '', end: sp.end ?? '' }]));
  const dated = (sprints.data ?? []).filter((sp) => sp.start && sp.end && show.includes(sp.state))
    .map((sp) => (preview?.id === sp.id ? { ...sp, start: preview.start, end: preview.end } : sp));
  const shown = dated.filter((sp) => toDate(sp.start!) < to && toDate(sp.end!).getTime() + DAY > from.getTime());

  const label = view === 'year' ? String(from.getFullYear())
    : view === 'quarter' ? `Q${Math.floor(from.getMonth() / 3) + 1} ${from.getFullYear()}`
      : view === 'month' || view === 'agenda' ? from.toLocaleDateString(undefined, { month: 'long', year: 'numeric' })
        : `${short(from)} – ${short(addDays(to, -1))}, ${addDays(to, -1).getFullYear()}`;
  const step = (n: number) => {
    if (view === 'custom') {
      const days = dayCount(from, to) * n;
      set({ from: iso(addDays(from, days)), to: iso(addDays(to, days - 1)) });
    } else if (view === 'week' || view === '2weeks') set({ at: iso(addDays(from, n * (view === 'week' ? 7 : 14))) });
    else set({ at: iso(new Date(from.getFullYear(), from.getMonth() + n * (view === 'quarter' ? 3 : view === 'year' ? 12 : 1), 1)) });
  };

  const lanes: { name: string; items: Sprint[] }[] = rows === 'one' ? [{ name: 'Sprints', items: shown }]
    : rows === 'status' ? STATES.filter((st) => show.includes(st)).map((st) => ({ name: STATE_LABEL[st], items: shown.filter((sp) => sp.state === st) }))
      : [...new Set(shown.map((sp) => sp.planId ?? ''))].map((id) => ({ name: planName(id), items: shown.filter((sp) => (sp.planId ?? '') === id) }));

  const [saved, setSaved] = useState<Saved[]>(() => readSaved(key));
  const [name, setName] = useState('');
  const persist = (next: Saved[]) => { setSaved(next); localStorage.setItem(savedKey(key), JSON.stringify(next)); };
  const today = new Date(new Date().getFullYear(), new Date().getMonth(), new Date().getDate());

  return (
    <div className={s.page}>
      <div className={s.toolbar}>
        <Button size="sm" aria-label="Earlier" onClick={() => step(-1)}>‹</Button>
        <Button size="sm" aria-label="Later" onClick={() => step(1)}>›</Button>
        <Button size="sm" onClick={() => set({ at: null, ...(view === 'custom' ? { view: 'month' } : {}) })}>Today</Button>
        <h1 className={s.title} aria-live="polite">{label}</h1>
        <div className={s.views} role="group" aria-label="View">
          {VIEWS.map(([v, text]) => (
            <button key={v} type="button" className={s.view} aria-pressed={view === v} onClick={() => set({ view: v })}>{text}</button>
          ))}
        </div>
      </div>

      <div className={s.meta}>
        {saved.length > 0 && <span className={s.muted}>Saved views</span>}
        {saved.map((v) => (
          <span key={v.name} className={s.chip}>
            <button type="button" onClick={() => setParams(new URLSearchParams(v.params), { replace: true })}>{v.name}</button>
            <button type="button" aria-label={`Remove view ${v.name}`} onClick={() => persist(saved.filter((x) => x.name !== v.name))}>×</button>
          </span>
        ))}
        <ul className={s.legend} aria-label="Plans">
          {plans.filter((p) => shown.some((sp) => sp.planId === p.id)).map((p) => (
            <li key={p.id}><span className={s.swatch} style={{ background: PLAN_COLORS[plans.indexOf(p) % PLAN_COLORS.length] }} />{p.title}</li>
          ))}
          <li><span className={s.swatchPlanned} />Planned</li>
        </ul>
      </div>

      {view === 'custom' && (
        <form className={s.custom} aria-label="Custom view" onSubmit={(e) => {
          e.preventDefault();
          const n = name.trim();
          if (!n) return;
          persist([...saved.filter((x) => x.name !== n), { name: n, params: params.toString() }]);
          setName('');
        }}>
          <label>From<input type="date" value={iso(from)} onChange={(e) => e.target.value && set({ from: e.target.value })} /></label>
          <label>To<input type="date" value={iso(addDays(to, -1))} min={iso(from)} onChange={(e) => e.target.value && set({ to: e.target.value })} /></label>
          <label>Columns
            <select value={custom.cols ?? 'auto'} onChange={(e) => set({ cols: e.target.value === 'auto' ? null : e.target.value })}>
              <option value="auto">Auto</option><option value="day">Days</option><option value="week">Weeks</option><option value="month">Months</option>
            </select>
          </label>
          <label>Rows
            <select value={rows} onChange={(e) => set({ rows: e.target.value === 'plan' ? null : e.target.value })}>
              <option value="plan">By plan</option><option value="status">By status</option><option value="one">One row</option>
            </select>
          </label>
          <fieldset>
            <legend>Show</legend>
            {STATES.map((st) => (
              <label key={st}><input type="checkbox" checked={show.includes(st)}
                onChange={() => { const next = show.includes(st) ? show.filter((x) => x !== st) : [...show, st]; set({ show: next.length === STATES.length ? null : next.join(',') }); }} />
                {STATE_LABEL[st]}</label>
            ))}
          </fieldset>
          <label className={s.name}>Name<input value={name} onChange={(e) => setName(e.target.value)} placeholder="Q1 roadmap" /></label>
          <Button size="sm" variant="primary" type="submit" disabled={!name.trim()}>Save view</Button>
        </form>
      )}

      {view === 'agenda'
        ? <Agenda projectKey={key} sprints={shown} from={from} to={to} color={color} planName={planName} label={label} />
        : (
          <div className={s.timeline}>
            <div className={s.grid} role="list" aria-label={`Sprints in ${label}`}>
              <div className={s.cols} aria-hidden="true">
                <span className={s.laneName} />
                <div className={s.colRow}>
                  {columns(from, to, unit).map((c) => {
                    const now = today >= c.at && today < c.end;
                    const weekend = unit === 'day' && (c.at.getDay() === 0 || c.at.getDay() === 6);
                    return (
                      <span key={iso(c.at)} className={s.col} data-now={now || undefined} data-weekend={weekend || undefined}
                        style={{ flexGrow: c.end.getTime() - c.at.getTime() }}>
                        {unit === 'day' ? (dayCount(from, to) <= 14 ? c.at.toLocaleDateString(undefined, { weekday: 'short', day: 'numeric' }) : c.at.getDate())
                          : unit === 'week' ? short(c.at)
                            : c.at.toLocaleDateString(undefined, { month: 'short', ...(c.at.getMonth() === 0 ? { year: 'numeric' } : {}) })}
                      </span>
                    );
                  })}
                </div>
              </div>
              {shown.length === 0 && <p className={s.empty}>No sprint falls in {label}.</p>}
              {lanes.map((lane) => (
                <Lane key={lane.name} name={lane.name} items={lane.items} from={from} span={span} projectKey={key} color={color} planName={planName}
                  preview={setPreview} server={server} />
              ))}
              {today >= from && today < to && (
                <span className={s.today} aria-hidden="true" style={{ left: `calc(var(--lane) + (100% - var(--lane)) * ${(today.getTime() + DAY / 2 - from.getTime()) / span})` }} />
              )}
            </div>
          </div>
        )}
      <p className={s.muted}>Drag the edge of a bar to change its sprint's dates (they are its cycle doc's), or focus an edge and use ← →, then Enter.</p>
    </div>
  );
}

/** One row of bars; overlapping sprints stack. */
function Lane({ name, items, from, span, projectKey, color, planName, preview, server }: {
  name: string; items: Sprint[]; from: Date; span: number; projectKey: string; color: (sp: Sprint) => string; planName: (id?: string | null) => string;
  preview: (p: { id: string; start: string; end: string } | null) => void; server: Map<string, { start: string; end: string }>;
}) {
  const stacks: number[] = [];
  const placed = [...items].sort((a, b) => a.start!.localeCompare(b.start!)).map((sp) => {
    const st = toDate(sp.start!).getTime(), en = toDate(sp.end!).getTime() + DAY;
    let row = stacks.findIndex((end) => end <= st);
    if (row < 0) { row = stacks.length; stacks.push(0); }
    stacks[row] = en;
    return { sp, row };
  });
  const area = useRef<HTMLDivElement>(null);
  return (
    <div className={s.lane} style={{ height: 16 + Math.max(1, stacks.length) * 42 }}>
      <span className={s.laneName}>{name}</span>
      <div className={s.laneArea} ref={area}>
        {placed.map(({ sp, row }) => (
          <Bar key={sp.id} sp={sp} row={row} from={from} span={span} projectKey={projectKey} color={color(sp)} plan={planName(sp.planId)} area={area} preview={preview} orig={server.get(sp.id) ?? { start: sp.start!, end: sp.end! }} />
        ))}
      </div>
    </div>
  );
}

function Bar({ sp, row, from, span, projectKey, color, plan, area, preview, orig }: {
  sp: Sprint; row: number; from: Date; span: number; projectKey: string; color: string; plan: string;
  area: React.RefObject<HTMLDivElement | null>; preview: (p: { id: string; start: string; end: string } | null) => void;
  orig: { start: string; end: string };
}) {
  const update = useUpdateDoc(projectKey);
  const toast = useToast();
  const original = { current: orig };   // the dates the server has; a preview never moves them
  const [drag, setDrag] = useState<{ edge: 'start' | 'end'; x: number; start: string; end: string } | null>(null);
  const a = Math.max(0, (toDate(sp.start!).getTime() - from.getTime()) / span);
  const b = Math.min(1, (toDate(sp.end!).getTime() + DAY - from.getTime()) / span);
  const movable = !!sp.canManage && sp.state !== 'closed';

  const shift = (edge: 'start' | 'end', days: number, base = original.current) => {
    let start = toDate(base.start), end = toDate(base.end);
    if (edge === 'start') start = addDays(start, days); else end = addDays(end, days);
    if (start > end) { if (edge === 'start') start = end; else end = start; }
    return { start: iso(start), end: iso(end) };
  };
  const save = (next: { start: string; end: string }) => {
    preview(null);
    if (next.start === original.current.start && next.end === original.current.end) return;
    preview({ id: sp.id, ...next });
    update.mutate({ id: sp.cycleId, cycle: next }, {
      onSuccess: () => toast(sp.state === 'active' && sp.ratified ? `${sp.title}: ${formatRange(next.start, next.end)}. Its cycle doc is back to Draft.` : `${sp.title}: ${formatRange(next.start, next.end)}`),
      onError: (e) => toast(message(e), 'error'),
      onSettled: () => preview(null),
    });
  };
  const pxPerDay = () => (area.current?.getBoundingClientRect().width ?? 1) / (span / DAY);
  const handle = (edge: 'start' | 'end') => movable && (
    <button type="button" className={s.handle} data-edge={edge}
      aria-label={`${edge === 'start' ? 'Start' : 'End'} of ${sp.title}: ${edge === 'start' ? sp.start : sp.end}. Use left and right arrows, then Enter`}
      onPointerDown={(e) => { e.preventDefault(); e.stopPropagation(); (e.target as HTMLElement).setPointerCapture(e.pointerId); setDrag({ edge, x: e.clientX, ...original.current }); }}
      onPointerMove={(e) => {
        if (!drag) return;
        const next = shift(drag.edge, Math.round((e.clientX - drag.x) / pxPerDay()));
        setDrag({ ...drag, ...next });
        preview({ id: sp.id, ...next });
      }}
      onPointerUp={() => { if (drag) { save({ start: drag.start, end: drag.end }); setDrag(null); } }}
      onPointerCancel={() => { setDrag(null); preview(null); }}
      onKeyDown={(e) => {
        const cur = { start: sp.start!, end: sp.end! };
        if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
          e.preventDefault();
          preview({ id: sp.id, ...shift(edge, e.key === 'ArrowLeft' ? -1 : 1, cur) });
        }
        if (e.key === 'Enter') { e.preventDefault(); save(cur); }
        if (e.key === 'Escape') { e.preventDefault(); preview(null); }
      }}
      onClick={(e) => { e.preventDefault(); e.stopPropagation(); }} />
  );
  return (
    <div className={s.item} role="listitem" aria-label={`${sp.title}, ${plan}, ${sp.state}`}
      style={{ left: `${a * 100}%`, width: `${Math.max(1.5, (b - a) * 100)}%`, top: 8 + row * 42, '--plan': color } as React.CSSProperties}>
      <Link to={`/${projectKey}/task/-/sprint/${sp.id}`} className={s.bar} data-state={sp.state} data-dragging={drag ? true : undefined}
        title={`${sp.title} · ${formatRange(sp.start, sp.end)} · ${plan}`}>
        <SprintState state={sp.state} /> <span className={s.barName}>{sp.title}</span>
        <span className={s.barDates}>{formatRange(sp.start, sp.end)}</span>
      </Link>
      {handle('start')}
      {handle('end')}
    </div>
  );
}

/** Each sprint's start (its Kickoff) and end (its Review), in date order. */
function Agenda({ projectKey, sprints, from, to, color, planName, label }: {
  projectKey: string; sprints: Sprint[]; from: Date; to: Date; color: (sp: Sprint) => string; planName: (id?: string | null) => string; label: string;
}) {
  const rows = sprints.flatMap((sp) => [
    { at: toDate(sp.start!), sp, what: 'starts · Kickoff' },
    { at: toDate(sp.end!), sp, what: 'ends · Review' },
  ]).filter((r) => r.at >= from && r.at < to).sort((a, b) => a.at.getTime() - b.at.getTime());
  return (
    <ul className={s.agenda} aria-label={`Agenda for ${label}`}>
      {rows.length === 0 && <li className={s.muted}>No sprint starts or ends in {label}.</li>}
      {rows.map((r) => (
        <li key={`${r.sp.id}-${r.what}`}>
          <time dateTime={iso(r.at)}>{r.at.toLocaleDateString(undefined, { weekday: 'short', month: 'short', day: 'numeric' })}</time>
          <span className={s.swatch} style={{ background: color(r.sp) }} />
          <Link to={`/${projectKey}/task/-/sprint/${r.sp.id}`}>{r.sp.title}</Link> <span>{r.what}</span>
          <span className={s.muted}>{planName(r.sp.planId)} · <SprintState state={r.sp.state} /></span>
        </li>
      ))}
    </ul>
  );
}
