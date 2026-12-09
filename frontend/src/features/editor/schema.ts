// The editor's ProseMirror schema (FR-2.3.1, FR-2.3.2) as TipTap extensions. Every top-level node is one block
// with `id` (its block id) and `data` (its attributes as the server stores them: level, indent, checked, language…).
import { Extension, InputRule, Mark, Node, mergeAttributes, type Editor } from '@tiptap/core';
import { Plugin, TextSelection } from '@tiptap/pm/state';
import type { Node as PMNode } from '@tiptap/pm/model';
import { pmName } from './model';

const blockAttrs = {
  id: { default: null, rendered: false },
  data: { default: {}, rendered: false, keepOnSplit: false },
};

const indentOf = (n: PMNode) => Number((n.attrs.data as Record<string, unknown>)?.indent ?? 0);
const dataOf = (n: PMNode) => (n.attrs.data ?? {}) as Record<string, unknown>;

function blockDom(n: PMNode, tag: string, extra: Record<string, string> = {}): [string, Record<string, string>, 0] {
  return [tag, mergeAttributes({ 'data-block': n.type.name, style: `--indent:${indentOf(n)}` }, extra), 0];
}

export const Doc = Node.create({ name: 'doc', topNode: true, content: 'block+' });
export const Text = Node.create({ name: 'text', group: 'inline' });

function textBlock(name: string, tag: string, parse: { tag: string; getAttrs?: (el: HTMLElement) => Record<string, unknown> | false }[],
  render?: (n: PMNode) => ReturnType<typeof blockDom>) {
  return Node.create({
    name,
    group: 'block',
    content: 'inline*',
    defining: true,
    addAttributes: () => blockAttrs,
    parseHTML: () => parse.map((p) => ({ tag: p.tag, getAttrs: (el: HTMLElement) => (p.getAttrs ? (p.getAttrs(el) === false ? false : { data: p.getAttrs(el) }) : null) })),
    renderHTML: ({ node }) => (render ? render(node) : blockDom(node, tag)),
  });
}

export const Paragraph = textBlock('paragraph', 'p', [{ tag: 'p' }]);
export const Heading = textBlock('heading', 'h2', [1, 2, 3].map((l) => ({ tag: `h${l}`, getAttrs: () => ({ level: l }) })),
  (n) => blockDom(n, `h${Math.min(3, Math.max(1, Number(dataOf(n).level ?? 1)))}`));
export const Bullet = textBlock('bullet', 'div', [{ tag: 'ul > li', getAttrs: () => ({}) }], (n) => blockDom(n, 'div', { role: 'listitem', class: 'rx-bullet' }));
export const Numbered = textBlock('numbered', 'div', [{ tag: 'ol > li', getAttrs: () => ({}) }], (n) => blockDom(n, 'div', { role: 'listitem', class: 'rx-numbered' }));
export const Quote = textBlock('quote', 'blockquote', [{ tag: 'blockquote' }]);
export const Callout = textBlock('callout', 'div', [{ tag: 'aside' }], (n) => blockDom(n, 'aside', { class: 'rx-callout', 'data-icon': String(dataOf(n).icon ?? '💡') }));
export const Toggle = textBlock('toggle', 'div', [{ tag: 'details > summary' }], (n) => blockDom(n, 'div', { class: 'rx-toggle' }));

export const Code = Node.create({
  name: 'code_block',
  group: 'block',
  content: 'text*',
  marks: '',
  code: true,
  defining: true,
  addAttributes: () => blockAttrs,
  parseHTML: () => [{ tag: 'pre', preserveWhitespace: 'full' as const }],
  renderHTML: ({ node }) => ['pre', { 'data-block': 'code', 'data-language': String(dataOf(node).language ?? ''), style: `--indent:${indentOf(node)}` }, ['code', 0]],
});

