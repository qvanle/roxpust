import { useEffect, useMemo, useRef, useState } from 'react';
import { Link, useLocation } from 'react-router';
import { message } from '../../api/call';
import { Menu } from '../../components/Menu';
import { useToast } from '../../components/Toast';
import { childType, saveExpanded, useDocTree, useMoveDoc, useRecentDocs } from './api';
import { MoveDialog, NewDocDialog, type NewDocPlace } from './DocDialogs';
import { ImportDialog } from './ImportDialog';
import { afterIdBefore, buildForest, filterForest, isWithin, type Forest, type TreeNode } from './tree';
import s from './Wiki.module.css';

type Zone = 'before' | 'after' | 'into';
type Drop = { target: string; zone: Zone } | { root: 'chain' | 'free' };

/** The current doc's slug or id from /<key>/wiki/<ref>. */
function useCurrentRef(projectKey: string): string | undefined {
  const { pathname } = useLocation();
  const rest = pathname.split(`/${projectKey}/wiki/`)[1];
  return rest ? decodeURIComponent(rest.split('/')[0]) : undefined;
}

/**
 * The doc tree (FR-2.1): two roots, a title filter that keeps ancestors open, per-user expanded nodes, Recent,
 * drag to move or reorder, and a Move to… menu for the keyboard. The server's guard decides every move.
 */
