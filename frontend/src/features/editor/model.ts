// The editor's content model (TD-4, FR-2.3): a flat list of blocks, each a top-level ProseMirror node carrying its
// block id and attributes. A text block's content is the Yjs delta of its own Y.Text "t": marks are attributes
// (bold, italic, strike, code, highlight, link) and a mention is an embed counting as one position, exactly as in PM.
import type { Mark, Node as PMNode, Schema } from '@tiptap/pm/model';
import type { Delta, Marks, Mention, Op } from '@rox/markdown';

export type { Delta, Marks, Mention, Op };

/** Block types with text, as the server and the Markdown form name them. */
export const TEXT_BLOCKS = ['paragraph', 'heading', 'bullet', 'numbered', 'check', 'quote', 'code', 'callout', 'toggle'] as const;
/** Block types without text: their content is their attributes. */
export const ATOM_BLOCKS = ['divider', 'table', 'image', 'file', 'doc_link', 'task_list'] as const;
export type BlockType = (typeof TEXT_BLOCKS)[number] | (typeof ATOM_BLOCKS)[number];
export const isTextBlock = (t: string) => (TEXT_BLOCKS as readonly string[]).includes(t);

/** ProseMirror cannot name a node and a mark alike, so the code block is code_block in the editor and code everywhere else. */
export const pmName = (type: string) => (type === 'code' ? 'code_block' : type);
export const blockName = (pm: string) => (pm === 'code_block' ? 'code' : pm);

export const MARKS = ['bold', 'italic', 'strike', 'code', 'highlight', 'link'] as const;

/** A block as the editor holds it: what a top-level node says, without its PM identity. */
export type BlockView = { id: string; type: string; attrs: Record<string, unknown>; delta: Delta };

/** A Yjs delta op as Y.Text.applyDelta and text events use it. */
export type YOp = { retain?: number; insert?: string | object; delete?: number; attributes?: Record<string, unknown> };

// ---- ids

/** A UUID v7: time-ordered, chosen by the client for every new block, so a re-sent insert is idempotent (TD-4 F2). */
export function uuidv7(now = Date.now()): string {
  const b = new Uint8Array(16);
  crypto.getRandomValues(b);
  let t = now;
  for (let i = 5; i >= 0; i--) { b[i] = t % 256; t = Math.floor(t / 256); }
  b[6] = (b[6] & 0x0f) | 0x70;
  b[8] = (b[8] & 0x3f) | 0x80;
  const h = Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');
  return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
}

export function uuidToBytes(id: string): Uint8Array {
  const h = id.replace(/-/g, '');
  const out = new Uint8Array(16);
  for (let i = 0; i < 16; i++) out[i] = parseInt(h.slice(i * 2, i * 2 + 2), 16);
  return out;
}

export function bytesToUuid(b: Uint8Array): string {
  const h = Array.from(b.subarray(0, 16), (x) => x.toString(16).padStart(2, '0')).join('');
  return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
}

// ---- PM node <-> delta

function marksOf(m: readonly Mark[]): Marks | undefined {
  if (!m.length) return undefined;
  const out: Marks = {};
  for (const x of m) {
    if (x.type.name === 'link') out.link = String(x.attrs.href ?? '');
    else if ((MARKS as readonly string[]).includes(x.type.name)) (out as Record<string, unknown>)[x.type.name] = true;
  }
  return Object.keys(out).length ? out : undefined;
}

const sameAttrs = (a?: Record<string, unknown>, b?: Record<string, unknown>) =>
  JSON.stringify(a ?? {}) === JSON.stringify(b ?? {});

/** The delta of a text block node: text runs with their marks, mentions as embeds. Adjacent equal runs merge. */
export function deltaOf(node: PMNode): Delta {
  const out: Delta = [];
  node.forEach((child) => {
    const attributes = marksOf(child.marks);
    if (child.isText) {
      const last = out[out.length - 1];
      if (last && typeof last.insert === 'string' && sameAttrs(last.attributes, attributes)) last.insert += child.text!;
      else out.push(attributes ? { insert: child.text!, attributes } : { insert: child.text! });
    } else if (child.type.name === 'mention') {
      const mention = { kind: child.attrs.kind, id: child.attrs.id, label: child.attrs.label } as Mention;
      out.push(attributes ? { insert: { mention }, attributes } : { insert: { mention } });
    }
  });
  return out;
}

/** The PM marks for delta attributes, skipping any the node type does not allow (a code block takes none). */
export function marksFor(schema: Schema, a?: Record<string, unknown>): Mark[] {
  if (!a) return [];
  const out: Mark[] = [];
  for (const name of MARKS) {
    const v = a[name];
    if (v === undefined || v === null || v === false) continue;
    const t = schema.marks[name];
    if (t) out.push(name === 'link' ? t.create({ href: String(v) }) : t.create());
  }
  return out;
}

/** The inline content of a text block for a delta. */
export function contentOf(schema: Schema, delta: Delta, allowMarks = true): PMNode[] {
  const out: PMNode[] = [];
  for (const op of delta) {
    const marks = allowMarks ? marksFor(schema, op.attributes as Record<string, unknown> | undefined) : [];
    if (typeof op.insert === 'string') {
      if (op.insert.length) out.push(schema.text(op.insert, marks));
    } else if (op.insert && 'mention' in op.insert) {
      const m = op.insert.mention;
      out.push(schema.nodes.mention.create({ kind: m.kind, id: m.id, label: m.label }, null, marks));
    }
  }
  return out;
}

