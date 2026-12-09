// The per-block Yjs binding (TD-4 "The hardest part is the editor binding"). One ProseMirror doc shows the blocks;
// each text block's content lives in its own Y.Doc. After every local transaction the old and new docs are compared
// block by block: new, gone, moved, retyped and split or joined blocks become protocol messages, and changed text
// becomes a Yjs diff of that block. Others' text arrives as Yjs updates and is applied as ProseMirror steps, so the
// cursor maps through it and undo (ProseMirror's own history) only ever covers this user's changes (FR-2.3.9).
import type { Editor } from '@tiptap/core';
import type { Node as PMNode, Schema } from '@tiptap/pm/model';
import { Plugin, PluginKey, type Transaction } from '@tiptap/pm/state';
import * as Y from 'yjs';
import { diffDelta, isTextBlock, lis, marksFor, nodeFor, pmName, textOf, uuidv7, viewOf, type BlockView, type Delta, type YOp } from './model';
import { LOCAL, REMOTE, SERVER, b64, unb64, type Effect, type Meta, type Reply, type SyncClient } from './sync';

export const REMOTE_META = 'rox-remote';

/** Gives every top-level node a unique block id: a node copied by a split or a paste gets a fresh UUID v7 (F2). */
export const blockIds = new Plugin({
  key: new PluginKey('rox-block-ids'),
  appendTransaction: (trs, _old, state) => {
    if (!trs.some((t) => t.docChanged)) return null;
    const seen = new Set<string>();
    let tr: Transaction | null = null;
    state.doc.forEach((node, pos) => {
      const id = node.attrs.id as string | null;
      if (id && !seen.has(id)) { seen.add(id); return; }
      const fresh = uuidv7();
      seen.add(fresh);
      tr = (tr ?? state.tr).setNodeMarkup(pos, undefined, { ...node.attrs, id: fresh });
    });
    if (tr) (tr as Transaction).setMeta('addToHistory', trs.every((t) => t.getMeta('addToHistory') !== false));
    return tr;
  },
});

type Hooks = {
  /** Text typed into a block someone deleted: offer Restore (TD-4). */
  gone?: (id: string, by: string | null) => void;
  /** A message was refused and the view was put back to the server's. */
  rejected?: (code: string) => void;
};

export class Binding {
  /** Blocks whose text waits for a split or join ack (F4): local typing is reconciled on ack, others' text is held. */
  private readonly frozen = new Set<string>();
  private readonly held = new Map<string, Uint8Array[]>();
  /** The version each block will have once the messages already sent are applied: so pipelined messages agree. */
  private readonly predicted = new Map<string, number>();
  /** The sort key each block was last placed by. */
  private readonly keys = new Map<string, string>();
  private readonly observed = new Set<string>();
  private loaded = false;
  /** The first paragraph of an empty body, not on the server until the first edit. */
  private phantom: string | null = null;

  constructor(private readonly editor: Editor, private readonly client: SyncClient, private readonly hooks: Hooks = {}) {
    Object.assign(client.on, {
      doc: (id: string, d: Y.Doc) => this.observe(id, d),
      text: (id: string, u: Uint8Array) => this.holdIfFrozen(id, u),
      snapshot: (metas: Meta[], gone: { id: string }[], first: boolean) => (first || !this.loaded ? this.load() : this.resynced(metas, gone)),
      op: (e: Effect) => this.remoteOp(e),
      gone: (id: string, by: string | null, mergedInto: string | null) => { if (!mergedInto) hooks.gone?.(id, by); },
    });
    for (const [id, d] of client.docs) this.observe(id, d);
    // restored from IndexedDB: show it now, before the server answers (offline, TD-4)
    if (client.metas.size) this.load();
  }

  private get schema(): Schema {
    return this.editor.schema;
  }

  // ---- loading

