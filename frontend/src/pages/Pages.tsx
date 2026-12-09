import { Link, useParams } from 'react-router';
import { Pill } from '../components/Pill';
import s from './Pages.module.css';

/** Agent and Plugin are visible but not built yet (FR-1.4.11). */
export function InDevelopment({ tab }: { tab: string }) {
  return (
    <section className={s.page} aria-labelledby="h">
      <h1 id="h" className={s.title}>{tab}</h1>
      <p><Pill tone="amber">In development</Pill></p>
      <p className={s.muted}>This tab is planned for a later release. Nothing here can change your data.</p>
    </section>
  );
}

export function Placeholder({ tab, milestone }: { tab: string; milestone: string }) {
  const { key } = useParams();
  return (
    <section className={s.page} aria-labelledby="h">
      <h1 id="h" className={s.title}>{tab}</h1>
      <p className={s.muted}>The {tab.toLowerCase()} for <strong>{key}</strong> arrives in {milestone}.</p>
    </section>
  );
}

export function NotFound() {
  const { key } = useParams();
  return (
    <section className={s.page} aria-labelledby="h">
      <h1 id="h" className={s.title}>Not found</h1>
      <p className={s.muted}>There is no page here. <Link to={key ? `/${key}/wiki` : '/'}>Go to the project home</Link></p>
    </section>
  );
}