/** A check-list item; its box is a real checkbox the keyboard can reach (FR-2.3.12). */
export const Check = Node.create({
  name: 'check',
  group: 'block',
  content: 'inline*',
  defining: true,
  addAttributes: () => blockAttrs,
  parseHTML: () => [{ tag: 'li[data-checked]', getAttrs: (el: HTMLElement) => ({ data: { checked: el.dataset.checked === 'true' } }) }],
  renderHTML: ({ node }) => blockDom(node, 'div', { role: 'listitem', class: 'rx-check', 'data-checked': String(!!dataOf(node).checked) }),
  addNodeView: () => ({ node, editor, getPos }) => {
    const dom = document.createElement('div');
    dom.className = 'rx-check';
    dom.setAttribute('role', 'listitem');
    dom.dataset.block = 'check';
    const box = document.createElement('input');
    box.type = 'checkbox';
    box.contentEditable = 'false';
    box.setAttribute('aria-label', 'Done');
    const text = document.createElement('div');
    text.className = 'rx-check-text';
    const sync = (n: PMNode) => {
      box.checked = !!dataOf(n).checked;
      dom.dataset.checked = String(box.checked);
      dom.style.setProperty('--indent', String(indentOf(n)));
    };
    sync(node);
    box.addEventListener('change', () => {
      const pos = typeof getPos === 'function' ? getPos() : undefined;
      if (pos === undefined || !editor.isEditable) { sync(node); return; }
      const cur = editor.state.doc.nodeAt(pos);
      if (!cur) return;
      editor.view.dispatch(editor.state.tr.setNodeMarkup(pos, undefined, { ...cur.attrs, data: { ...dataOf(cur), checked: box.checked } }));
    });
    dom.append(box, text);
    return {
      dom,
      contentDOM: text,
      update: (n: PMNode) => { if (n.type.name !== 'check') return false; node = n; sync(n); return true; },
      ignoreMutation: (m: MutationRecord | { type: string; target: unknown }) => m.target === box,
      stopEvent: (e: Event) => e.target === box,
    };
  },
});

/** Blocks with no text: their content is their attributes (FR-2.3.1, FR-2.3.7, FR-2.3.8). Their views come from the editor. */
function atomBlock(name: string, parse: string[] = []) {
  return Node.create({
    name,
    group: 'block',
    atom: true,
    selectable: true,
    draggable: false,
    addAttributes: () => blockAttrs,
    parseHTML: () => parse.map((tag) => ({ tag })),
    renderHTML: ({ node }) => ['div', { 'data-block': name, style: `--indent:${indentOf(node)}` }],
  });
}

export const Divider = atomBlock('divider', ['hr']);
export const Table = atomBlock('table');
export const Image = atomBlock('image');
export const File = atomBlock('file');
export const DocLink = atomBlock('doc_link');
export const TaskList = atomBlock('task_list');

/** An @ chip: a member, doc or story. Its label is looked up live, so it follows renames (FR-2.3.4). */
export const MentionNode = Node.create({
  name: 'mention',
  group: 'inline',
  inline: true,
  atom: true,
  selectable: true,
  addAttributes: () => ({ kind: { default: 'user' }, id: { default: '' }, label: { default: '' } }),
  parseHTML: () => [{ tag: 'span[data-mention]', getAttrs: (el: HTMLElement) => ({ kind: el.dataset.kind, id: el.dataset.id, label: el.textContent?.replace(/^@/, '') }) }],
  renderHTML: ({ node }) => ['span', { 'data-mention': '', 'data-kind': node.attrs.kind, 'data-id': node.attrs.id, class: 'rx-mention' }, `@${node.attrs.label}`],
  renderText: ({ node }) => `@${node.attrs.label}`,
});

function simpleMark(name: string, tag: string, parse: string[]) {
  return Mark.create({
    name,
    parseHTML: () => parse.map((t) => ({ tag: t })),
    renderHTML: () => [tag, 0],
  });
}

export const Bold = simpleMark('bold', 'strong', ['strong', 'b']);
export const Italic = simpleMark('italic', 'em', ['em', 'i']);
export const Strike = simpleMark('strike', 's', ['s', 'del', 'strike']);
export const InlineCode = Mark.create({ name: 'code', excludes: '_', code: true, parseHTML: () => [{ tag: 'code' }], renderHTML: () => ['code', 0] });
export const Highlight = simpleMark('highlight', 'mark', ['mark']);
export const Link = Mark.create({
  name: 'link',
  inclusive: false,
  addAttributes: () => ({ href: { default: '' } }),
  parseHTML: () => [{ tag: 'a[href]', getAttrs: (el: HTMLElement) => ({ href: el.getAttribute('href') }) }],
  renderHTML: ({ mark }) => ['a', { href: mark.attrs.href, rel: 'noopener noreferrer nofollow', target: '_blank' }, 0],
});

