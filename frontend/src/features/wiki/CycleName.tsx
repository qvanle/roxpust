import f from '../../components/Form.module.css';

/** 2026-12-14 becomes 261214; empty when there is no date. */
export function yymmdd(iso: string): string {
  const [y, m, d] = iso.split('-');
  return y && m && d ? `${y.slice(2)}${m}${d}` : '';
}

/** A cycle's name is its date as YYMMDD, a dash and the slug. The server adds "Cycle N:" to make the title. */
export function cycleName(date: string, slug: string): string {
  const s = slug.trim();
  return date && s ? `${yymmdd(date)}-${s}` : '';
}

/** The date is picked on a calendar; the slug is typed. Both are needed for a name. */
export function CycleNameFields({ idPrefix, date, slug, onDate, onSlug }: {
  idPrefix: string;
  date: string;
  slug: string;
  onDate: (v: string) => void;
  onSlug: (v: string) => void;
}) {
  const name = cycleName(date, slug);
  return (
    <>
      <div className={f.field}>
        <label className={f.label} htmlFor={`${idPrefix}-date`}>Date</label>
        <input id={`${idPrefix}-date`} type="date" className={f.input} value={date} onChange={(e) => onDate(e.target.value)} />
      </div>
      <div className={f.field} style={{ marginTop: 12 }}>
        <label className={f.label} htmlFor={`${idPrefix}-slug`}>Slug</label>
        <input id={`${idPrefix}-slug`} className={f.input} value={slug} placeholder="runbooks" autoComplete="off" onChange={(e) => onSlug(e.target.value)} />
        <span className={f.hint}>{name ? `Name: ${name}. The title is built from it.` : 'Pick the date and type the slug; the name and title follow.'}</span>
      </div>
    </>
  );
}
