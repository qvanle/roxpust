import { describe, expect, it } from 'vitest';
import type { DocNode } from './api';
import { afterIdBefore, buildForest, filterForest, isWithin } from './tree';

const n = (id: string, title: string, sortKey: string, parentId?: string, area: 'chain' | 'free' = 'chain', type: DocNode['type'] = 'free'): DocNode =>
  ({ id, title, sortKey, parentId, area, type, slug: id, state: 'active', version: 0 });

const nodes: DocNode[] = [
  n('p', 'Reliability', 'V', undefined, 'chain', 'pillar'),
  n('s', 'Self-serve ops', 'V', 'p', 'chain', 'strategy'),
  n('c14', 'Cycle 14', 'V', 's', 'chain', 'cycle'),
  n('scope', 'Scope', 'W', 'c14', 'chain', 'subdoc'),
  n('brief', 'Brief', 'V', 'c14', 'chain', 'subdoc'),
  n('notes', 'Notes', 'b', undefined, 'free'),
  n('meet', 'Meeting 1', 'V', 'notes', 'free'),
  n('a', 'A', 'Z', undefined, 'free'),
];

describe('wiki tree', () => {
  it('builds two roots with siblings in byte order (FR-2.1.1, FR-2.1.6)', () => {
    const f = buildForest(nodes);
    expect(f.chain.map((x) => x.id)).toEqual(['p']);
    // "Z" sorts before "b" as bytes, as the server's collate "C" does
    expect(f.free.map((x) => x.id)).toEqual(['a', 'notes']);
    expect(f.byId.get('c14')!.children.map((x) => x.id)).toEqual(['brief', 'scope']);
  });

  it('filters by title and opens the ancestors of every match (FR-2.1.4)', () => {
    const f = buildForest(nodes);
    const r = filterForest(f, 'scope')!;
    expect([...r.show].sort()).toEqual(['c14', 'p', 's', 'scope']);
    expect([...r.open].sort()).toEqual(['c14', 'p', 's']);
    expect(filterForest(f, '  ')).toBeNull();
  });

  it('places a dropped doc before a target and never inside itself', () => {
    const f = buildForest(nodes);
    expect(afterIdBefore(f, f.byId.get('notes')!, 'meet')).toBe('a');
    expect(afterIdBefore(f, f.byId.get('a')!, 'meet')).toBeUndefined();
    expect(isWithin(f, 'scope', 'p')).toBe(true);
    expect(isWithin(f, 'notes', 'p')).toBe(false);
  });
});