  /** The first snapshot: the whole body, in sort-key order. An empty body gets its first paragraph as a normal insert. */
  private load() {
    const metas = [...this.client.metas.values()].filter((m) => !m.deleted).sort(byKey);
    const nodes = metas.map((m) => this.nodeOf(m));
    for (const m of metas) this.keys.set(m.id, m.sortKey);
    const tr = this.editor.state.tr.replaceWith(0, this.editor.state.doc.content.size,
      nodes.length ? nodes : [this.schema.nodes.paragraph.create({ id: null, data: {} })]);
    this.remote(tr);
    this.loaded = true;
    // an empty body shows one paragraph, which stays local until someone edits: opening a doc never changes it
    this.phantom = nodes.length ? null : String(this.editor.state.doc.firstChild?.attrs.id ?? '');
  }

  private nodeOf(m: Meta): PMNode {
    const delta = isTextBlock(m.type) ? (this.client.doc(m.id).getText('t').toDelta() as Delta) : [];
    return nodeFor(this.schema, m.type, m.id, m.attrs ?? {}, delta);
  }

  private remote(tr: Transaction) {
    tr.setMeta(REMOTE_META, true).setMeta('addToHistory', false);
    this.editor.view.dispatch(tr);
  }

  // ---- local changes

  /** Called with the doc before and after each local transaction. */
  local(before: PMNode, after: PMNode) {
    if (!this.loaded || !this.client.canEdit) return;
    const phantom = this.phantom;
    this.phantom = null;
    const A = views(before).filter((b) => b.id !== phantom);
    const B = views(after);
    const aIdx = new Map(A.map((b, i) => [b.id, i]));
    const bIdx = new Map(B.map((b, i) => [b.id, i]));
    const handled = new Set<string>();

    // Enter in the middle of a block: the block before keeps a prefix, the new one has the rest (TD-4 split)
    B.forEach((b, i) => {
      if (aIdx.has(b.id) || i === 0) return;
      const p = B[i - 1];
      if (!aIdx.has(p.id) || handled.has(p.id) || this.frozen.has(p.id)) return;
      const old = A[aIdx.get(p.id)!];
      if (!isTextBlock(old.type) || !isTextBlock(b.type) || !b.delta.length) return;
      if (textOf(old.delta) !== textOf(p.delta) + textOf(b.delta)) return;
      handled.add(p.id).add(b.id);
      this.split(p.id, textLength(p.delta), b);
    });
    // Backspace at the start of a block with text: its text joins the block before (TD-4 join)
    A.forEach((a, j) => {
      if (bIdx.has(a.id) || j === 0 || !a.delta.length) return;
      const prev = A[j - 1];
      if (!bIdx.has(prev.id) || handled.has(prev.id) || this.frozen.has(prev.id) || this.frozen.has(a.id)) return;
      const now = B[bIdx.get(prev.id)!];
      if (!isTextBlock(prev.type) || textOf(now.delta) !== textOf(prev.delta) + textOf(a.delta)) return;
      handled.add(prev.id).add(a.id);
      this.join(a.id, prev.id);
    });

    // text first, so the server decides structure on the latest text (F10)
    for (const b of B) {
      if (!aIdx.has(b.id) || handled.has(b.id) || this.frozen.has(b.id) || !isTextBlock(b.type)) continue;
      this.pushText(b.id, b.delta);
    }
    for (const a of A) {
      if (bIdx.has(a.id) || handled.has(a.id)) continue;
      this.send({ type: 'delete', id: a.id, version: this.ver(a.id), sv: this.client.sv(a.id) }, [a.id]);
    }
    const surviving = B.filter((b) => aIdx.has(b.id));
    const keep = lis(surviving.map((b) => aIdx.get(b.id)!));
    let prev: string | null = null;
    let k = 0;
    for (const b of B) {
      if (!aIdx.has(b.id)) {
        if (!handled.has(b.id)) this.insert(b, prev);
      } else {
        if (!keep.has(k) && !handled.has(b.id)) this.send({ type: 'move', id: b.id, version: this.ver(b.id), parentId: null, afterId: prev }, [b.id]);
        k++;
        const old = A[aIdx.get(b.id)!];
        const patch = attrsPatch(old, b);
        if (patch && !handled.has(b.id)) this.send({ type: 'attrs', id: b.id, version: this.ver(b.id), patch }, [b.id]);
      }
      prev = b.id;
    }
  }