export function Sidebar({ projectKey }: { projectKey: string }) {
  const tree = useDocTree(projectKey);
  const forest = useMemo(() => buildForest(tree.data?.items ?? []), [tree.data]);
  const [filter, setFilter] = useState('');
  const [showRecent, setShowRecent] = useState(false);
  const recent = useRecentDocs(projectKey, showRecent);
  const [expanded, setExpanded] = useState<Set<string> | null>(null);
  const saveTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const [drop, setDrop] = useState<Drop | null>(null);
  const dragging = useRef<string | null>(null);
  const [moving, setMoving] = useState<TreeNode | null>(null);
  const [creating, setCreating] = useState<NewDocPlace | null>(null);
  const [importing, setImporting] = useState<{ parentId?: string; root?: 'chain' | 'free'; label: string } | null>(null);
  const move = useMoveDoc(projectKey);
  const toast = useToast();
  const current = useCurrentRef(projectKey);

  // the saved open nodes arrive with the tree, once (FR-2.1.7)
  useEffect(() => {
    if (tree.data && expanded === null) setExpanded(new Set(tree.data.expanded));
  }, [tree.data, expanded]);

  const filtered = useMemo(() => filterForest(forest, filter), [forest, filter]);
  const open = (id: string) => (filtered ? filtered.open.has(id) : expanded?.has(id) ?? false);
  const visible = (id: string) => !filtered || filtered.show.has(id);

  const toggle = (id: string) => {
    setExpanded((prev) => {
      const next = new Set(prev ?? []);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      clearTimeout(saveTimer.current);
      saveTimer.current = setTimeout(() => void saveExpanded(projectKey, [...next]), 400);
      return next;
    });
  };

  const doMove = (id: string, to: Drop) => {
    const node = forest.byId.get(id);
    if (!node) return;
    let body: { parentId?: string; root?: 'chain' | 'free'; afterId?: string };
    if ('root' in to) {
      body = { root: to.root };
    } else {
      const target = forest.byId.get(to.target);
      if (!target || isWithin(forest, target.id, id)) return;
      if (to.zone === 'into') body = { parentId: target.id, afterId: lastChild(target, id) };
      else if (to.zone === 'after') body = { ...place(target), afterId: target.id };
      else body = { ...place(target), afterId: afterIdBefore(forest, target, id) };
    }
    move.mutate({ id, ...body }, { onError: (e) => toast(message(e), 'error') });
  };

  const rowProps = (n: TreeNode) => ({
    draggable: !filtered && n.type !== 'subdoc',
    onDragStart: (e: React.DragEvent) => { dragging.current = n.id; e.dataTransfer.effectAllowed = 'move'; e.dataTransfer.setData('text/plain', n.id); },
    onDragEnd: () => { dragging.current = null; setDrop(null); },
    onDragOver: (e: React.DragEvent) => {
      if (!dragging.current || dragging.current === n.id) return;
      e.preventDefault();
      const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
      const y = e.clientY - r.top;
      const zone: Zone = y < r.height * 0.25 ? 'before' : y > r.height * 0.75 ? 'after' : 'into';
      setDrop({ target: n.id, zone });
    },
    onDragLeave: () => setDrop(null),
    onDrop: (e: React.DragEvent) => {
      e.preventDefault();
      const id = dragging.current;
      if (id && drop && !('root' in drop)) doMove(id, drop);
      setDrop(null);
    },
  });

  const rootProps = (root: 'chain' | 'free') => ({
    onDragOver: (e: React.DragEvent) => { if (dragging.current) { e.preventDefault(); setDrop({ root }); } },
    onDragLeave: () => setDrop(null),
    onDrop: (e: React.DragEvent) => {
      e.preventDefault();
      if (dragging.current) doMove(dragging.current, { root });
      setDrop(null);
    },
  });

  const branch = (nodes: TreeNode[], level: number) => (
    nodes.filter((n) => visible(n.id)).map((n) => {
      const hasKids = n.children.some((c) => visible(c.id));
      const isOpen = open(n.id);
      const zone = drop && !('root' in drop) && drop.target === n.id ? drop.zone : null;
      const cls = [s.row, current === n.slug || current === n.id ? s.on : '', zone === 'before' ? s.dropBefore : '',
        zone === 'after' ? s.dropAfter : '', zone === 'into' ? s.dropInto : ''].join(' ');
      const kind = childType(n);
      return (
        <li key={n.id} role="treeitem" aria-level={level} aria-expanded={hasKids ? isOpen : undefined} aria-selected={current === n.slug}>
          <div className={cls} {...rowProps(n)} data-doc={n.title}>
            {hasKids
              ? <button type="button" className={s.twisty} onClick={() => toggle(n.id)} aria-label={`${isOpen ? 'Collapse' : 'Expand'} ${n.title}`}><svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true" className={isOpen ? s.twistyOpen : undefined}><path d="M6 3.5 10.5 8 6 12.5" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" /></svg></button>
              : <span className={s.twistyGap} />}
            <Link className={s.link} to={`/${projectKey}/wiki/${n.slug}`} title={n.title}>{n.title}</Link>
            <span className={s.rowMenu}>
              <Menu label={`Actions for ${n.title}`} trigger="⋯" items={[
                ...(kind ? [{ label: 'New doc here', onSelect: () => setCreating({ parent: n }) }] : []),
                ...(n.type !== 'subdoc' && n.state !== 'archived' ? [{ label: 'Import Markdown…', onSelect: () => setImporting({ parentId: n.id, label: n.title }) }] : []),
                ...(n.type !== 'subdoc' ? [{ label: 'Move to…', onSelect: () => setMoving(n) }] : []),
              ]} />
            </span>
          </div>
          {hasKids && isOpen && <ul role="group" className={s.kids}>{branch(n.children, level + 1)}</ul>}
        </li>
      );
    })
  );

  return (
    <nav className={s.side} aria-label="Wiki">
      <input className={s.filter} type="search" placeholder="Filter by title" aria-label="Filter docs by title"
        value={filter} onChange={(e) => setFilter(e.target.value)} />
      <div className={s.sideActions}>
        <button type="button" className={s.sideBtn} aria-pressed={showRecent} onClick={() => setShowRecent((r) => !r)}>Recent</button>
        <Link className={s.sideBtn} to={`/${projectKey}/wiki/-/archive`} style={{ display: 'grid', placeItems: 'center' }}>Archive</Link>
        <Link className={s.sideBtn} to={`/${projectKey}/wiki/-/trash`} style={{ display: 'grid', placeItems: 'center' }}>Trash</Link>
      </div>
      {showRecent && (
        <section aria-label="Recent docs" className={s.recent}>
          {recent.data?.length === 0 && <p className={s.empty}>No docs opened yet</p>}
          {recent.data?.map((d) => <Link key={d.id} to={`/${projectKey}/wiki/${d.slug}`}>{d.title}</Link>)}
        </section>
      )}
      {tree.error && <p role="alert" className={s.empty}>{message(tree.error)}</p>}
      {(['chain', 'free'] as const).map((root) => {
        const nodes = root === 'chain' ? forest.chain : forest.free;
        const label = root === 'chain' ? 'Chain' : 'Free area';
        return (
          <section key={root} className={s.root} aria-label={label}>
            <div className={`${s.rootHead} ${drop && 'root' in drop && drop.root === root ? s.dropInto : ''}`} {...rootProps(root)}>
              <span className={s.grow}>{label}</span>
              <Menu label={`Actions for ${label}`} trigger="+" items={[
                { label: 'New doc here', onSelect: () => setCreating({ root }) },
                { label: 'Import Markdown…', onSelect: () => setImporting({ root, label }) },
              ]} />
            </div>
            {nodes.length === 0 && <p className={s.empty}>{tree.isPending ? 'Loading…' : 'No docs yet'}</p>}
            <ul role="tree" aria-label={label} className={s.tree}>{branch(nodes, 1)}</ul>
          </section>
        );
      })}
      {moving && <MoveDialog projectKey={projectKey} forest={forest} node={moving} onClose={() => setMoving(null)} />}
      {creating && <NewDocDialog projectKey={projectKey} place={creating} onClose={() => setCreating(null)} />}
      {importing && <ImportDialog projectKey={projectKey} place={importing} placeLabel={importing.label} onClose={() => setImporting(null)} />}
    </nav>
  );
}

function place(n: TreeNode): { parentId?: string; root?: 'chain' | 'free' } {
  return n.parentId ? { parentId: n.parentId } : { root: n.area };
}

function lastChild(n: TreeNode, except: string): string | undefined {
  const kids = n.children.filter((c) => c.id !== except);
  return kids.length ? kids[kids.length - 1].id : undefined;
}

export type { Forest };
