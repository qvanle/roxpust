// Blocks <-> Markdown (FR-2.3.10, TD-4). Pure functions, no Node APIs, so the editor can share them for paste.
//
// A doc is a flat list of blocks in order; nesting under lists and toggles is `indent` (two spaces per level in
// Markdown). Inline text is a Yjs-style delta: string runs with mark attributes, and mention embeds. Blocks with no
// Markdown form use a fenced directive, e.g. ":::callout 💡" … ":::".

export type Marks = { bold?: true; italic?: true; strike?: true; code?: true; highlight?: true; link?: string };
export type Mention = { kind: 'user' | 'doc' | 'story'; id: string; label: string };
export type Op = { insert: string; attributes?: Marks } | { insert: { mention: Mention }; attributes?: Marks };
export type Delta = Op[];

export const TEXT_TYPES = ['heading', 'paragraph', 'bullet', 'numbered', 'check', 'quote', 'code', 'callout', 'toggle'] as const;
export type BlockType = 'heading' | 'paragraph' | 'bullet' | 'numbered' | 'check' | 'quote' | 'code' | 'table' | 'divider'
  | 'image' | 'file' | 'callout' | 'toggle' | 'doc_link' | 'task_list';

export type Block = { type: BlockType; attrs: Record<string, unknown>; text: Delta };

export const hasText = (t: BlockType) => (TEXT_TYPES as readonly string[]).includes(t);
const indentOf = (b: Block) => (typeof b.attrs.indent === 'number' ? (b.attrs.indent as number) : 0);

// ---------------------------------------------------------------- inline

const MARK_ORDER: (keyof Marks)[] = ['link', 'bold', 'italic', 'strike', 'highlight', 'code'];
const OPEN: Record<string, string> = { bold: '**', italic: '*', strike: '~~', highlight: '==', code: '`' };

