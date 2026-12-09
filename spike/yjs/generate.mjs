// Browser-side scenarios, plus what roxpro's own server code (helper/src/yops.ts) answers for each.
import { writeFileSync } from 'node:fs';
const ROXPRO = '../../example/roxpro';
const Y = await import(`${ROXPRO}/node_modules/yjs/dist/yjs.mjs`);
const ops = await import(`${ROXPRO}/helper/src/yops.ts`);
const { b64, unb64 } = ops;

let seed = Number(process.env.SEED ?? 1);
const rnd = (n) => { seed = (seed * 48271) % 2147483647; return seed % n; };
const pick = (a) => a[rnd(a.length)];
const WORDS = ['hello', ' ', 'đường', 'Tiếng Việt', '😀', '👨‍👩‍👧', 'é', '\n', 'a', 'sync '];
const ATTRS = [undefined, undefined, { bold: true }, { italic: true }, { link: { href: 'https://x.test' } }, { bold: true, code: true }];
const mention = () => ({ mention: { kind: 'user', id: `u${rnd(9)}`, label: 'Văn' } });
let nextClient = 100;
const client = (state) => { const d = new Y.Doc(); d.clientID = nextClient += 1 + rnd(1000); if (state) Y.applyUpdate(d, unb64(state)); return d; };
// an index that never falls inside a surrogate pair
const at = (t) => { const s = t.toDelta().map((o) => (typeof o.insert === 'string' ? o.insert : '\u0000')).join(''); let i = rnd(s.length + 1); if (i < s.length && s.charCodeAt(i) >= 0xdc00 && s.charCodeAt(i) <= 0xdfff) i--; return i; };
function mutate(doc) {
  const t = doc.getText('t');
  const k = rnd(10);
  if (k < 4 || t.length === 0) t.insert(at(t), pick(WORDS), pick(ATTRS));
  else if (k === 4) t.insertEmbed(at(t), mention());
  else {
    let a = at(t), b = at(t); if (a > b) [a, b] = [b, a];
    if (a === b) return;
    if (k < 7) t.delete(a, b - a);
    else t.format(a, b - a, pick([{ bold: true }, { bold: null }, { italic: true }, { link: null }]));
  }
}
/** One editor's keystrokes, one update per edit, as the browser sends them. */
function session(doc, n) {
  const out = [];
  const on = (u) => out.push(b64(u));
  doc.on('update', on);
  for (let i = 0; i < n; i++) mutate(doc);
  doc.off('update', on);
  return out;
}
const baseDelta = () => { const d = client(); session(d, 1 + rnd(8)); return d.getText('t').toDelta(); };

const cases = [];
const N = Number(process.env.N ?? 300);
for (let n = 0; n < N; n++) {
  const base = ops.init(baseDelta());
  // concurrent editors on the same block; one of them goes offline with an old state vector
  const editors = [client(base.state), client(base.state), client(base.state)];
  const logs = editors.map((e) => session(e, 1 + rnd(8)));
  const offlineSv = b64(Y.encodeStateVector(client(base.state)));
  let updates = logs.flat();
  if (n % 3 === 1) updates = updates.map((u) => [rnd(1e6), u]).sort((x, y) => x[0] - y[0]).map((x) => x[1]); // reordered
  if (n % 5 === 2 && updates.length) updates.push(updates[0]);                                           // re-sent
  if (n % 11 === 3 && logs[0].length > 1) updates = updates.filter((u) => u !== logs[0][0]);             // a gap: pending
  const stored = { state: base.state, updates };
  const push = (op, input, node) => cases.push({ id: cases.length, op, input, node });

  const compacted = ops.compact(stored);
  if (n % 11 === 3 && logs[0].length > 1) { // the missing update arrives: both sides must now agree
    const filled = { state: base.state, updates: [...updates, logs[0][0]] };
    push('compact', { stored: filled, tag: 'gapFilled' }, ops.compact(filled));
  }
  push('compact', { stored }, compacted);
  push('sync', { stored, sv: offlineSv }, ops.sync(stored, offlineSv));
  push('sync', { stored, sv: null }, ops.sync(stored, null));
  push('stale', { stored, sv: offlineSv }, { stale: ops.stale(stored, offlineSv) });
  push('apply', { stored: { state: base.state, updates: [] }, update: logs[1][0] ?? base.state }, ops.apply({ state: base.state }, logs[1][0] ?? base.state));
  push('init', { delta: compacted.delta }, ops.init(compacted.delta));

  if (n % 11 === 3) continue; // server edits on a block with a gap are not a TD-4 scenario
  const view = client(compacted.state);
  const t = view.getText('t');
  const rel = (i, assoc = 0) => b64(Y.encodeRelativePosition(Y.createRelativePositionFromTypeIndex(t, i, assoc)));
  const point = at(t);
  const splitAt = rel(point);
  push('relpos', { stored, index: point }, ops.relpos(stored, point));
  // someone types before the split reaches the server
  const other = client(compacted.state);
  const meanwhile = { state: compacted.state, updates: session(other, 1 + rnd(3)) };
  push('split', { stored: meanwhile, at: splitAt }, ops.split(meanwhile, splitAt));

  let a = at(t), b = at(t); if (a > b) [a, b] = [b, a];
  const anchors = [{ id: 'c', blockId: 'b', start: rel(a), end: rel(b, -1) }];
  push('spans', { blocks: [{ id: 'b', ...meanwhile }], anchors }, ops.spans([{ id: 'b', ...meanwhile }], anchors));

  const into = ops.init(baseDelta());
  const joined = ops.join({ state: into.state }, stored);
  push('join', { into: { state: into.state }, from: stored }, joined);
  const typist = client(compacted.state);
  const late = b64(Y.mergeUpdates(session(typist, 1 + rnd(3)).map(unb64).concat([Y.encodeStateAsUpdate(client())])));
  const intoNow = { state: into.state, updates: [joined.update] };
  push('lateJoin', { into: intoNow, mergedPos: joined.mergedPos, from: { state: compacted.state }, late }, ops.lateJoin(intoNow, joined.mergedPos, { state: compacted.state }, late));

  const len = t.length, k = at(t);
  const delta = [{ retain: k }, { insert: pick(WORDS), attributes: pick(ATTRS) }, ...(len - k > 0 && rnd(2) ? [{ delete: at(t) >= k ? 0 : 0 }] : [])].filter((o) => o.retain !== 0 && o.delete !== 0);
  push('edit', { stored: { state: compacted.state }, delta }, ops.edit({ state: compacted.state }, delta));
}
// a JS string can hold half an emoji (see spans); Rust strings cannot
writeFileSync(process.argv[2], JSON.stringify(cases, (_, v) => (typeof v === 'string' ? v.toWellFormed() : v)));
console.log(`${cases.length} cases`);