/** Changes the block at the cursor: type and attributes, keeping its id and indent. */
export function setBlock(editor: Editor, type: string, data: Record<string, unknown> = {}) {
  const { state } = editor;
  const $from = state.selection.$from;
  const pos = $from.before(1);
  const node = state.doc.nodeAt(pos);
  if (!node) return false;
  const nt = state.schema.nodes[pmName(type)];
  const keep = { indent: dataOf(node).indent };
  const attrs = { id: node.attrs.id, data: Object.fromEntries(Object.entries({ ...keep, ...data }).filter(([, v]) => v !== undefined && v !== 0)) };
  if (nt.isTextblock) {
    editor.view.dispatch(state.tr.setBlockType(pos, pos + node.nodeSize, nt, attrs));
  } else {
    // an atom replaces an empty block, or goes after the current one; the cursor moves to a fresh paragraph
    const atom = nt.create({ id: null, data });
    const tr = state.tr;
    let at: number;
    if (node.content.size === 0) {
      tr.replaceWith(pos, pos + node.nodeSize, atom);
      at = pos + atom.nodeSize;
    } else {
      at = pos + node.nodeSize;
      tr.insert(at, atom);
      at += atom.nodeSize;
    }
    tr.insert(at, state.schema.nodes.paragraph.create({ id: null, data: {} }));
    tr.setSelection(TextSelection.create(tr.doc, at + 1));
    editor.view.dispatch(tr.scrollIntoView());
  }
  return true;
}

/** Markdown shortcuts typed at the start of a block (FR-2.3.5). */
function blockRule(find: RegExp, type: string, data: (m: RegExpMatchArray) => Record<string, unknown> = () => ({})) {
  return new InputRule({
    find,
    handler: ({ state, range, match }) => {
      const $from = state.doc.resolve(range.from);
      if ($from.depth !== 1 || $from.parent.type.name === 'code_block') return null;
      const node = $from.parent;
      const tr = state.tr.delete(range.from, range.to);
      const pos = $from.before(1);
      const nt = state.schema.nodes[pmName(type)];
      const base = { indent: dataOf(node).indent };
      if (nt.isTextblock) {
        tr.setBlockType(pos, pos + tr.doc.nodeAt(pos)!.nodeSize, nt, { id: node.attrs.id, data: clean({ ...base, ...data(match) }) });
      } else {
        const cur = tr.doc.nodeAt(pos)!;
        tr.replaceWith(pos, pos + cur.nodeSize, [nt.create({ id: node.attrs.id, data: clean(base) }), state.schema.nodes.paragraph.create({ id: null, data: {} }, cur.content)]);
        tr.setSelection(TextSelection.create(tr.doc, pos + 2));
      }
    },
  });
}

const clean = (d: Record<string, unknown>) => Object.fromEntries(Object.entries(d).filter(([, v]) => v !== undefined && v !== 0 && v !== null));