function escapeText(s: string): string {
  return s.replace(/[\\*_`~[\]]/g, (c) => '\\' + c).replace(/==/g, '\\=\\=').replace(/@\[/g, '\\@[');
}

function escapeCode(s: string): { fence: string; body: string } {
  let fence = '`';
  while (s.includes(fence)) fence += '`';
  const pad = s.startsWith('`') || s.endsWith('`') ? ' ' : '';
  return { fence, body: pad + s + pad };
}

/** Delta to inline Markdown. Marks nest in a fixed order, so the same delta always renders the same text. */
export function renderInline(delta: Delta): string {
  let out = '';
  for (const op of delta) {
    const a = op.attributes ?? {};
    let s: string;
    if (typeof op.insert === 'string') {
      if (a.code) {
        const { fence, body } = escapeCode(op.insert);
        s = fence + body + fence;
      } else {
        s = escapeText(op.insert);
      }
    } else {
      const m = op.insert.mention;
      s = `@[${escapeText(m.label)}](${m.kind}:${m.id})`;
    }
    for (const k of [...MARK_ORDER].reverse()) {
      if (!a[k] || k === 'code') continue;
      if (k === 'link') s = `[${s}](${encodeURI(String(a.link)).replace(/\)/g, '%29')})`;
      else s = OPEN[k] + s + OPEN[k];
    }
    out += s;
  }
  return out;
}

function same(a: Marks | undefined, b: Marks | undefined) {
  return JSON.stringify(a ?? {}) === JSON.stringify(b ?? {});
}

function push(delta: Delta, op: Op) {
  if (typeof op.insert === 'string' && op.insert === '') return;
  const last = delta[delta.length - 1];
  if (last && typeof last.insert === 'string' && typeof op.insert === 'string' && same(last.attributes, op.attributes)) {
    last.insert += op.insert;
  } else {
    delta.push(op.attributes && Object.keys(op.attributes).length ? op : { insert: op.insert } as Op);
  }
}

/** Inline Markdown to a delta: **bold**, *italic* or _italic_, ~~strike~~, `code`, ==highlight==, [text](url), @[label](kind:id). */
export function parseInline(src: string): Delta {
  const out: Delta = [];
  parseInto(src, {}, out);
  return out;
}

function parseInto(src: string, marks: Marks, out: Delta) {
  let i = 0;
  let text = '';
  const flush = () => {
    if (text) push(out, { insert: text, attributes: { ...marks } });
    text = '';
  };
  while (i < src.length) {
    const c = src[i];
    if (c === '\\' && i + 1 < src.length && /[\\*_`~[\]=@#>+\-.!|:]/.test(src[i + 1])) {
      text += src[i + 1];
      i += 2;
      continue;
    }
    if (c === '`') {
      let n = 0;
      while (src[i + n] === '`') n++;
      const fence = '`'.repeat(n);
      const end = src.indexOf(fence, i + n);
      if (end > 0 && src[end + n] !== '`') {
        flush();
        let body = src.slice(i + n, end);
        if (body.startsWith(' ') && body.endsWith(' ') && body.trim()) body = body.slice(1, -1);
        push(out, { insert: body, attributes: { ...marks, code: true } });
        i = end + n;
        continue;
      }
    }
    if (c === '@' && src[i + 1] === '[') {
      const m = /^@\[((?:\\.|[^\]\\])*)\]\((user|doc|story):([0-9a-fA-F-]{36}|\d+)\)/.exec(src.slice(i));
      if (m) {
        flush();
        const label = m[1].replace(/\\(.)/g, '$1');
        out.push({ insert: { mention: { kind: m[2] as Mention['kind'], id: m[3], label } }, ...(Object.keys(marks).length ? { attributes: { ...marks } } : {}) });
        i += m[0].length;
        continue;
      }
    }
    if (c === '[') {
      const close = findClose(src, i);
      if (close > 0 && src[close + 1] === '(') {
        const end = src.indexOf(')', close + 2);
        if (end > 0) {
          flush();
          let href = src.slice(close + 2, end).trim();
          try { href = decodeURI(href); } catch { /* keep as is */ }
          parseInto(src.slice(i + 1, close), { ...marks, link: href }, out);
          i = end + 1;
          continue;
        }
      }
    }
    if (src.startsWith('***', i)) {
      const end = src.indexOf('***', i + 3);
      if (end > i + 3) {
        flush();
        parseInto(src.slice(i + 3, end), { ...marks, bold: true, italic: true }, out);
        i = end + 3;
        continue;
      }
    }
    const pair = ['**', '~~', '==', '__'].find((d) => src.startsWith(d, i));
    if (pair) {
      const end = findDelim(src, pair, i + 2);
      if (end > i + 2) {
        flush();
        const k: keyof Marks = pair === '**' || pair === '__' ? 'bold' : pair === '~~' ? 'strike' : 'highlight';
        parseInto(src.slice(i + 2, end), { ...marks, [k]: true }, out);
        i = end + 2;
        continue;
      }
    }
    if ((c === '*' || c === '_') && src[i + 1] !== ' ' && src[i + 1] !== c) {
      const end = findDelim(src, c, i + 1);
      if (end > i + 1 && src[end - 1] !== ' ') {
        flush();
        parseInto(src.slice(i + 1, end), { ...marks, italic: true }, out);
        i = end + 1;
        continue;
      }
    }
    text += c;
    i++;
  }
  flush();
}

function findClose(src: string, open: number): number {
  let depth = 0;
  for (let i = open; i < src.length; i++) {
    if (src[i] === '\\') { i++; continue; }
    if (src[i] === '[') depth++;
    if (src[i] === ']' && --depth === 0) return i;
  }
  return -1;
}

function findDelim(src: string, d: string, from: number): number {
  for (let i = from; i < src.length; i++) {
    if (src[i] === '\\') { i++; continue; }
    if (src[i] === '`') {
      const end = src.indexOf('`', i + 1);
      if (end > 0) { i = end; continue; }
    }
    if (src.startsWith(d, i)) {
      // ** inside *…*: skip the pair
      if (d.length === 1 && src[i + 1] === d) { i++; continue; }
      return i;
    }
  }
  return -1;
}

export function plainText(delta: Delta): string {
  return delta.map((op) => (typeof op.insert === 'string' ? op.insert : (op.insert.mention.kind === 'user' ? '@' : '') + op.insert.mention.label)).join('');
}

// ---------------------------------------------------------------- blocks

const DIRECTIVES = ['callout', 'toggle', 'file', 'doc', 'tasks', 'image'] as const;

function inlineLines(delta: Delta): string {
  // hard line breaks inside a block render as a trailing backslash
  return renderInline(delta).replace(/\n/g, '\\\n');
}

function renderTableCell(s: string) {
  return s.replace(/\|/g, '\\|').replace(/\n/g, ' ');
}

/** Blocks to Markdown. Every block and mark has a form that parseMarkdown reads back to the same blocks. */
export function renderMarkdown(blocks: Block[]): string {
  const out: string[] = [];
  let numbered = 0;
  const open: number[] = [];   // indents of open toggles
  blocks.forEach((b, i) => {
    const ind = indentOf(b);
    while (open.length && open[open.length - 1] >= ind) {
      const level = open.pop()!;
      out.push('  '.repeat(level) + ':::');
      out.push('');
    }
    const pad = '  '.repeat(ind);
    const prev = blocks[i - 1];
    numbered = b.type === 'numbered' ? (prev?.type === 'numbered' && indentOf(prev) === ind ? numbered + 1 : 1) : 0;
    const listy = ['bullet', 'numbered', 'check'].includes(b.type);
    const next = blocks[i + 1];
    const tight = listy && next && ['bullet', 'numbered', 'check'].includes(next.type);
    switch (b.type) {
      case 'heading': out.push(pad + '#'.repeat(Math.min(3, Math.max(1, Number(b.attrs.level ?? 1)))) + ' ' + inlineLines(b.text)); break;
      case 'paragraph': out.push(pad + (b.text.length ? escapeLineStart(inlineLines(b.text)) : '<br>')); break;
      case 'bullet': out.push(pad + '- ' + inlineLines(b.text)); break;
      case 'numbered': out.push(pad + numbered + '. ' + inlineLines(b.text)); break;
      case 'check': out.push(pad + (b.attrs.checked ? '- [x] ' : '- [ ] ') + inlineLines(b.text)); break;
      case 'quote': out.push(...inlineLines(b.text).split('\n').map((l) => pad + '> ' + l)); break;
      case 'code': {
        const body = (b.text as Op[]).map((o) => (typeof o.insert === 'string' ? o.insert : '')).join('');
        let fence = '```';
        while (body.includes(fence)) fence += '`';
        out.push(pad + fence + String(b.attrs.language ?? ''));
        body.split('\n').forEach((l) => out.push(pad + l));
        out.push(pad + fence);
        break;
      }
      case 'divider': out.push(pad + '---'); break;
      case 'table': {
        const rows = (b.attrs.rows as string[][] | undefined) ?? [['']];
        const cols = Math.max(...rows.map((r) => r.length));
        const row = (r: string[]) => pad + '| ' + Array.from({ length: cols }, (_, c) => renderTableCell(r[c] ?? '')).join(' | ') + ' |';
        out.push(row(rows[0]));
        out.push(pad + '|' + ' --- |'.repeat(cols));
        rows.slice(1).forEach((r) => out.push(row(r)));
        break;
      }
      case 'image': out.push(pad + `![${escapeText(String(b.attrs.alt ?? ''))}](${String(b.attrs.src ?? `attachment:${b.attrs.attachmentId ?? ''}`)})`); break;
      case 'callout': out.push(pad + ':::callout ' + String(b.attrs.icon ?? '💡')); out.push(pad + inlineLines(b.text)); out.push(pad + ':::'); break;
      case 'toggle': out.push(pad + ':::toggle ' + inlineLines(b.text)); open.push(ind); break;
      case 'file': out.push(pad + `:::file ${JSON.stringify({ attachmentId: b.attrs.attachmentId ?? null, name: b.attrs.name ?? '', size: b.attrs.size ?? null })}`); out.push(pad + ':::'); break;
      case 'doc_link': out.push(pad + `:::doc ${JSON.stringify({ project: b.attrs.project ?? null, doc: b.attrs.doc ?? null })}`); out.push(pad + ':::'); break;
      case 'task_list': out.push(pad + `:::tasks ${JSON.stringify(b.attrs.sprint ? { sprint: b.attrs.sprint } : { filter: b.attrs.filter ?? null })}`); out.push(pad + ':::'); break;
    }
    if (b.type !== 'toggle' && !tight) out.push('');
  });
  while (open.length) {
    out.push('  '.repeat(open.pop()!) + ':::');
    out.push('');
  }
  return out.join('\n').replace(/\n{3,}/g, '\n\n').trim() + '\n';
}

function escapeLineStart(s: string): string {
  if (/^(#{1,6} |[-+*] |\d+\. |> |```|---\s*$|:::|\||!\[|<br>)/.test(s)) return '\\' + s;
  return s;
}

/** Markdown to blocks. Anything it does not recognise becomes paragraphs, so no text is ever dropped. */
export function parseMarkdown(md: string): Block[] {
  const lines = md.replace(/\r\n?/g, '\n').replace(/^---\n[\s\S]*?\n---\n/, (fm) => (/^---\n[a-z]+:/i.test(fm) ? '' : fm)).split('\n');
  const blocks: Block[] = [];
  let i = 0;
  const toggles: number[] = [];
  const indentAt = (l: string) => Math.floor((/^ */.exec(l)![0].length) / 2);
  while (i < lines.length) {
    const raw = lines[i];
    if (!raw.trim()) { i++; continue; }
    const ind = indentAt(raw);
    const line = raw.trim();
    const base = toggles.length ? toggles[toggles.length - 1] + 1 : 0;
    const indent = Math.max(ind, 0) + (ind < base ? base - ind : 0);
    const at = (type: BlockType, attrs: Record<string, unknown>, text: Delta) => {
      blocks.push({ type, attrs: indent ? { ...attrs, indent } : attrs, text });
    };
    let m: RegExpExecArray | null;
    if (line === ':::' && toggles.length) { toggles.pop(); i++; continue; }
    if ((m = /^:::(\w+)\s*(.*)$/.exec(line)) && (DIRECTIVES as readonly string[]).includes(m[1])) {
      const kind = m[1];
      const arg = m[2];
      if (kind === 'toggle') {
        at('toggle', {}, parseInline(arg));
        toggles.push(indent);
        i++;
        continue;
      }
      const body: string[] = [];
      i++;
      while (i < lines.length && lines[i].trim() !== ':::') body.push(lines[i++].trim());
      i++;
      const json = (s: string) => { try { return JSON.parse(s) as Record<string, unknown>; } catch { return {}; } };
      if (kind === 'callout') at('callout', { icon: arg || '💡' }, parseInline(joinLines(body)));
      else if (kind === 'file') at('file', json(arg), []);
      else if (kind === 'doc') at('doc_link', json(arg), []);
      else if (kind === 'tasks') at('task_list', json(arg), []);
      continue;
    }
    if ((m = /^(`{3,}|~{3,})(.*)$/.exec(line))) {
      const fence = m[1];
      const body: string[] = [];
      i++;
      const pad = '  '.repeat(ind);
      while (i < lines.length && lines[i].trim() !== fence) body.push(lines[i].startsWith(pad) ? lines[i].slice(pad.length) : lines[i].trimStart()), i++;
      i++;
      at('code', m[2].trim() ? { language: m[2].trim() } : {}, body.length ? [{ insert: body.join('\n') }] : []);
      continue;
    }
    if (/^(-{3,}|\*{3,}|_{3,})$/.test(line)) { at('divider', {}, []); i++; continue; }
    if ((m = /^(#{1,6})\s+(.*)$/.exec(line))) { at('heading', { level: Math.min(3, m[1].length) }, parseInline(m[2].replace(/\s+#+\s*$/, ''))); i++; continue; }
    // an empty item ("- ", "1. ", "- [ ] ") is trimmed to its marker, and is still an item
    if ((m = /^[-*+]\s+\[([ xX])\](?:\s(.*))?$/.exec(line))) { at('check', { checked: m[1] !== ' ' }, parseInline(m[2] ?? '')); i++; continue; }
    if ((m = /^[-*+](?:\s+(.*))?$/.exec(line))) { at('bullet', {}, parseInline(m[1] ?? '')); i++; continue; }
    if ((m = /^\d+[.)](?:\s+(.*))?$/.exec(line))) { at('numbered', {}, parseInline(m[1] ?? '')); i++; continue; }
    if (line.startsWith('>')) {
      const body: string[] = [];
      while (i < lines.length && lines[i].trim().startsWith('>')) body.push(lines[i++].trim().replace(/^>\s?/, ''));
      at('quote', {}, parseInline(joinLines(body)));
      continue;
    }
    if ((m = /^!\[((?:\\.|[^\]])*)\]\(([^)\s]*)\)$/.exec(line))) {
      const src = m[2];
      at('image', src.startsWith('attachment:') ? { attachmentId: src.slice(11) || null, alt: m[1].replace(/\\(.)/g, '$1') } : { src, alt: m[1].replace(/\\(.)/g, '$1') }, []);
      i++;
      continue;
    }
    if (line.startsWith('|') && i + 1 < lines.length && /^\|?\s*:?-{3,}/.test(lines[i + 1].trim())) {
      const cells = (l: string) => l.trim().replace(/^\|/, '').replace(/\|$/, '').split(/(?<!\\)\|/).map((c) => c.trim().replace(/\\\|/g, '|'));
      const rows = [cells(line)];
      i += 2;
      while (i < lines.length && lines[i].trim().startsWith('|')) rows.push(cells(lines[i++]));
      at('table', { rows }, []);
      continue;
    }
    if (line === '<br>' || line === '\\<br>') { at('paragraph', {}, line === '<br>' ? [] : parseInline('<br>')); i++; continue; }
    // a paragraph runs until a blank line or another block: wrapped lines join with a space, and a trailing
    // backslash is a hard line break
    const body = [line];
    i++;
    while (i < lines.length && lines[i].trim() && !startsBlock(lines[i].trim())) body.push(lines[i++].trim());
    at('paragraph', {}, parseInline(joinLines(body)));
  }
  return blocks;
}

/** Lines of one block: a trailing backslash is a hard line break, otherwise wrapped lines join with a space. */
function joinLines(lines: string[]): string {
  let out = '';
  lines.forEach((l, k) => {
    if (k === 0) { out = l; return; }
    out = /(^|[^\\])(\\\\)*\\$/.test(out) ? out.slice(0, -1) + '\n' + l : out + ' ' + l;
  });
  return out;
}

function startsBlock(l: string) {
  return /^(#{1,6} |[-+*] |\d+[.)] |> |```|~~~|---$|:::|\||!\[)/.test(l);
}
