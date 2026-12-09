import { useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { useQuery } from '@tanstack/react-query';
import { Extension, type Editor as TEditor } from '@tiptap/core';
import { EditorContent, ReactNodeViewRenderer, useEditor } from '@tiptap/react';
import { Placeholder, UndoRedo } from '@tiptap/extensions';
import { api } from '../../api/client';
import { call } from '../../api/call';
import { useMyProjects } from '../../app/projects';
import { Button } from '../../components/Button';
import { Dialog } from '../../components/Dialog';
import f from '../../components/Form.module.css';
import { parseMarkdown } from '@rox/markdown';
import { Fragment, Slice } from '@tiptap/pm/model';
import { useDocTree } from '../wiki/api';
import { useStorySearch } from '../task/api';
import { uploadFile } from '../files/api';
import { message } from '../../api/call';
import { nodeFor } from './model';
import { Binding, REMOTE_META, blockIds } from './binding';
import { SCHEMA, DocLink, Divider, File, Image, MentionNode, Table, TaskList, setBlock } from './schema';
import { SyncClient, type Presence, type Status } from './sync';
import { colorOf, presencePlugin, spotOf, type Peer } from './presence';
import * as store from './store';
import { useMe } from '../../app/me';
import { useSearchParams } from 'react-router';
import type { EditorView } from '@tiptap/pm/view';
import type { PluginKey } from '@tiptap/pm/state';
import { CommentsPanel, Composer, ThreadCard, commentsKey, commentsPlugin, selectionAnchor, useThreads, type Thread } from './Comments';
import { DividerView, DocLinkView, EditorContext, FileView, ImageView, MentionView, TableView, TaskListView } from './views';
import s from './Editor.module.css';

type Item = { label: string; keywords: string; run: (e: TEditor) => void };

/** The block menu (FR-2.3.3): every block of FR-2.3.1, filtered as the user types after "/". */
function blockItems(openDocLink: () => void): Item[] {
  const set = (type: string, data: Record<string, unknown> = {}) => (e: TEditor) => setBlock(e, type, data);
  return [
    { label: 'Text', keywords: 'paragraph text plain', run: set('paragraph') },
    { label: 'Heading 1', keywords: 'h1 heading title', run: set('heading', { level: 1 }) },
    { label: 'Heading 2', keywords: 'h2 heading', run: set('heading', { level: 2 }) },
    { label: 'Heading 3', keywords: 'h3 heading', run: set('heading', { level: 3 }) },
    { label: 'Bulleted list', keywords: 'bullet list ul', run: set('bullet') },
    { label: 'Numbered list', keywords: 'numbered list ol', run: set('numbered') },
    { label: 'Check list', keywords: 'check todo task box', run: set('check', { checked: false }) },
    { label: 'Quote', keywords: 'quote blockquote', run: set('quote') },
    { label: 'Code', keywords: 'code snippet pre', run: set('code', { language: '' }) },
    { label: 'Table', keywords: 'table grid tab', run: set('table', { rows: [['', ''], ['', '']] }) },
    { label: 'Divider', keywords: 'divider line hr rule', run: set('divider') },
    { label: 'Callout', keywords: 'callout note info', run: set('callout', { icon: '💡' }) },
    { label: 'Toggle', keywords: 'toggle collapse details', run: set('toggle') },
    { label: 'Image', keywords: 'image picture photo', run: set('image', { attachmentId: null, alt: '' }) },
    { label: 'File', keywords: 'file attachment upload', run: set('file', { attachmentId: null, name: '' }) },
    { label: 'Doc link', keywords: 'doc link page embed card', run: () => openDocLink() },
    { label: 'Task list', keywords: 'task list stories filter', run: set('task_list', {}) },
  ];
}

type Trigger = { kind: '/' | '@'; query: string; from: number; to: number; top: number; left: number };

/** The "/" or "@" being typed just before the cursor, if any. */
function triggerAt(e: TEditor): Omit<Trigger, 'top' | 'left'> | null {
  const { $from, empty } = e.state.selection;
  if (!empty || $from.parent.type.name === 'code_block') return null;
  const before = $from.parent.textBetween(0, $from.parentOffset, undefined, '￼');
  const m = /(?:^|\s)(\/)([^/@\n]{0,30})$/.exec(before) ?? /(?:^|\s)(@)([^\s/@]{0,30})$/.exec(before);
  if (!m) return null;
  const len = m[2].length + 1;
  return { kind: m[1] as '/' | '@', query: m[2], from: $from.pos - len, to: $from.pos };
}

const PEER_TTL = 30_000;
const HEARTBEAT = 10_000;

/** `owner` is a doc by default; a story's description uses the same editor over the same socket (FR-3.6.2). */
/** `barTarget`: where the people, save state and Comments go (the doc page's own toolbar); without it they sit above the text. */
export type DocEditorProps = { projectKey: string; docId: string; editable: boolean; canComment?: boolean; owner?: 'doc' | 'story'; barTarget?: HTMLElement | null };

/**
 * A decorations-only redraw. ProseMirror reads a selection change from the DOM a moment after it happens; a redraw
 * in that gap would write its older selection back over the user's (a held Shift+Arrow lost a step). So the pending
 * DOM changes are read first.
 */
function redrawView(view: EditorView, meta: string | PluginKey) {
  (view as unknown as { domObserver?: { flush(): void } }).domObserver?.flush();
  view.dispatch(view.state.tr.setMeta(meta, true));
}

/**
 * The block editor for one doc. A restore elsewhere (FR-2.5.4) replaces the doc's blocks; the editor then starts
 * again from the server, dropping its local copy.
 */
export function DocEditor(props: DocEditorProps) {
  const [epoch, setEpoch] = useState(0);
  const [restored, setRestored] = useState(false);
  return (
    <>
      {restored && (
        <div className={s.gone} role="status">
          This doc was restored to an earlier version, so it was reloaded.
          <Button size="sm" variant="ghost" onClick={() => setRestored(false)}>Dismiss</Button>
        </div>
      )}
      <LiveEditor key={epoch} {...props} onReset={() => { setRestored(true); setEpoch((e) => e + 1); }} />
    </>
  );
}

/** The live editor: per-block Yjs through the sync socket (FR-2.3, TD-4). */
function LiveEditor({ projectKey, docId, editable, canComment = false, owner = 'doc', barTarget, onReset }: DocEditorProps & { onReset: () => void }) {
  const [status, setStatus] = useState<Status>('connecting');
  const [pending, setPending] = useState(0);
  const [canEdit, setCanEdit] = useState(false);
  const [fatal, setFatal] = useState<string | null>(null);
  const [uploadError, setUploadError] = useState('');
  // set once the editor exists: uploads dropped or pasted files, then puts a block for each where they landed
  const filesRef = useRef<(files: File[], at?: number) => void>(() => {});
  const [gone, setGone] = useState<{ id: string; by: string | null } | null>(null);
  const [trigger, setTrigger] = useState<Trigger | null>(null);
  const [active, setActive] = useState(0);
  const [dismissed, setDismissed] = useState<string | null>(null);
  const [docLinkOpen, setDocLinkOpen] = useState(false);
  const [linkOpen, setLinkOpen] = useState(false);
  const [headings, setHeadings] = useState<{ pos: number; level: number; text: string }[]>([]);
  const members = useQuery({
    queryKey: [projectKey, 'member'],
    queryFn: () => call(api.GET('/v1/projects/{key}/members', { params: { path: { key: projectKey } } })).then((d) => d.items),
    staleTime: 60_000,
  });
  const tree = useDocTree(projectKey);
  const me = useMe();
  const peersRef = useRef(new Map<string, Peer>());
  const [peers, setPeers] = useState<Peer[]>([]);
  // comments: threads beside the doc, their words highlighted; ?thread= opens one (FR-2.4.6 to FR-2.4.9)
  const threads = useThreads(projectKey, docId, owner === 'doc');
  const threadsRef = useRef<Thread[]>([]);
  threadsRef.current = threads.data ?? [];
  const [params, setParams] = useSearchParams();
  const [activeThread, setActiveThread] = useState<string | null>(params.get('thread'));
  const activeRef = useRef(activeThread);
  activeRef.current = activeThread;
  const [draft, setDraft] = useState<{ anchor?: NonNullable<Thread['anchor']>; quote?: string } | null>(null);
  // one column: comments float over the doc. Selected words offer "Comment"; a highlight shows its thread on hover
  // (a click pins it); the toolbar's Comments list holds whole-doc, detached and resolved threads.
  const [listOpen, setListOpen] = useState(false);
  const [hoverId, setHoverId] = useState<string | null>(null);
  const [bubble, setBubble] = useState<{ top: number; left: number } | null>(null);
  const [draftAt, setDraftAt] = useState<{ top: number; left: number } | null>(null);
  const [cardAt, setCardAt] = useState<{ top: number; left: number } | null>(null);
  const [layoutTick, setLayoutTick] = useState(0);
  const boxRef = useRef<HTMLDivElement>(null);
  const cardRef = useRef<HTMLDivElement>(null);
  const shownRef = useRef(false);
  const hideTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const menuRef = useRef<{ items: Item[] | MentionChoice[]; trigger: Trigger | null; active: number }>({ items: [], trigger: null, active: 0 });

  const client = useMemo(() => {
    const base = import.meta.env.BASE_URL.replace(/\/$/, '');
    const proto = location.protocol === 'https:' ? 'wss' : 'ws';
    return new SyncClient(`${proto}://${location.host}${base}/api/v1/sync?project=${encodeURIComponent(projectKey)}&${owner}=${encodeURIComponent(docId)}`);
  }, [projectKey, docId, owner]);

  const editor = useEditor({
    extensions: [
      ...SCHEMA.filter((x) => ![Divider, Table, Image, File, DocLink, TaskList, MentionNode].includes(x as never)),
      Divider.extend({ addNodeView: () => ReactNodeViewRenderer(DividerView) }),
      Table.extend({ addNodeView: () => ReactNodeViewRenderer(TableView) }),
      Image.extend({ addNodeView: () => ReactNodeViewRenderer(ImageView) }),
      File.extend({ addNodeView: () => ReactNodeViewRenderer(FileView) }),
      DocLink.extend({ addNodeView: () => ReactNodeViewRenderer(DocLinkView) }),
      TaskList.extend({ addNodeView: () => ReactNodeViewRenderer(TaskListView) }),
      MentionNode.extend({ addNodeView: () => ReactNodeViewRenderer(MentionView, { as: 'span' }) }),
      UndoRedo,
      Placeholder.configure({ placeholder: 'Type / for blocks, @ to mention' }),
      Extension.create({ name: 'roxPlugins', addProseMirrorPlugins: () => [blockIds, presencePlugin(() => [...peersRef.current.values()], client),
        commentsPlugin(() => threadsRef.current, client, () => activeRef.current)] }),
    ],
    editable: false,
    editorProps: {
      attributes: { class: s.prose, 'aria-label': 'Doc content', role: 'textbox', 'aria-multiline': 'true', 'aria-description': 'Tab indents. Press Escape, then Tab, to leave the editor.' },
      // Markdown in the clipboard becomes blocks (FR-2.3.6); HTML goes through the schema's parse rules
      handlePaste: (view, ev) => {
        const pasted = [...(ev.clipboardData?.files ?? [])];
        if (pasted.length) { filesRef.current(pasted); return true; }
        const text = ev.clipboardData?.getData('text/plain') ?? '';
        if (ev.clipboardData?.getData('text/html') || !looksLikeMarkdown(text) || view.state.selection.$from.parent.type.name === 'code_block') return false;
        const nodes = parseMarkdown(text).map((b) => nodeFor(view.state.schema, b.type, '', b.attrs, b.text));
        if (!nodes.length) return false;
        view.dispatch(view.state.tr.replaceSelection(new Slice(Fragment.fromArray(nodes), 1, 1)).scrollIntoView());
        return true;
      },
      // files dropped on the doc attach to it: images inline, others as cards (FR-2.7.5)
      handleDrop: (view, ev, _slice, moved) => {
        const dropped = [...((ev as DragEvent).dataTransfer?.files ?? [])];
        if (moved || !dropped.length) return false;
        ev.preventDefault();
        const at = view.posAtCoords({ left: (ev as DragEvent).clientX, top: (ev as DragEvent).clientY })?.pos;
        filesRef.current(dropped, at);
        return true;
      },
      handleClick: (_view, _pos, ev) => {
        const id = (ev.target as HTMLElement | null)?.closest?.('[data-thread]')?.getAttribute('data-thread');
        setActiveThread(id ?? null);
        return false;
      },
      handleKeyDown: (_view, ev) => {
        const m = menuRef.current;
        if ((ev.metaKey || ev.ctrlKey) && ev.key.toLowerCase() === 'k') { ev.preventDefault(); setLinkOpen(true); return true; }
        if (!m.trigger || !m.items.length) return false;
        if (ev.key === 'ArrowDown') { setActive((a) => (a + 1) % m.items.length); return true; }
        if (ev.key === 'ArrowUp') { setActive((a) => (a - 1 + m.items.length) % m.items.length); return true; }
        if (ev.key === 'Escape') { setDismissed(`${m.trigger.from}:${m.trigger.query}`); setTrigger(null); return true; }
        if (ev.key === 'Enter' || ev.key === 'Tab') { choose(m.active); return true; }
        return false;
      },
    },
  }, [client]);

  filesRef.current = (files, at) => {
    if (!editor || !editor.isEditable) return;
    setUploadError('');
    for (const file of files) {
      uploadFile(projectKey, owner, docId, file).then((a) => {
        const image = a.mime.startsWith('image/') && a.mime !== 'image/svg+xml';
        const node = nodeFor(editor.state.schema, image ? 'image' : 'file', '',
          image ? { attachmentId: a.id, alt: a.name } : { attachmentId: a.id, name: a.name, size: a.size }, []);
        const { state } = editor;
        let pos = Math.min(at ?? state.selection.from, state.doc.content.size);
        const $p = state.doc.resolve(pos);
        pos = $p.depth >= 1 ? $p.after(1) : pos;
        editor.view.dispatch(state.tr.insert(pos, node).scrollIntoView());
      }).catch((e) => setUploadError(`${file.name}: ${message(e)}`));
    }
  };

  // the binding and the socket live as long as the editor; IndexedDB keeps the doc for offline (FR-2.4.3, FR-2.4.4)
  const bindingRef = useRef<Binding | null>(null);
  const userId = me.data?.id;
  useEffect(() => {
    if (!editor || !userId) return;
    let stop = false;
    let dropped = false;   // after a reset nothing local is kept
    let cleanup = () => {};
    const key = `${userId}/${projectKey}/${docId}`;
    void store.load(key).then((saved) => {
      if (stop) return;
      if (saved) { client.restore(saved); setCanEdit(saved.canEdit); }
      const redraw = () => { setPeers([...peersRef.current.values()]); redrawView(editor.view, 'rox-presence-redraw'); };
      const sendSpot = () => {
        const { anchor, head } = editor.state.selection;
        const a = spotOf(editor.state.doc, anchor, client);
        const h = spotOf(editor.state.doc, head, client);
        client.sendPresence(a && h && editor.isFocused ? { anchor: a, head: h } : null);
      };
      Object.assign(client.on, {
        ready: (can: boolean) => { setCanEdit(can); editor.setEditable(can && editable); },
        status: (st: Status, n: number) => { setStatus(st); setPending(n); if (st === 'online') sendSpot(); },
        fatal: (code: string) => setFatal(code),
        changed: store.debounce(() => { if (!dropped) void store.save(key, client.saved()); }, 300),
        reset: () => {
          dropped = true;
          client.close();
          void store.remove(key).then(onReset);
        },
        presence: (p: Presence) => {
          if (p.gone) peersRef.current.delete(p.origin);
          else {
            const known = peersRef.current.has(p.origin);
            const name = (p.user && namesRef.current(p.user)) || p.handle;
            peersRef.current.set(p.origin, { origin: p.origin, user: p.user, name, color: colorOf(p.user), at: p.at, seen: Date.now() });
            if (!known) sendSpot();   // a newcomer learns where I am at once
          }
          redraw();
        },
      });
      const binding = new Binding(editor, client, { gone: (id, by) => setGone({ id, by }) });
      bindingRef.current = binding;
      const onTr = ({ transaction }: { transaction: import('@tiptap/pm/state').Transaction }) => {
        if (!transaction.docChanged || transaction.getMeta(REMOTE_META)) return;
        binding.local(transaction.before, editor.state.doc);
      };
      let last = 0;
      let trailing: ReturnType<typeof setTimeout> | null = null;
      const onSel = () => {
        const wait = 100 - (Date.now() - last);
        if (trailing) return;
        trailing = setTimeout(() => { trailing = null; last = Date.now(); sendSpot(); }, Math.max(0, wait));
      };
      const beat = setInterval(() => {
        sendSpot();
        let dropped = false;
        for (const [o, p] of peersRef.current) if (Date.now() - p.seen > PEER_TTL) { peersRef.current.delete(o); dropped = true; }
        if (dropped) redraw();
      }, HEARTBEAT);
      editor.on('transaction', onTr);
      editor.on('selectionUpdate', onSel);
      editor.on('focus', onSel);
      editor.on('blur', onSel);
      const online = () => client.networkChanged(true);
      const offline = () => client.networkChanged(false);
      const leaving = () => { if (dropped) return; client.flushText(); void store.save(key, client.saved()); };
      window.addEventListener('online', online);
      window.addEventListener('offline', offline);
      window.addEventListener('pagehide', leaving);
      client.connect();
      cleanup = () => {
        window.removeEventListener('online', online);
        window.removeEventListener('offline', offline);
        window.removeEventListener('pagehide', leaving);
        clearInterval(beat);
        if (trailing) clearTimeout(trailing);
        editor.off('transaction', onTr);
        editor.off('selectionUpdate', onSel);
        editor.off('focus', onSel);
        editor.off('blur', onSel);
        if (!dropped) void store.save(key, client.saved());
        client.close();
      };
    });
    return () => { stop = true; cleanup(); };
  }, [editor, client, userId]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => { editor?.setEditable(canEdit && editable); }, [editor, canEdit, editable]);

  // highlights follow the threads and the open one
  useEffect(() => {
    if (editor && !editor.isDestroyed) redrawView(editor.view, commentsKey);
  }, [editor, threads.data, activeThread]);
  useEffect(() => {
    const want = params.get('thread');
    if (want && want !== activeThread) setActiveThread(want);
  }, [params]); // eslint-disable-line react-hooks/exhaustive-deps
  const focusThread = (id: string | null) => {
    setActiveThread(id);
    if (params.get('thread') && params.get('thread') !== id) { params.delete('thread'); setParams(params, { replace: true }); }
  };
  const openThreads = (threads.data ?? []).filter((th) => th.state !== 'resolved').length;
  const place = (rect: { left: number; bottom: number }) => {
    const box = boxRef.current!.getBoundingClientRect();
    return { top: rect.bottom - box.top + 8, left: Math.max(0, Math.min(rect.left - box.left, box.width - 340)) };
  };
  const startComment = () => {
    if (!editor) return;
    const a = selectionAnchor(editor, client);
    if (!a) { setListOpen(true); setDraft({}); return; }
    setDraftAt(place(editor.view.coordsAtPos(editor.state.selection.to)));
    setBubble(null);
    setDraft(a);
  };
  const hideSoon = () => {
    clearTimeout(hideTimer.current);
    hideTimer.current = setTimeout(() => { if (!cardRef.current?.contains(document.activeElement)) setHoverId(null); }, 300);
  };
  // "Comment" over selected words
  useEffect(() => {
    if (!editor || owner !== 'doc' || !canComment) return;
    const update = () => {
      const { from, empty } = editor.state.selection;
      if (empty || !boxRef.current || !selectionAnchor(editor, client)) { setBubble(null); return; }
      const at = editor.view.coordsAtPos(from);
      const box = boxRef.current.getBoundingClientRect();
      setBubble({ top: at.top - box.top - 38, left: Math.max(0, Math.min(at.left - box.left, box.width - 100)) });
    };
    editor.on('selectionUpdate', update);
    return () => { editor.off('selectionUpdate', update); };
  }, [editor, owner, canComment, client]);
  // a highlight shows its thread while the pointer is on it or on the card
  useEffect(() => {
    if (!editor) return;
    const dom = editor.view.dom;
    const over = (e: MouseEvent) => {
      const id = (e.target as HTMLElement | null)?.closest?.('[data-thread]')?.getAttribute('data-thread');
      if (id) { clearTimeout(hideTimer.current); setHoverId(id); }
    };
    const out = (e: MouseEvent) => { if ((e.target as HTMLElement | null)?.closest?.('[data-thread]')) hideSoon(); };
    // only a card on screen follows the text as it moves; no re-render otherwise
    const relayout = () => { if (shownRef.current) setLayoutTick((x) => x + 1); };
    dom.addEventListener('mouseover', over);
    dom.addEventListener('mouseout', out);
    editor.on('update', relayout);
    window.addEventListener('resize', relayout);
    return () => { dom.removeEventListener('mouseover', over); dom.removeEventListener('mouseout', out); editor.off('update', relayout); window.removeEventListener('resize', relayout); };
  }, [editor]); // eslint-disable-line react-hooks/exhaustive-deps
  const shownId = activeThread ?? hoverId;
  const shown = (threads.data ?? []).find((th) => th.id === shownId && th.state === 'open' && th.anchor) ?? null;
  shownRef.current = !!shown;
  useEffect(() => {
    const el = shown && editor && !editor.isDestroyed ? editor.view.dom.querySelector(`[data-thread="${shown.id}"]`) : null;
    setCardAt(el && boxRef.current ? place(el.getBoundingClientRect()) : null);
  }, [shown?.id, editor, threads.data, layoutTick]); // eslint-disable-line react-hooks/exhaustive-deps
  // a pinned card closes on a click anywhere outside it and its words
  useEffect(() => {
    if (!activeThread || !cardAt) return;
    const down = (e: MouseEvent) => {
      const el = e.target as HTMLElement | null;
      if (cardRef.current?.contains(el) || el?.closest?.('[data-thread]') || el?.closest?.('[aria-label="Comments"]')) return;
      setHoverId(null);
      focusThread(null);
    };
    document.addEventListener('mousedown', down);
    return () => document.removeEventListener('mousedown', down);
  }, [activeThread, cardAt]); // eslint-disable-line react-hooks/exhaustive-deps
  // a thread opened by link that has no words in the doc is found in the list
  useEffect(() => {
    const th = (threads.data ?? []).find((x) => x.id === activeThread);
    if (th && (!th.anchor || th.state !== 'open')) setListOpen(true);
  }, [activeThread, threads.data]);

  // menus and the table of contents follow the doc and the cursor
  useEffect(() => {
    if (!editor) return;
    const update = () => {
      const t = editor.isEditable ? triggerAt(editor) : null;
      // a menu closed with Esc stays closed until its query changes
      if (dismissed && (!t || `${t.from}:${t.query}` !== dismissed)) setDismissed(null);
      if (t && `${t.from}:${t.query}` !== dismissed) {
        const c = editor.view.coordsAtPos(t.from);
        const box = editor.view.dom.getBoundingClientRect();
        setTrigger((old) => {
          if (!old || old.query !== t.query || old.kind !== t.kind) setActive(0);
          return { ...t, top: c.bottom - box.top + 4, left: c.left - box.left };
        });
      } else setTrigger(null);
      const hs: { pos: number; level: number; text: string }[] = [];
      editor.state.doc.forEach((n, pos) => { if (n.type.name === 'heading') hs.push({ pos, level: Number(n.attrs.data?.level ?? 1), text: n.textContent }); });
      setHeadings((old) => (JSON.stringify(old) === JSON.stringify(hs) ? old : hs));
    };
    editor.on('update', update);
    editor.on('selectionUpdate', update);
    update();
    return () => { editor.off('update', update); editor.off('selectionUpdate', update); };
  }, [editor, dismissed]);

  const userName = (id: string) => members.data?.find((m) => m.user.id === id)?.user.displayName;
  const namesRef = useRef(userName);
  namesRef.current = userName;
  const docTitle = (id: string) => { const d = tree.data?.items.find((n) => n.id === id); return d ? { title: d.title, slug: d.slug } : undefined; };

  const storySearch = useStorySearch(projectKey, trigger?.kind === '@' ? trigger.query : '', trigger?.kind === '@');
  const items: Item[] | MentionChoice[] = !trigger ? [] : trigger.kind === '/'
    ? blockItems(() => setDocLinkOpen(true)).filter((i) => !trigger.query || `${i.label} ${i.keywords}`.toLowerCase().includes(trigger.query.toLowerCase()))
    : mentionChoices(trigger.query, members.data ?? [], tree.data?.items ?? [], storySearch.data ?? []);
  menuRef.current = { items, trigger, active };

  function choose(i: number) {
    const m = menuRef.current;
    if (!editor || !m.trigger) return;
    const item = m.items[i];
    if (!item) return;
    editor.chain().focus().deleteRange({ from: m.trigger.from, to: m.trigger.to }).run();
    setTrigger(null);
    if ('run' in item) item.run(editor);
    else editor.chain().focus().insertContent([{ type: 'mention', attrs: { kind: item.kind, id: item.id, label: item.label } }, { type: 'text', text: ' ' }]).run();
  }

  const statusLabel = fatal ? fatalLabel(fatal) : status === 'offline' ? 'Offline' : status === 'connecting' ? 'Connecting…' : pending ? 'Saving…' : 'Saved';

  return (
    <EditorContext.Provider value={{ projectKey, userName, docTitle, owner: { type: owner, id: docId } }}>
      <div className={s.wrap}>
        {(() => {
          const bar = (
            <div className={barTarget ? s.barInline : s.bar}>
              <ul className={s.people} aria-label="People in this doc">
                {me.data && <li title={`${me.data.displayName} (you)`} style={{ background: colorOf(me.data.id) }}>{initials(me.data.displayName)}</li>}
                {dedupe(peers.filter((p) => p.user !== me.data?.id)).map((p) => {
                  const name = (p.user && userName(p.user)) ?? p.name;
                  return <li key={p.origin} title={name} style={{ background: p.color }}>{initials(name)}</li>;
                })}
              </ul>
              <span role="status" aria-live="polite" className={`${s.state} ${status === 'offline' || fatal ? s.warn : ''}`}>
                <span aria-hidden="true" className={s.stateDot} data-state={fatal ? 'warn' : status === 'online' && !pending ? 'ok' : 'busy'} />{statusLabel}
              </span>
              {!canEdit && status === 'online' && <span className={s.muted}>Read-only</span>}
              {owner === 'doc' && (
                <button type="button" className={s.iconBtn} aria-expanded={listOpen} onClick={() => setListOpen((o) => !o)} title="All comments on this doc"
                  aria-label={`Comments${openThreads > 0 ? `, ${openThreads} open` : ''}`}>
                  <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M21 12a8 8 0 0 1-11.6 7.1L4 20l1-4.6A8 8 0 1 1 21 12z" /></svg>
                  {openThreads > 0 && <span aria-hidden="true">{openThreads}</span>}
                </button>
              )}
              {owner === 'doc' && listOpen && (
                <CommentsPanel projectKey={projectKey} docId={docId} editor={editor} client={client} canComment={canComment}
                  threads={threads.data ?? []} active={activeThread} setActive={focusThread} draft={draft?.anchor ? null : draft} setDraft={setDraft}
                  onClose={() => { if (!draft?.anchor) setDraft(null); setListOpen(false); }} />
              )}
            </div>
          );
          return barTarget ? createPortal(bar, barTarget) : bar;
        })()}
        {uploadError && (
          <div className={s.gone} role="alert">
            {uploadError}
            <Button size="sm" variant="ghost" onClick={() => setUploadError('')}>Dismiss</Button>
          </div>
        )}
        {gone && (
          <div className={s.gone} role="alert">
            A block you were typing in was deleted{gone.by ? ` by ${userName(gone.by) ?? 'someone'}` : ''}. Your text was kept.
            <Button size="sm" onClick={() => { bindingRef.current?.restore(gone.id); setGone(null); }}>Restore</Button>
            <Button size="sm" variant="ghost" onClick={() => setGone(null)}>Dismiss</Button>
          </div>
        )}
        <div className={s.body}>
          <div className={s.editor} ref={boxRef}>
            <EditorContent editor={editor} />
            {bubble && !draft && (
              <div className={s.bubble} style={{ top: bubble.top, left: bubble.left }}>
                <Button size="sm" variant="primary" onMouseDown={(e) => e.preventDefault()} onClick={startComment}
                  title="Comment on the selected text">Comment</Button>
              </div>
            )}
            {draft?.anchor && draftAt && (
              <div className={s.pop} style={{ top: draftAt.top, left: draftAt.left }} role="dialog" aria-label="New comment">
                <Composer projectKey={projectKey} docId={docId} draft={draft} setDraft={setDraft} onCreated={focusThread} />
              </div>
            )}
            {shown && cardAt && !draft?.anchor && (
              <div ref={cardRef} className={s.pop} style={{ top: cardAt.top, left: cardAt.left }} role="dialog" aria-label="Comment thread"
                onMouseEnter={() => clearTimeout(hideTimer.current)} onMouseLeave={hideSoon}
                onKeyDown={(e) => { if (e.key === 'Escape' && !e.defaultPrevented) { setHoverId(null); focusThread(null); } }}>
                <ThreadCard th={shown} projectKey={projectKey} docId={docId} editor={editor} client={client} canComment={canComment}
                  active={activeThread === shown.id} onFocus={() => focusThread(shown.id)} />
              </div>
            )}
            {trigger && items.length > 0 && (
              <ul role="listbox" aria-label={trigger.kind === '/' ? 'Insert block' : 'Mention'} className={s.menu}
                style={{ top: trigger.top, left: trigger.left }}>
                {items.map((it, i) => (
                  <li key={'run' in it ? it.label : `${it.kind}:${it.id}`} role="option" aria-selected={i === active}
                    className={i === active ? s.on : undefined} onMouseDown={(e) => { e.preventDefault(); choose(i); }}>
                    {'run' in it ? it.label : <>{it.kind === 'user' ? '@' : it.kind === 'story' ? '☑ ' : '📄 '}{it.label}{it.hint && <span className={s.muted}> {it.hint}</span>}</>}
                  </li>
                ))}
              </ul>
            )}
          </div>
          {headings.length > 3 && (
            <nav aria-label="Table of contents" className={s.toc}>
              <ol>
                {headings.map((h) => (
                  <li key={h.pos} style={{ paddingLeft: (h.level - 1) * 12 }}>
                    <button type="button" onClick={() => {
                      const dom = editor?.view.nodeDOM(h.pos) as HTMLElement | null;
                      dom?.scrollIntoView({ behavior: 'smooth', block: 'start' });
                    }}>{h.text || 'Untitled'}</button>
                  </li>
                ))}
              </ol>
            </nav>
          )}

        </div>
      </div>
      {docLinkOpen && editor && <DocLinkDialog projectKey={projectKey} onClose={() => setDocLinkOpen(false)}
        onPick={(project, doc) => { setDocLinkOpen(false); setBlock(editor, 'doc_link', { project, doc }); }} />}
      {linkOpen && editor && <LinkDialog editor={editor} onClose={() => setLinkOpen(false)} />}
    </EditorContext.Provider>
  );
}

/** Text worth reading as Markdown: several lines, or one with block or inline syntax. */
function looksLikeMarkdown(t: string) {
  return /^(#{1,3} |[-*] |\d+[.)] |> |```|\||- \[[ x]\] )/m.test(t) || /\*\*[^*]+\*\*|\[[^\]]+\]\([^)]+\)/.test(t);
}

const initials = (name: string) => name.split(/\s+/).filter(Boolean).slice(0, 2).map((w) => w[0]!.toUpperCase()).join('') || '?';

/** One avatar per person, even with several tabs open. */
const dedupe = (ps: Peer[]) => [...new Map(ps.map((p) => [p.user ?? p.origin, p])).values()];

function fatalLabel(code: string) {
  if (code === 'role.forbidden') return 'You no longer have access';
  if (code === 'owner.gone') return 'This doc is no longer available';
  if (code === 'too_many_sockets') return 'Too many docs open; close some tabs';
  return 'Disconnected';
}

type MentionChoice = { kind: 'user' | 'doc' | 'story'; id: string; label: string; hint?: string };

/** The @ picker (FR-2.3.4): members, then docs, then stories by ID or title (FR-3.1, FR-2.6.7). */
function mentionChoices(q: string, members: { user: { id: string; displayName: string; handle: string } }[], docs: { id: string; title: string }[],
  stories: { id: string; ref: string; title: string }[]): MentionChoice[] {
  const k = q.toLowerCase();
  const people = members.filter((m) => !k || m.user.displayName.toLowerCase().includes(k) || m.user.handle.toLowerCase().includes(k))
    .slice(0, 6).map((m) => ({ kind: 'user' as const, id: m.user.id, label: m.user.displayName, hint: `@${m.user.handle}` }));
  const pages = docs.filter((d) => !k || d.title.toLowerCase().includes(k)).slice(0, 6).map((d) => ({ kind: 'doc' as const, id: d.id, label: d.title }));
  const tasks = stories.slice(0, 6).map((st) => ({ kind: 'story' as const, id: st.id, label: st.title, hint: st.ref }));
  return [...people, ...pages, ...tasks];
}

/** Doc link (FR-2.3.7): a doc from this project or any other the user is in. */
function DocLinkDialog({ projectKey, onClose, onPick }: { projectKey: string; onClose: () => void; onPick: (project: string, doc: string) => void }) {
  const projects = useMyProjects();
  const [project, setProject] = useState(projectKey);
  const tree = useDocTree(project);
  const [doc, setDoc] = useState('');
  return (
    <Dialog open title="Insert a doc link" onClose={onClose} footer={<>
      <Button onClick={onClose}>Cancel</Button>
      <Button variant="primary" disabled={!doc} onClick={() => onPick(project, doc)}>Insert</Button>
    </>}>
      <div className={f.field}>
        <label className={f.label} htmlFor="dl-project">Project</label>
        <select id="dl-project" className={f.select} value={project} onChange={(e) => { setProject(e.target.value); setDoc(''); }}>
          {(projects.data ?? []).filter((p) => p.state === 'active').map((p) => <option key={p.key} value={p.key}>{p.name}</option>)}
        </select>
      </div>
      <div className={f.field} style={{ marginTop: 12 }}>
        <label className={f.label} htmlFor="dl-doc">Doc</label>
        <select id="dl-doc" className={f.select} value={doc} onChange={(e) => setDoc(e.target.value)}>
          <option value="">Choose a doc</option>
          {(tree.data?.items ?? []).map((d) => <option key={d.id} value={d.id}>{d.title}</option>)}
        </select>
      </div>
    </Dialog>
  );
}

/** Add or change a link on the selection with the keyboard (Mod-K, FR-2.3.12). */
function LinkDialog({ editor, onClose }: { editor: TEditor; onClose: () => void }) {
  const current = editor.getAttributes('link').href as string | undefined;
  const [href, setHref] = useState(current ?? 'https://');
  const apply = () => {
    const chain = editor.chain().focus().extendMarkRange('link');
    if (href.trim() && href.trim() !== 'https://') chain.setMark('link', { href: href.trim() }).run();
    else chain.unsetMark('link').run();
    onClose();
  };
  return (
    <Dialog open title="Link" onClose={() => { onClose(); editor.commands.focus(); }} footer={<>
      <Button onClick={() => { onClose(); editor.commands.focus(); }}>Cancel</Button>
      <Button variant="primary" type="submit" form="link-form">Apply</Button>
    </>}>
      <form id="link-form" onSubmit={(e) => { e.preventDefault(); apply(); }}>
        <label className={f.label} htmlFor="link-href">URL</label>
        <input id="link-href" className={f.input} value={href} onChange={(e) => setHref(e.target.value)} onFocus={(e) => e.target.select()} autoFocus />
      </form>
    </Dialog>
  );
}