  /** The block's Y.Text made equal to what the editor shows: a small diff, sent as one update. */
  private pushText(id: string, delta: Delta) {
    const doc = this.client.doc(id);
    const ops = diffDelta(doc.getText('t').toDelta() as Delta, delta);
    if (ops.length) doc.transact(() => doc.getText('t').applyDelta(ops), LOCAL);
  }

  private insert(b: BlockView, afterId: string | null) {
    let text: string | undefined;
    if (isTextBlock(b.type) && b.delta.length) {
      const doc = this.client.doc(b.id);
      doc.transact(() => doc.getText('t').applyDelta(diffDelta([], b.delta)), 'init');
      text = b64(Y.encodeStateAsUpdate(doc));
    } else if (isTextBlock(b.type)) {
      this.client.doc(b.id);
    }
    this.predicted.set(b.id, 0);
    this.send({ type: 'insert', id: b.id, parentId: null, afterId, blockType: b.type, attrs: b.attrs, text }, []);
  }

  private split(id: string, at: number, b: BlockView) {
    const doc = this.client.doc(id);
    const rel = b64(Y.encodeRelativePosition(Y.createRelativePositionFromTypeIndex(doc.getText('t'), at)));
    this.frozen.add(id).add(b.id);
    const msg = { type: 'split' as const, id, version: this.ver(id), at, newId: b.id, newType: b.type, newAttrs: b.attrs };
    const go = (version: number) => this.client.send({ ...msg, at: rel, version }).then((r) => this.afterSplit(r, id, b.id, go));
    this.bump(id);
    void go(msg.version);
  }

  private afterSplit(r: Reply, id: string, newId: string, retry: (v: number) => Promise<void>): void {
    if (r.type === 'reject' && r.code === 'version.conflict' && r.current[0] && !r.current[0].deleted) {
      // a split stays valid with the current version: re-send it without asking (F9)
      this.predicted.set(id, r.current[0].version + 1);
      void retry(r.current[0].version);
      return;
    }
    if (r.type === 'reject') {
      this.unfreeze(id, newId, true);
      this.removeNode(newId);
      this.resetContent(id);
      this.hooks.rejected?.(r.code);
      return;
    }
    for (const u of r.effect.updates) Y.applyUpdate(this.client.doc(u.id), unb64(u.update), SERVER);
    for (const [bid, s] of Object.entries(r.effect.states)) Y.applyUpdate(this.client.doc(bid), unb64(s), SERVER);
    this.placed(r.effect.blocks);
    this.unfreeze(id, newId, false);
  }

  private join(fromId: string, intoId: string) {
    this.frozen.add(fromId).add(intoId);
    const msg = { type: 'join' as const, id: fromId, version: this.ver(fromId), intoId, intoVersion: this.ver(intoId) };
    this.bump(fromId);
    this.bump(intoId);
    void this.client.send(msg).then((r) => {
      if (r.type === 'reject') {
        // put the joined block back as the server has it
        this.unfreeze(fromId, intoId, true);
        const meta = this.client.metas.get(fromId);
        if (meta && !meta.deleted) this.placeNode(meta);
        this.resetContent(intoId);
        this.hooks.rejected?.(r.code);
        return;
      }
      for (const u of r.effect.updates) Y.applyUpdate(this.client.doc(u.id), unb64(u.update), SERVER);
      this.placed(r.effect.blocks);
      this.unfreeze(fromId, intoId, false);
    });
  }

  /** After a split or join is settled: reconcile what was typed meanwhile, then apply others' held text. */
  private unfreeze(a: string, b: string, rejected: boolean) {
    this.frozen.delete(a);
    this.frozen.delete(b);
    for (const id of [a, b]) {
      if (!rejected) {
        const node = this.find(id);
        if (node && node.node.isTextblock) this.pushText(id, viewOf(node.node).delta);
      }
      const held = this.held.get(id);
      this.held.delete(id);
      for (const u of held ?? []) Y.applyUpdate(this.client.doc(id), u, REMOTE);
    }
  }