/** What a top-level node says, as the server's block (type, attrs, text). */
export function viewOf(node: PMNode): BlockView {
  const data = { ...(node.attrs.data as Record<string, unknown> ?? {}) };
  return { id: String(node.attrs.id), type: blockName(node.type.name), attrs: data, delta: node.isTextblock ? deltaOf(node) : [] };
}

export function nodeFor(schema: Schema, type: string, id: string, attrs: Record<string, unknown>, delta: Delta): PMNode {
  const t = schema.nodes[pmName(type)] ?? schema.nodes.paragraph;
  const content = t.isTextblock ? contentOf(schema, delta, type !== 'code') : null;
  return t.create({ id, data: attrs ?? {} }, content);
}

// ---- diffs

type Unit = { c: string; a?: Record<string, unknown>; e?: object };

/** The delta as units: one per UTF-16 code unit of text, or one per embed, as Yjs and PM both count them. */
function units(delta: Delta): Unit[] {
  const out: Unit[] = [];
  for (const op of delta) {
    const a = op.attributes as Record<string, unknown> | undefined;
    if (typeof op.insert === 'string') for (let i = 0; i < op.insert.length; i++) out.push({ c: op.insert[i], a });
    else out.push({ c: '￼', a, e: op.insert as object });
  }
  return out;
}

const unitEq = (x: Unit, y: Unit) => x.c === y.c && sameAttrs(x.a, y.a) && JSON.stringify(x.e) === JSON.stringify(y.e);
const charEq = (x: Unit, y: Unit) => x.c === y.c && JSON.stringify(x.e) === JSON.stringify(y.e);

/** Attribute changes that turn `from` into `to` for a Yjs format op: unset ones become null. */
function formatOf(from?: Record<string, unknown>, to?: Record<string, unknown>): Record<string, unknown> | undefined {
  const out: Record<string, unknown> = {};
  for (const k of new Set([...Object.keys(from ?? {}), ...Object.keys(to ?? {})])) {
    const a = from?.[k];
    const b = to?.[k];
    if (JSON.stringify(a) !== JSON.stringify(b)) out[k] = b === undefined ? null : b;
  }
  return Object.keys(out).length ? out : undefined;
}

/**
 * The Yjs ops that turn one block's text into another: common prefix and suffix kept, a formatting-only change becomes
 * format ops, anything else a delete and an insert of the middle. Small and exact, which is what concurrent editing needs.
 */
export function diffDelta(before: Delta, after: Delta): YOp[] {
  const a = units(before);
  const b = units(after);
  let p = 0;
  while (p < a.length && p < b.length && unitEq(a[p], b[p])) p++;
  let s = 0;
  while (s < a.length - p && s < b.length - p && unitEq(a[a.length - 1 - s], b[b.length - 1 - s])) s++;
  const am = a.slice(p, a.length - s);
  const bm = b.slice(p, b.length - s);
  const ops: YOp[] = [];
  if (p) ops.push({ retain: p });
  if (am.length === bm.length && am.every((u, i) => charEq(u, bm[i]))) {
    // same characters: only marks changed
    let i = 0;
    while (i < am.length) {
      const f = formatOf(am[i].a, bm[i].a);
      let j = i + 1;
      while (j < am.length && JSON.stringify(formatOf(am[j].a, bm[j].a)) === JSON.stringify(f)) j++;
      ops.push(f ? { retain: j - i, attributes: f } : { retain: j - i });
      i = j;
    }
    return trim(ops);
  }
  if (am.length) ops.push({ delete: am.length });
  let i = 0;
  while (i < bm.length) {
    const u = bm[i];
    if (u.e) { ops.push(u.a ? { insert: u.e, attributes: u.a } : { insert: u.e }); i++; continue; }
    let j = i;
    let str = '';
    while (j < bm.length && !bm[j].e && sameAttrs(bm[j].a, u.a)) { str += bm[j].c; j++; }
    ops.push(u.a ? { insert: str, attributes: u.a } : { insert: str });
    i = j;
  }
  return trim(ops);
}

/** Drops trailing plain retains; an empty result means no change. */
function trim(ops: YOp[]): YOp[] {
  while (ops.length && ops[ops.length - 1].retain !== undefined && !ops[ops.length - 1].attributes) ops.pop();
  return ops;
}

export const textOf = (delta: Delta) => delta.map((o) => (typeof o.insert === 'string' ? o.insert : '￼')).join('');
export const lengthOf = (delta: Delta) => delta.reduce((n, o) => n + (typeof o.insert === 'string' ? o.insert.length : 1), 0);

/** The longest increasing subsequence of positions: which surviving blocks kept their order, so only the rest move. */
export function lis(xs: number[]): Set<number> {
  const tails: number[] = [];
  const prev = new Array<number>(xs.length).fill(-1);
  xs.forEach((x, i) => {
    let lo = 0, hi = tails.length;
    while (lo < hi) { const m = (lo + hi) >> 1; if (xs[tails[m]] < x) lo = m + 1; else hi = m; }
    if (lo > 0) prev[i] = tails[lo - 1];
    tails[lo] = i;
  });
  const keep = new Set<number>();
  let k = tails.length ? tails[tails.length - 1] : -1;
  while (k >= 0) { keep.add(k); k = prev[k]; }
  return keep;
}