export const Shortcuts = Extension.create<Record<string, never>, { released: boolean }>({
  name: 'roxShortcuts',
  // Tab indents inside the editor; Esc releases it, so the next Tab or Shift+Tab leaves the editor (WCAG 2.1.2, no
  // keyboard trap). A second Esc is left to the page, e.g. to close the story drawer.
  addStorage: () => ({ released: false }),
  addProseMirrorPlugins() {
    const storage = this.storage;
    return [new Plugin({
      props: {
        handleKeyDown: (_view, e) => {
          if (e.key !== 'Escape' && e.key !== 'Tab' && e.key !== 'Shift') storage.released = false;
          return false;
        },
        handleDOMEvents: { blur: () => { storage.released = false; return false; } },
      },
    })];
  },
  addInputRules: () => [
    blockRule(/^(#{1,3})\s$/, 'heading', (m) => ({ level: m[1].length })),
    blockRule(/^[-*]\s$/, 'bullet'),
    blockRule(/^1[.)]\s$/, 'numbered'),
    blockRule(/^\[( |x)?\]\s$/, 'check', (m) => ({ checked: m[1] === 'x' })),
    blockRule(/^>\s$/, 'quote'),
    blockRule(/^```$/, 'code'),
    blockRule(/^---$/, 'divider'),
  ],
  addKeyboardShortcuts() {
    const storage = this.storage;
    const indent = (by: number) => () => {
      if (storage.released) { storage.released = false; return false; }   // the browser moves focus on
      const { state } = this.editor;
      const pos = state.selection.$from.before(1);
      const node = state.doc.nodeAt(pos);
      if (!node) return false;
      const next = Math.max(0, Math.min(6, indentOf(node) + by));
      if (next === indentOf(node)) return true;
      this.editor.view.dispatch(state.tr.setNodeMarkup(pos, undefined, { ...node.attrs, data: clean({ ...dataOf(node), indent: next }) }));
      return true;
    };
    const listOut = () => {
      // Enter or Backspace on an empty list item or quote ends it: back to a plain paragraph
      const { state } = this.editor;
      const $from = state.selection.$from;
      const node = $from.parent;
      if ($from.depth !== 1 || node.content.size !== 0 || !['bullet', 'numbered', 'check', 'quote', 'callout', 'toggle', 'heading'].includes(node.type.name)) return false;
      const pos = $from.before(1);
      this.editor.view.dispatch(state.tr.setBlockType(pos, pos + node.nodeSize, state.schema.nodes.paragraph, { id: node.attrs.id, data: clean({ indent: indentOf(node) }) }));
      return true;
    };
    return {
      // the last block being code: ArrowDown at its end leaves it for a new paragraph
      ArrowDown: () => {
        const { state } = this.editor;
        const { $from, empty } = state.selection;
        if (!empty || $from.parent.type.name !== 'code_block' || $from.parentOffset !== $from.parent.content.size) return false;
        if ($from.after(1) !== state.doc.content.size) return false;
        const tr = state.tr.insert(state.doc.content.size, state.schema.nodes.paragraph.create({ id: null, data: {} }));
        tr.setSelection(TextSelection.create(tr.doc, tr.doc.content.size - 1));
        this.editor.view.dispatch(tr.scrollIntoView());
        return true;
      },
      Escape: () => {
        if (storage.released) return false;
        storage.released = true;
        return true;
      },
      Tab: indent(1),
      'Shift-Tab': indent(-1),
      Enter: listOut,
      Backspace: () => {
        const { $from, empty } = this.editor.state.selection;
        if (!empty || $from.parentOffset !== 0) return false;
        return listOut();
      },
      'Mod-b': () => this.editor.commands.toggleMark('bold'),
      'Mod-i': () => this.editor.commands.toggleMark('italic'),
      'Mod-Shift-x': () => this.editor.commands.toggleMark('strike'),
      'Mod-e': () => this.editor.commands.toggleMark('code'),
      'Mod-Shift-h': () => this.editor.commands.toggleMark('highlight'),
    };
  },
});

/** Inline mark shortcuts: **bold**, _italic_, ~~strike~~, `code`, ==highlight== (FR-2.3.5). */
export const MarkShortcuts = Extension.create({
  name: 'roxMarkShortcuts',
  addInputRules() {
    const rule = (find: RegExp, mark: string) => new InputRule({
      find,
      handler: ({ state, range, match }) => {
        const inner = match[2];
        const start = range.from + (match[1]?.length ?? 0);
        const tr = state.tr.replaceWith(start, range.to, state.schema.text(inner, [state.schema.marks[mark].create()]));
        tr.removeStoredMark(state.schema.marks[mark]);
      },
    });
    return [
      rule(/(^|\s)\*\*([^*]+)\*\*$/, 'bold'),
      rule(/(^|\s)_([^_]+)_$/, 'italic'),
      rule(/(^|\s)~~([^~]+)~~$/, 'strike'),
      rule(/(^|\s)`([^`]+)`$/, 'code'),
      rule(/(^|\s)==([^=]+)==$/, 'highlight'),
    ];
  },
});

export const SCHEMA = [Doc, Text, Paragraph, Heading, Bullet, Numbered, Check, Quote, Code, Callout, Toggle, Divider, Table, Image, File,
  DocLink, TaskList, MentionNode, Bold, Italic, Strike, InlineCode, Highlight, Link, Shortcuts, MarkShortcuts];