  private send(msg: Parameters<SyncClient['send']>[0], bumps: string[]) {
    for (const id of bumps) this.bump(id);
    void this.client.send(msg).then((r) => {
      if (r.type === 'ack') { this.placed(r.effect.blocks); return; }
      for (const id of bumps) this.predicted.delete(id);
      this.repair(r.current);
      this.hooks.rejected?.(r.code);
    });
  }

  private ver(id: string) {
    return this.predicted.get(id) ?? this.client.metas.get(id)?.version ?? 0;
  }

  private bump(id: string) {
    this.predicted.set(id, this.ver(id) + 1);
  }

  /** Acked metas: their sort keys are now known, and predictions that came true are dropped. */
  private placed(metas: Meta[]) {
    for (const m of metas) {
      this.keys.set(m.id, m.sortKey);
      if ((this.predicted.get(m.id) ?? -1) <= m.version) this.predicted.delete(m.id);
    }
  }

  // ---- others' changes

  private observe(id: string, d: Y.Doc) {
    if (this.observed.has(id)) return;
    this.observed.add(id);
    d.getText('t').observe((e, tr) => {
      if (tr.origin === LOCAL || tr.origin === SERVER || tr.origin === 'init' || !this.loaded) return;
      this.remoteText(id, e.delta as YOp[]);
    });
  }

  private holdIfFrozen(id: string, u: Uint8Array): boolean {
    if (!this.frozen.has(id)) return false;
    const h = this.held.get(id);
    if (h) h.push(u); else this.held.set(id, [u]);
    return true;
  }

  /** Others' text as ProseMirror steps inside the block, so selections map through it. */
  private remoteText(id: string, delta: YOp[]) {
    const found = this.find(id);
    if (!found || !found.node.isTextblock) return;
    const marks = found.node.type.name !== 'code_block';
    const tr = this.editor.state.tr;
    let i = found.pos + 1;
    for (const op of delta) {
      if (op.retain !== undefined) {
        if (op.attributes && marks) {
          for (const [k, v] of Object.entries(op.attributes)) {
            const mt = this.schema.marks[k];
            if (!mt) continue;
            if (v === null) tr.removeMark(i, i + op.retain, mt);
            else tr.addMark(i, i + op.retain, k === 'link' ? mt.create({ href: String(v) }) : mt.create());
          }
        }
        i += op.retain;
      } else if (op.delete !== undefined) {
        tr.delete(i, i + op.delete);
      } else if (typeof op.insert === 'string') {
        tr.insert(i, this.schema.text(op.insert, marks ? marksFor(this.schema, op.attributes) : []));
        i += op.insert.length;
      } else if (op.insert && 'mention' in (op.insert as object)) {
        const m = (op.insert as { mention: { kind: string; id: string; label: string } }).mention;
        tr.insert(i, this.schema.nodes.mention.create(m, null, marks ? marksFor(this.schema, op.attributes) : []));
        i += 1;
      }
    }
    if (tr.docChanged) this.remote(tr);
  }

  private remoteOp(e: Effect) {
    for (const m of e.blocks) {
      if (m.deleted) this.removeNode(m.id);
      else this.placeNode(m);
    }
    for (const u of e.updates ?? []) Y.applyUpdate(this.client.doc(u.id), unb64(u.update), REMOTE);
  }

  /** After a reconnect: changed and new blocks placed, gone ones removed; the text came in as Yjs diffs. */
  private resynced(metas: Meta[], gone: { id: string }[]) {
    for (const g of gone) this.removeNode(g.id);
    for (const m of metas) this.placeNode(m);
  }

  /** A refused message: the blocks it named are put back as the server has them. */
  private repair(current: Meta[]) {
    for (const m of current) {
      if (m.deleted) this.removeNode(m.id);
      else { this.keys.delete(m.id); this.placeNode(m); this.resetContent(m.id); }
    }
  }

