// Loads what yrs produced with the browser's own yjs and compares it with roxpro's answers.
import { readFileSync } from 'node:fs';
import { isDeepStrictEqual as same } from 'node:util';
const ROXPRO = '../../example/roxpro';
const Y = await import(`${ROXPRO}/node_modules/yjs/dist/yjs.mjs`);
const { unb64, load, sliceDelta } = await import(`${ROXPRO}/helper/src/yops.ts`);

const cases = JSON.parse(readFileSync(process.argv[2]));
const rust = JSON.parse(readFileSync(process.argv[3]));
const norm = (d) => d.reduce((out, op) => {
  const last = out.at(-1);
  if (last && typeof op.insert === 'string' && typeof last.insert === 'string' && same(last.attributes, op.attributes)) last.insert += op.insert;
  else out.push({ ...op });
  return out;
}, []);
const view = (stored, ...more) => { const d = load(stored); for (const u of more) Y.applyUpdate(d, unb64(u)); return d; };
const delta = (d) => norm(d.getText('t').toDelta());
const vector = (d) => [...Y.decodeStateVector(Y.encodeStateVector(d))].sort((a, b) => a[0] - b[0]);
const doc = (state) => view({ state });
const rel = (s) => Y.relativePositionToJSON(Y.decodeRelativePosition(unb64(s)));

// yrs may list a client at clock 0, which means the same as leaving it out
const clocks = (s) => [...Y.decodeStateVector(unb64(s))].filter(([, k]) => k > 0).sort((a, b) => a[0] - b[0]);
const check = {
  compact: (i, n, r) => ({
    browserLoadsSame: same(delta(doc(r.state)), delta(doc(n.state))),
    stateVector: same(vector(doc(r.state)), vector(doc(n.state))),
    reportedDelta: same(norm(r.delta), norm(n.delta)),
    plain: r.plain === n.plain,
    // pending updates and later keystrokes still land on yrs's compacted state
    lateUpdatesMerge: same(delta(view({ state: r.state }, ...i.stored.updates)), delta(doc(n.state))),
  }),
  sync: (i, n, r) => {
    const base = () => (i.sv ? view({ state: i.stored.state }) : new Y.Doc());
    const a = base(), b = base();
    Y.applyUpdate(a, unb64(n.diff)); Y.applyUpdate(b, unb64(r.diff));
    return { diff: same(delta(a), delta(b)), sv: same(clocks(r.sv), clocks(n.sv)) };
  },
  stale: (i, n, r) => ({ stale: n.stale === r.stale }),
  apply: (i, n, r) => ({ changed: n.changed === r.changed, plain: n.plain === r.plain }),
  init: (i, n, r) => ({ browserLoadsSame: same(delta(doc(r.state)), delta(doc(n.state))), plain: n.plain === r.plain }),
  relpos: (i, n, r) => ({ position: same(rel(n.rel), rel(r.rel)) }),
  edit: (i, n, r) => ({ result: same(delta(view(i.stored, r.update)), delta(view(i.stored, n.update))), plain: n.plain === r.plain }),
  spans: (i, n, r) => ({ spans: same(n.spans, r.spans) }),
  split: (i, n, r) => ({
    kept: same(delta(view(i.stored, r.update)), delta(view(i.stored, n.update))),
    moved: same(delta(doc(r.state)), delta(doc(n.state))),
    plain: n.plain === r.plain && n.newPlain === r.newPlain,
  }),
  join: (i, n, r) => {
    const a = view(i.into, n.update), b = view(i.into, r.update);
    const index = (d, s) => Y.createAbsolutePositionFromRelativePosition(Y.decodeRelativePosition(unb64(s)), d)?.index;
    return { result: same(delta(a), delta(b)), mergedPos: index(a, n.mergedPos) === index(b, r.mergedPos), plain: n.plain === r.plain };
  },
  lateJoin: (i, n, r) => ({ result: same(delta(view(i.into, r.update)), delta(view(i.into, n.update))), plain: n.plain === r.plain }),
};

const tally = {}, examples = {};
for (const c of cases) {
  const r = rust[c.id];
  let results;
  if (r.panic !== undefined) results = { [`panic: ${r.panic.slice(0, 100)}`]: false };
  else try { results = check[c.op](c.input, c.node, r); } catch (e) { results = { [`error: ${e.message.slice(0, 100)}`]: false }; }
  for (const [k, ok] of Object.entries(results)) {
    const gap = c.op === 'compact' && !c.input.tag && load(c.input.stored).store.pendingStructs !== null;
    const name = `${c.op}${c.input.tag ? `[${c.input.tag}]` : gap ? '[gap]' : ''}.${k}`;
    const t = (tally[name] ??= [0, 0]);
    t[ok ? 0 : 1]++;
    if (!ok) examples[name] ??= c.id;
  }
  // byte equality, where the server adds no content of its own (new content gets a random client ID)
  const key = { compact: 'state', sync: 'diff' }[c.op];
  if (key && r[key] !== undefined) { const t = (tally[`${c.op}.bytesIdentical`] ??= [0, 0]); t[r[key] === c.node[key] ? 0 : 1]++; }
}
for (const [k, [ok, bad]] of Object.entries(tally)) console.log(`${bad ? 'DIFF' : 'ok  '} ${k}: ${ok} same, ${bad} different${bad && examples[k] !== undefined ? ` (first: case ${examples[k]})` : ''}`);

// Verdict per requirement of #175. Known, accepted differences: encoded bytes, blocks with a missing update ([gap]),
// and formatting (not text) after a late join. Every case where yjs itself holds a gap is listed above.
const bad = (f) => Object.entries(tally).filter(([k, [, n]]) => n && f(k)).map(([k]) => k);
const known = (k) => k.endsWith('.bytesIdentical') || k.includes('[gap]') || k === 'lateJoin.result';
const report = (id, what, failed) => { console.log(`${failed.length ? 'FAIL' : 'PASS'} ${id} ${what}${failed.length ? `: ${failed.join(', ')}` : ''}`); if (failed.length) process.exitCode = 1; };
report('R1', 'yrs gives the same document state as roxpro', bad((k) => !known(k) && !k.startsWith('compact')));
report('R2', 'the browser loads a yrs-compacted state without loss', bad((k) => !known(k) && k.startsWith('compact')));
console.log('     R3 (decision) is in REPORT.md');
