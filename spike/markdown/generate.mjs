// Requests as the backend sends them to roxpro's helper, and what the helper (helper/src/server.ts) answers.
import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
const ROXPRO = '../../example/roxpro';
const Y = await import(`${ROXPRO}/node_modules/yjs/dist/yjs.mjs`);
const { handle } = await import(`${ROXPRO}/helper/src/server.ts`);
const md = await import(`${ROXPRO}/helper/src/markdown.ts`);
// REFERENCE=1: take plans from the corrected copy that reference.mjs writes
const reference = process.env.REFERENCE ? (await import('./target/ref/plan.ts')).plan : null;

let seed = Number(process.env.SEED ?? 1);
const rnd = (n) => { seed = (seed * 48271) % 2147483647; return seed % n; };
const pick = (a) => a[rnd(a.length)];
const N = Number(process.env.N ?? 3000);
const b64 = (u) => Buffer.from(u).toString('base64');
const unb64 = (s) => new Uint8Array(Buffer.from(s, 'base64'));

const requests = [];
const replies = [];
const groups = [];
const ask = (group, r) => {
  let reply;
  try { reply = r.op === 'plan' && reference ? reference(structuredClone(r)) : handle(structuredClone(r)); } catch (e) { reply = { error: e.message }; }
  requests.push(r); replies.push(reply); groups.push(group);
  return reply;
};

// ---- fixed corpus: templates, the helper's tests, the e2e bodies
const fixed = [];
const templates = `${ROXPRO}/backend/src/main/resources/wiki/templates`;
for (const f of readdirSync(templates)) fixed.push(readFileSync(`${templates}/${f}`, 'utf8'));
const specs = [`${ROXPRO}/helper/src/markdown.test.ts`, `${ROXPRO}/helper/src/plan.test.ts`,
  ...['ac-2', 'ac-3', 'load'].flatMap((d) => readdirSync(`${ROXPRO}/e2e/${d}`).map((f) => `${ROXPRO}/e2e/${d}/${f}`))];