  /** A block put where its sort key says, with the right type and attributes; inserted if missing. */
  private placeNode(m: Meta) {
    const found = this.find(m.id);
    const state = this.editor.state;
    const tr = state.tr;
    if (found && this.keys.get(m.id) === m.sortKey) {
      const v = viewOf(found.node);
      if (v.type !== m.type || JSON.stringify(v.attrs) !== JSON.stringify(m.attrs ?? {})) {
        const nt = this.schema.nodes[pmName(m.type)] ?? this.schema.nodes.paragraph;
        if (nt.isTextblock && found.node.isTextblock) tr.setBlockType(found.pos, found.pos + found.node.nodeSize, nt, { id: m.id, data: m.attrs ?? {} });
        else tr.replaceWith(found.pos, found.pos + found.node.nodeSize, this.nodeOf(m));
      }
    } else {
      const node = found ? found.node.type.name === pmName(m.type) && JSON.stringify(viewOf(found.node).attrs) === JSON.stringify(m.attrs ?? {})
        ? found.node : this.nodeOf(m) : this.nodeOf(m);
      if (found) tr.delete(found.pos, found.pos + found.node.nodeSize);
      let at = 0;
      tr.doc.forEach((n, pos) => {
        const k = this.keys.get(String(n.attrs.id));
        if (n.attrs.id !== m.id && k !== undefined && (k < m.sortKey || (k === m.sortKey && String(n.attrs.id) < m.id))) at = pos + n.nodeSize;
      });
      tr.insert(at, node);
    }
    this.keys.set(m.id, m.sortKey);
    if (tr.docChanged) this.remote(tr);
  }

  private removeNode(id: string) {
    const found = this.find(id);
    if (!found) return;
    const tr = this.editor.state.tr.delete(found.pos, found.pos + found.node.nodeSize);
    if (tr.doc.childCount === 0) tr.insert(0, this.schema.nodes.paragraph.create({ id: null, data: {} }));
    this.remote(tr);
  }

  /** A block's content set from its Y.Doc: after a refused split or join. */
  private resetContent(id: string) {
    const found = this.find(id);
    if (!found || !found.node.isTextblock) return;
    const fresh = nodeFor(this.schema, viewOf(found.node).type, id, viewOf(found.node).attrs, this.client.doc(id).getText('t').toDelta() as Delta);
    this.remote(this.editor.state.tr.replaceWith(found.pos, found.pos + found.node.nodeSize, fresh));
  }

  private find(id: string): { node: PMNode; pos: number } | null {
    let out: { node: PMNode; pos: number } | null = null;
    this.editor.state.doc.forEach((node, pos) => { if (!out && node.attrs.id === id) out = { node, pos }; });
    return out;
  }

  /** Restore a deleted block with any text typed into it meanwhile (TD-4). */
  restore(id: string) {
    void this.client.send({ type: 'restore', id }).then((r) => {
      if (r.type !== 'ack') { this.hooks.rejected?.(r.code); return; }
      for (const [bid, s] of Object.entries(r.effect.states)) Y.applyUpdate(this.client.doc(bid), unb64(s), SERVER);
      for (const m of r.effect.blocks) { this.keys.delete(m.id); this.placeNode(m); }
    });
  }
}

function views(doc: PMNode): BlockView[] {
  const out: BlockView[] = [];
  doc.forEach((n) => out.push(viewOf(n)));
  return out;
}

const byKey = (a: Meta, b: Meta) => (a.sortKey < b.sortKey ? -1 : a.sortKey > b.sortKey ? 1 : a.id < b.id ? -1 : 1);
const textLength = (d: Delta) => d.reduce((n, o) => n + (typeof o.insert === 'string' ? o.insert.length : 1), 0);

/** The attrs message for a block whose type or attributes changed: changed keys, and null for removed ones. */
function attrsPatch(a: BlockView, b: BlockView): Record<string, unknown> | null {
  const patch: Record<string, unknown> = {};
  if (a.type !== b.type) patch.type = b.type;
  for (const k of new Set([...Object.keys(a.attrs), ...Object.keys(b.attrs)])) {
    if (JSON.stringify(a.attrs[k]) !== JSON.stringify(b.attrs[k])) patch[k] = b.attrs[k] === undefined ? null : b.attrs[k];
  }
  return Object.keys(patch).length ? patch : null;
}
