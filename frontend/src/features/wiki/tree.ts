import type { DocNode } from './api';

export type TreeNode = DocNode & { children: TreeNode[] };
export type Forest = { chain: TreeNode[]; free: TreeNode[]; byId: Map<string, TreeNode> };

/** Flat nodes to two ordered trees, Chain and Free area (FR-2.1.1). Siblings sort by key as bytes (FR-2.1.6). */
export function buildForest(nodes: DocNode[]): Forest {
  const byId = new Map<string, TreeNode>();
  nodes.forEach((n) => byId.set(n.id, { ...n, children: [] }));
  const chain: TreeNode[] = [];
  const free: TreeNode[] = [];
  byId.forEach((n) => {
    const parent = n.parentId ? byId.get(n.parentId) : undefined;
    if (parent) parent.children.push(n);
    else if (!n.parentId) (n.area === 'chain' ? chain : free).push(n);
  });
  const order = (a: TreeNode, b: TreeNode) => (a.sortKey < b.sortKey ? -1 : a.sortKey > b.sortKey ? 1 : a.id < b.id ? -1 : 1);
  const sortAll = (list: TreeNode[]) => {
    list.sort(order);
    list.forEach((n) => sortAll(n.children));
  };
  sortAll(chain);
  sortAll(free);
  return { chain, free, byId };
}

/**
 * The title filter (FR-2.1.4): the ids to show — matches and their ancestors — and the ids to open so every match
 * is visible. Null when there is no filter.
 */
export function filterForest(f: Forest, text: string): { show: Set<string>; open: Set<string> } | null {
  const q = text.trim().toLocaleLowerCase();
  if (!q) return null;
  const show = new Set<string>();
  const open = new Set<string>();
  f.byId.forEach((n) => {
    if (!n.title.toLocaleLowerCase().includes(q)) return;
    show.add(n.id);
    let p = n.parentId ? f.byId.get(n.parentId) : undefined;
    while (p) {
      show.add(p.id);
      open.add(p.id);
      p = p.parentId ? f.byId.get(p.parentId) : undefined;
    }
  });
  return { show, open };
}

/** Whether `id` is `of` or under it: a doc never moves into its own subtree. */
export function isWithin(f: Forest, id: string, of: string): boolean {
  let n = f.byId.get(id);
  while (n) {
    if (n.id === of) return true;
    n = n.parentId ? f.byId.get(n.parentId) : undefined;
  }
  return false;
}

/** Siblings of a node at a place, in order. */
export function siblingsAt(f: Forest, parentId: string | undefined, area: 'chain' | 'free'): TreeNode[] {
  if (parentId) return f.byId.get(parentId)?.children ?? [];
  return area === 'chain' ? f.chain : f.free;
}

/** The afterId that places a doc just before `target` among its siblings (none means first). */
export function afterIdBefore(f: Forest, target: TreeNode, moving: string): string | undefined {
  const sibs = siblingsAt(f, target.parentId, target.area).filter((s) => s.id !== moving);
  const i = sibs.findIndex((s) => s.id === target.id);
  return i > 0 ? sibs[i - 1].id : undefined;
}