const literal = /'(?:\\.|[^'\\\n])*'|"(?:\\.|[^"\\\n])*"|`(?:\\.|[^`\\$])*`/g;
for (const f of specs) {
  for (const lit of readFileSync(f, 'utf8').match(literal) ?? []) {
    let s;
    try { s = Function(`return ${lit}`)(); } catch { continue; }
    if (s.length > 2 && /\n|^[#>|!-] |\*\*|==|~~|`|@\[|:::|\]\(/.test(s)) fixed.push(s);
  }
}
const test = readFileSync(`${ROXPRO}/helper/src/markdown.test.ts`, 'utf8');
const from = test.indexOf('const EVERYTHING: Block[] = ') + 'const EVERYTHING: Block[] = '.length;
const everything = Function('USER', 'DOC', `return ${test.slice(from, test.indexOf('\n];', from))}\n]`)(
  '10000000-0000-4000-8000-0000000000a2', '40000000-0000-4000-8000-000000000003');
fixed.push(md.renderMarkdown(everything));

// ---- random Markdown, including broken Markdown
const WORDS = ['hello', 'đường', 'Tiếng Việt', 'tiếng', '😀', '🔴', '👨‍👩‍👧', 'a', 'b2', 'x_y', '2*3', 'C#', ' ', ' ', '\u0085', '﻿', '\t', 'é', '中文', '<br>', '%20', 'https://x.test/a?b=1&c=(2)'];
const MARKERS = ['*', '**', '***', '_', '__', '~~', '==', '`', '``', '```', '[', ']', '(', ')', '\\', '\\\\', '@[', '|', '!', '#', '-', '+', '>', ':', ':::', '.', '=', '~', '{', '}', '"'];
const LINKS = ['h', 'https://example.test/a b', 'https://x.test/%C4%91', '/p%2Fq%23', '%E0%A4', '%zz', 'a)b', ' spaced ', 'đ'];
const ID = '10000000-0000-4000-8000-0000000000a2';
const word = () => pick(WORDS);
function inline(depth = 0) {
  const k = rnd(depth > 2 ? 4 : 14);
  if (k < 4) return word();
  if (k === 4) return pick(MARKERS);
  if (k === 5) return `**${inline(depth + 1)}**`;
  if (k === 6) return `${pick(['*', '_'])}${inline(depth + 1)}${pick(['*', '_'])}`;
  if (k === 7) return `${pick(['~~', '==', '__', '***'])}${inline(depth + 1)}${pick(['~~', '==', '__', '***'])}`;
  if (k === 8) return `${pick(['`', '``'])}${inline(depth + 1)}${pick(['`', '``'])}`;
  if (k === 9) return `[${inline(depth + 1)}](${pick(LINKS)})`;
  if (k === 10) return `@[${pick(['Văn', 'a\\]b', '', 'x [y]', word()])}](${pick(['user', 'doc', 'story', 'team'])}:${pick([ID, '42', 'abc'])})`;
  return `${inline(depth + 1)} ${inline(depth + 1)}`;
}
const line = () => Array.from({ length: 1 + rnd(5) }, () => inline()).join(pick([' ', ' ', '']));
const PREFIX = ['', '', '', '# ', '## ', '#### ', '- ', '* ', '+ ', '1. ', '12) ', '- [ ] ', '- [x] ', '- [X] ', '> ', '>', '\\', '#', '-', '1.', '| '];
function block() {
  const pad = pick(['', '', '', '  ', '    ', ' ']);
  switch (rnd(16)) {
    case 0: return `${pick(['```', '~~~', '````'])}${pick(['', 'ts', ' java ', 'a b'])}\n${pad}${line()}\n\n  ${line()}\n${pick(['```', '~~~', '````'])}`;
    case 1: return pick(['---', '***', '___', '----', '--']);
    case 2: return `| ${line()} | b\\|c |\n${pick(['| --- | --- |', '|:--|', '---', '| - |'])}\n| ${line()} |\n|${word()}||x|`;
    case 3: return `![${pick(['a', 'đ\\]', ''])}](${pick(['attachment:', 'attachment:abc', 'https://x.test/i.png', 'a b'])})`;
    case 4: return `:::callout ${pick(['', '⚠️', 'two words'])}\n${line()}\n${line()}\n:::`;
    case 5: return `:::toggle ${line()}\n${pad}${block()}\n:::`;
    case 6: return `:::${pick(['file', 'doc', 'tasks', 'image', 'other'])} ${pick(['{"name":"x.pdf","size":1024}', '{"size":1.5,"attachmentId":null}', '{"filter":"ready-unassigned"}', '{"sprint":"cycle"}', 'not json', '', '[1]', '7'])}\n:::`;
    case 7: return pick(['<br>', '\\<br>', ':::', `---\ntitle: ${word()}\n---`]);
    case 8: return `${pad}> ${line()}\n> ${line()}\\\n>${line()}`;
    default: return `${pad}${pick(PREFIX)}${line()}${pick(['', '', ' ', '\\', '\\\\', '  ', ' ##'])}`;
  }
}
const document = () => Array.from({ length: 1 + rnd(6) }, block).join(pick(['\n', '\n\n', '\n\n', '\r\n']));

for (const s of fixed) { ask('parse (fixed corpus)', { op: 'parse', markdown: s }); ask('init (fixed corpus)', { op: 'init', markdown: s }); }
for (let i = 0; i < N; i++) ask('parse (random)', { op: 'parse', markdown: rnd(30) ? document() : `---\nkey: v\n---\n${document()}` });
for (let i = 0; i < N; i++) ask('init (random)', { op: 'init', markdown: line() });

// ---- stored blocks, as editors leave them in the database
const ATTRS = [undefined, undefined, undefined, { bold: true }, { italic: true }, { code: true }, { strike: true }, { highlight: true }, { link: 'https://x.test/a b)' }, { bold: true, italic: true }, { link: 'đ', bold: true }];
const TEXT = ['hello', ' ', ' ', 'đường', 'Việt', '😀', '\n', '*', '_', '`', '``', '[x]', '#', '- ', '1. ', '> ', '==', '@[', '\\', '|', ':::', '<br>'];
const mention = () => ({ mention: { kind: pick(['user', 'doc', 'story']), id: pick([ID, '7']), label: pick(['Văn', 'a]b', 'x*y', '']) } });
const at = (t) => { const s = t.toDelta().map((o) => (typeof o.insert === 'string' ? o.insert : '\u0000')).join(''); let i = rnd(s.length + 1); if (i < s.length && s.charCodeAt(i) >= 0xdc00 && s.charCodeAt(i) <= 0xdfff) i--; return i; };
/** The length in UTF-16 units of the character at p. */
const charAt = (t, p) => { const s = t.toDelta().map((o) => (typeof o.insert === 'string' ? o.insert : '\u0000')).join(''); return s.codePointAt(p) > 0xffff ? 2 : 1; };
function mutate(doc) {
  const t = doc.getText('t');
  const k = rnd(10);
  if (k < 5 || t.length === 0) t.insert(at(t), pick(TEXT), pick(ATTRS) ?? {});
  else if (k === 5) t.insertEmbed(at(t), mention());
  else {
    let a = at(t), b = at(t); if (a > b) [a, b] = [b, a];
    if (a === b) return;
    if (k < 8) t.delete(a, b - a);
    else t.format(a, b - a, pick([{ bold: true }, { bold: null }, { italic: true }, { code: true }, { link: null }, { link: 'u' }]));
  }
}
/** A block edited by two people at once: a compacted state plus the updates since. */
function edited() {
  const first = new Y.Doc();
  for (let i = rnd(6); i > 0; i--) mutate(first);
  const state = b64(Y.encodeStateAsUpdate(first));
  const updates = [];
  for (let who = rnd(3); who > 0; who--) {
    const d = new Y.Doc();
    Y.applyUpdate(d, unb64(state));
    d.on('update', (u) => updates.push(b64(u)));
    for (let i = 1 + rnd(8); i > 0; i--) mutate(d);
  }
  return { state: rnd(10) ? state : null, updates: rnd(10) ? updates : [] };
}
const TYPES = ['heading', 'paragraph', 'paragraph', 'bullet', 'numbered', 'numbered', 'check', 'quote', 'code', 'divider', 'table', 'image', 'file', 'callout', 'toggle', 'doc_link', 'task_list'];
function stored() {
  const type = pick(TYPES);
  const attrs = {
    heading: { level: pick([1, 2, 3, 5, 0]) }, check: { checked: pick([true, false]) }, code: pick([{}, { language: 'ts' }]),
    table: pick([{ rows: [['a|b', 'c\nd'], ['1']] }, { rows: [['đ', '']] }, {}]),
    image: pick([{ attachmentId: ID, alt: 'a*b' }, { src: 'https://x.test/i.png' }, { attachmentId: null }]),
    file: pick([{ attachmentId: null, name: 'đ.pdf', size: 1024 }, {}]), callout: pick([{}, { icon: '⚠️' }]),
    doc_link: pick([{ project: 'beta', doc: ID }, {}]), task_list: pick([{ filter: 'ready-unassigned' }, { sprint: 'cycle' }, {}]),
  }[type] ?? {};
  const indent = rnd(4) ? {} : { indent: 1 + rnd(2) };
  const textual = md.hasText(type);
  return { type, attrs: { ...attrs, ...indent }, ...(textual ? edited() : { state: null, updates: [] }) };
}
for (let i = 0; i < N; i++) ask('render (edited blocks)', { op: 'render', blocks: Array.from({ length: 1 + rnd(5) }, stored) });
for (let i = 0; i < N / 10; i++) {
  ask('renderMany', { op: 'renderMany', bodies: [0, 1, 2].map((k) => ({ key: `k${k}`, blocks: Array.from({ length: rnd(4) }, stored) })) });
}

// ---- plan: a writer holds an old copy of the Markdown while editors go on typing
// ASTRAL=0 leaves out emoji, which the helper's merge can corrupt, to compare every other plan
const SAFE = ['hello', 'đường', 'Việt', 'a', 'word', 'two words', '.', ',', '😀', '😁', '🔴', '🟢'].filter((w) => process.env.ASTRAL !== '0' || w.length === [...w].length);
const safeLine = () => Array.from({ length: 1 + rnd(7) }, () => {
  const w = pick(SAFE);
  return rnd(8) ? w : pick([`**${w}**`, `_${w}_`, `\`${w}\``, `==${w}==`, `[${w}](https://x.test)`, `@[Văn](user:${ID})`]);
}).join(' ');
const safeBlock = () => pick(['', '', '# ', '- ', '1. ', '- [ ] ', '> ', ':divider', ':table']);
const render = (p) => p === ':divider' ? '---' : p === ':table' ? `| ${pick(SAFE)} | b |\n| --- | --- |\n| c | d |` : `${p}${safeLine()}`;
function change(lines) {
  const out = [...lines];
  for (let k = 1 + rnd(4); k > 0 && out.length; k--) {
    const i = rnd(out.length);
    const op = rnd(8);
    if (op === 0) out.splice(i, 1);
    else if (op === 1) out.splice(i, 0, render(safeBlock()));
    else if (op === 2) { const [x] = out.splice(i, 1); out.splice(rnd(out.length + 1), 0, x); }
    else if (op === 3) out[i] = out[i].replace(/^(# |- \[ \] |- |1\. |> )?/, safeBlock().replace(/^:.*/, ''));
    else {
      const words = out[i].split(' ');
      const j = rnd(words.length);
      if (op === 4) words.splice(j, 1);
      else if (op === 5) words.splice(j, 0, pick(SAFE));
      else if (op === 6) words[j] = pick(SAFE);
      else words[j] = `**${words[j]}**`;
      out[i] = words.join(' ');
    }
  }
  return out;
}
for (let n = 0; n < N; n++) {
  const lines = Array.from({ length: 1 + rnd(6) }, () => render(safeBlock()));
  const parsed = handle({ op: 'parse', markdown: lines.join('\n\n') }).blocks;
  const base = [];
  const current = [];
  parsed.forEach((b, i) => {
    const doc = new Y.Doc();
    if (b.state) Y.applyUpdate(doc, unb64(b.state));
    base.push({ id: `id${i}`, version: 1 + rnd(5), type: b.type, attrs: b.attrs, inline: b.inline, sv: b.state ? b64(Y.encodeStateVector(doc)) : null });
    const updates = [];
    if (b.state && !rnd(3)) {
      doc.on('update', (u) => updates.push(b64(u)));
      const t = doc.getText('t');
      for (let k = 1 + rnd(3); k > 0; k--) {
        if (rnd(3) || !t.length) t.insert(at(t), pick(SAFE), {});
        else { const p = at(t); if (p < t.length) t.delete(p, charAt(t, p)); }   // one whole character
      }
    }
    if (rnd(12)) current.push({ id: `id${i}`, state: b.state, updates });
  });
  ask('plan', { op: 'plan', base, theirs: change(lines).join('\n\n'), current });
}

writeFileSync(process.argv[2], JSON.stringify(requests));
writeFileSync(process.argv[3], JSON.stringify({ replies, groups }));
