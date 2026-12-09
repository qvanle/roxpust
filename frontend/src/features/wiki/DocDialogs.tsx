import { useMemo, useState } from 'react';
import { useNavigate } from 'react-router';
import { message } from '../../api/call';
import { Button } from '../../components/Button';
import { Dialog } from '../../components/Dialog';
import f from '../../components/Form.module.css';
import { childType, TYPE_LABEL, useCreateDoc, useMoveDoc, type DocNode } from './api';
import { isWithin, type Forest, type TreeNode } from './tree';
import { CycleNameFields, cycleName } from './CycleName';
import s from './Wiki.module.css';

export type NewDocPlace = { parent?: Pick<DocNode, 'id' | 'type' | 'title'>; root?: 'chain' | 'free' };

/**
 * New doc (FR-2.2.1): the parent decides the type, so none is asked; the doc starts from that type's template. A plan
 * gets its number from the server and an optional name; a cycle needs its YYMMDD-slug. The guard's refusal shows here.
 */
export function NewDocDialog({ projectKey, place, onClose }: { projectKey: string; place: NewDocPlace; onClose: () => void }) {
  const type = place.parent ? childType(place.parent as DocNode) : childType({ type: place.root === 'chain' ? 'root-chain' : 'root-free' });
  const [title, setTitle] = useState('');
  const [date, setDate] = useState('');
  const [slug, setSlug] = useState('');
  const [error, setError] = useState<string | null>(null);
  const create = useCreateDoc(projectKey);
  const navigate = useNavigate();
  const where = place.parent ? place.parent.title : place.root === 'chain' ? 'Chain' : 'Free area';
  const label = type === 'plan' ? 'Name (optional)' : 'Title';
  const hint = type === 'plan' ? 'The server numbers it: "Plan N", then your name if you give one.' : undefined;
  // a cycle's title comes from its date and slug; the server adds "Cycle N:"
  const name = type === 'cycle' ? cycleName(date, slug) : title.trim();

  const submit = () => {
    setError(null);
    create.mutate({ parentId: place.parent?.id, root: place.parent ? undefined : place.root, title: name }, {
      onSuccess: (d) => { onClose(); navigate(`/${projectKey}/wiki/${d.slug}`); },
      onError: (e) => setError(message(e)),
    });
  };

  return (
    <Dialog open title={`New doc in ${where}`} onClose={onClose} footer={<>
      <Button onClick={onClose}>Cancel</Button>
      <Button variant="primary" type="submit" form="new-doc" disabled={create.isPending || !type || (type !== 'plan' && !name)}>Create</Button>
    </>}>
      <form id="new-doc" onSubmit={(e) => { e.preventDefault(); submit(); }} noValidate>
        {type ? <p className={s.muted}>Type: <strong>{TYPE_LABEL[type]}</strong></p>
          : <p role="alert" className={f.error}>Cycle sub-docs come with their cycle; add a daily with New daily.</p>}
        {type === 'cycle'
          ? <div style={{ marginTop: 12 }}><CycleNameFields idPrefix="nd" date={date} slug={slug} onDate={setDate} onSlug={setSlug} /></div>
          : (
            <div className={f.field} style={{ marginTop: 12 }}>
              <label className={f.label} htmlFor="nd-title">{label}</label>
              <input id="nd-title" className={f.input} value={title} onChange={(e) => setTitle(e.target.value)} autoComplete="off" />
              {hint && <span className={f.hint}>{hint}</span>}
            </div>
          )}
        {error && <p role="alert" className={f.error} style={{ marginTop: 12 }}>{error}</p>}
      </form>
    </Dialog>
  );
}

type Target = { key: string; label: string; depth: number; parentId?: string; root?: 'chain' | 'free'; afterId?: string };

/** Move to… (FR-2.1.5): the keyboard way to move a doc. It goes last under the chosen place; the guard may refuse. */
export function MoveDialog({ projectKey, forest, node, onClose }: { projectKey: string; forest: Forest; node: TreeNode; onClose: () => void }) {
  const [chosen, setChosen] = useState<Target | null>(null);
  const [error, setError] = useState<string | null>(null);
  const move = useMoveDoc(projectKey);

  const targets = useMemo(() => {
    const out: Target[] = [];
    const walk = (nodes: TreeNode[], depth: number) => nodes.forEach((n) => {
      if (isWithin(forest, n.id, node.id)) return;
      const kids = n.children.filter((c) => c.id !== node.id);
      out.push({ key: n.id, label: n.title, depth, parentId: n.id, afterId: kids.length ? kids[kids.length - 1].id : undefined });
      walk(n.children, depth + 1);
    });
    const last = (list: TreeNode[]) => list.filter((c) => c.id !== node.id).at(-1)?.id;
    out.push({ key: 'root-chain', label: 'Chain (top level)', depth: 0, root: 'chain', afterId: last(forest.chain) });
    walk(forest.chain, 1);
    out.push({ key: 'root-free', label: 'Free area (top level)', depth: 0, root: 'free', afterId: last(forest.free) });
    walk(forest.free, 1);
    return out;
  }, [forest, node.id]);

  const submit = () => {
    if (!chosen) return;
    setError(null);
    move.mutate({ id: node.id, parentId: chosen.parentId, root: chosen.root, afterId: chosen.afterId }, {
      onSuccess: onClose,
      onError: (e) => setError(message(e)),
    });
  };

  return (
    <Dialog open title={`Move “${node.title}”`} onClose={onClose} footer={<>
      <Button onClick={onClose}>Cancel</Button>
      <Button variant="primary" onClick={submit} disabled={!chosen || move.isPending}>Move</Button>
    </>}>
      <p className={s.muted} id="move-help">Choose where it goes; it is placed last there, with its children.</p>
      <ul className={s.pickList} aria-describedby="move-help" aria-label="Places">
        {targets.map((t) => (
          <li key={t.key}>
            <button type="button" className={s.pick} aria-pressed={chosen?.key === t.key} style={{ paddingLeft: 10 + t.depth * 16 }}
              onClick={() => { setChosen(t); setError(null); }}>{t.label}</button>
          </li>
        ))}
      </ul>
      {error && <p role="alert" className={f.error} style={{ marginTop: 12 }}>{error}</p>}
    </Dialog>
  );
}
