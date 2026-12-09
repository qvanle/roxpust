import { Outlet, useParams } from 'react-router';
import { Sidebar } from './Sidebar';
import s from './Wiki.module.css';

/** /<key>/wiki/*: the doc tree beside the open doc (FR-2.1). */
export function WikiLayout() {
  const { key = '' } = useParams();
  return (
    <div className={s.wiki}>
      <Sidebar projectKey={key} />
      <div className={s.main}>
        <Outlet />
      </div>
    </div>
  );
}

/** /<key>/wiki with no doc open. */
export function WikiHome() {
  return (
    <section className={s.doc} aria-labelledby="wiki-h">
      <h1 id="wiki-h" className={s.title}>Wiki</h1>
      <p className={s.muted}>Pick a doc in the tree, or create one under Chain or Free area.</p>
    </section>
  );
}
