// Same Markdown out, and the same blocks, deltas and plans in. Yjs bytes are compared by what they load to.
import { readFileSync } from 'node:fs';
const ROXPRO = '../../example/roxpro';
const Y = await import(`${ROXPRO}/node_modules/yjs/dist/yjs.mjs`);
const [requests, { replies, groups }, rust] = process.argv.slice(2).map((f) => JSON.parse(readFileSync(f, 'utf8')));
const unb64 = (s) => new Uint8Array(Buffer.from(s, 'base64'));
const sorted = (v) => Array.isArray(v) ? v.map(sorted) : v && typeof v === 'object' ? Object.fromEntries(Object.keys(v).sort().map((k) => [k, sorted(v[k])])) : v;
const canon = (v) => JSON.stringify(sorted(v));

function deltaOf(...updates) {
  const doc = new Y.Doc();
  for (const u of updates) if (u) Y.applyUpdate(doc, unb64(u));
  const out = [];
  for (const op of doc.getText('t').toDelta()) {
    const last = out.at(-1);
    if (last && typeof op.insert === 'string' && typeof last.insert === 'string' && canon(op.attributes ?? {}) === canon(last.attributes ?? {})) last.insert += op.insert;
    else out.push({ ...op });
  }
  return out;
}
const loaded = (s) => (s ? deltaOf(s) : s);
const svMap = (s) => (s ? [...Y.decodeStateVector(unb64(s))].sort((a, b) => a[0] - b[0]) : s);

function normal(r, reply) {
  if (reply.error || reply.panic) return { failed: true };
  switch (r.op) {
    case 'parse': return { blocks: reply.blocks.map((b) => ({ ...b, state: loaded(b.state) })) };
    case 'init': return { ...reply, state: loaded(reply.state) };
    case 'render': return { ...reply, blocks: reply.blocks.map((b) => ({ ...b, sv: svMap(b.sv) })) };
    case 'plan': return {
      skipped: reply.skipped,
      ops: reply.ops.map((o) => {
        if (o.op === 'insert') return { ...o, state: loaded(o.state) };
        if (o.op !== 'text') return o;
        const c = r.current.find((x) => x.id === o.id);
        return { op: 'text', id: o.id, result: deltaOf(c.state, ...c.updates, o.update) };
      }),
    };
    default: return reply;
  }
}

const tally = new Map();
const shown = new Map();
requests.forEach((r, i) => {
  const g = groups[i];
  const t = tally.get(g) ?? { n: 0, differ: 0, broken: 0, junk: 0, lost: 0, marks: 0, panic: 0 };
  tally.set(g, t);
  t.n++;
  if (rust[i].panic !== undefined) t.panic++;
  const a = normal(r, replies[i]);
  const b = normal(r, rust[i]);
  if (canon(b)?.includes('\ufffd')) t.lost++;   // the Rust version must never cut a character
  if (canon(a) === canon(b)) return;
  // `:::file 7` and the like: the helper passes non-object JSON through as the attributes; Rust gives {}
  const odd = (x) => x === null || typeof x !== 'object' || Array.isArray(x) || '0' in x;   // indented, an array arrives as {"0":1}
  if (r.op === 'parse' && a.blocks?.some((x) => odd(x.attrs))) {
    const drop = (x) => x.blocks.map((y, k) => (odd(a.blocks[k]?.attrs) ? { ...y, attrs: null } : y));
    if (canon(drop(a)) === canon(drop(b))) { t.junk++; return; }
  }
  // the helper's own corruption: a text update that cut a character in two
  if (r.op === 'plan' && /�|\\ud[89a-f][0-9a-f]{2}/.test(JSON.stringify(a))) { t.broken++; return; }
  // the same words with other formatting, or other words?
  const text = (x) => JSON.stringify(sorted(x), (k, v) => (Array.isArray(v) && v.length && v.every((o) => o?.insert !== undefined) ? v.map((o) => (typeof o.insert === 'string' ? o.insert : '\u0000')).join('') : v));
  if (r.op === 'plan' && text(a) === text(b)) t.marks++;
  t.differ++;
  if ((shown.get(g) ?? 0) < Number(process.env.SHOW ?? 0)) {
    shown.set(g, (shown.get(g) ?? 0) + 1);
    console.log(`--- ${g} #${i}\nrequest ${JSON.stringify(r).slice(0, 900)}\nhelper  ${canon(a).slice(0, 900)}\nrust    ${(rust[i].panic ?? canon(b)).slice(0, 900)}`);
  }
});
for (const [g, t] of tally) {
  console.log(`${g.padEnd(24)} ${String(t.n).padStart(5)} cases, ${t.differ} differ${t.marks ? ` (${t.marks} in formatting only)` : ''}${t.panic ? `, ${t.panic} panics` : ''}${t.junk ? `, ${t.junk} non-object directive arguments` : ''}${t.lost ? `, ${t.lost} WITH CORRUPTED RUST TEXT` : ''}${t.broken ? `, ${t.broken} where only the helper corrupts text` : ''}`);
}
const differ = (re) => [...tally].filter(([g]) => re.test(g)).reduce((n, [, t]) => n + t.differ, 0);
console.log(`${differ(/^render/) ? 'FAIL' : 'PASS'} R1 Markdown out is byte-identical`);
console.log(`${differ(/^(parse|init|plan)/) ? 'FAIL' : 'PASS'} R1 same blocks, deltas and plans in`);
process.exitCode = [...tally.values()].some((t) => t.differ) ? 1 : 0;
