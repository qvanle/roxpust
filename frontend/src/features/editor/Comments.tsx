// Comment threads beside the editor (FR-2.4.6 to FR-2.4.9). A thread on selected text is anchored by Yjs relative
// positions in its block, so it follows the words while anyone types; its words are highlighted in the doc. A thread
// whose words were deleted shows as detached. Guests comment, reply and resolve.
import { useEffect, useRef, useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import type { Editor } from '@tiptap/core';
import { Plugin, PluginKey, type EditorState } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';
import * as Y from 'yjs';
import { api } from '../../api/client';
import { call, message, type Schemas } from '../../api/call';
import { formatDate } from '../../app/projects';
import { Button } from '../../components/Button';
import { Pill } from '../../components/Pill';
import { useToast } from '../../components/Toast';
import { b64, unb64, type SyncClient } from './sync';
import s from './Editor.module.css';

export type Thread = Schemas['CommentThread'];

export const threadKeys = (key: string, doc: string) => [key, 'doc', 'threads', doc] as const;

export function useThreads(key: string, doc: string, enabled = true) {
  return useQuery({
    queryKey: threadKeys(key, doc),
    queryFn: () => call(api.GET('/v1/projects/{key}/docs/{doc}/threads', { params: { path: { key, doc } } })).then((d) => d.items),
    enabled,
  });
}

/** Where an anchor is now in the editor: [from, to) in document positions, or null when its words are gone. */
export function anchorRange(state: EditorState, a: NonNullable<Thread['anchor']>, client: SyncClient): [number, number] | null {
  let out: [number, number] | null = null;
  state.doc.forEach((node, pos) => {
    if (out || node.attrs.id !== a.blockId || !node.isTextblock) return;
    const doc = client.doc(a.blockId);
    const at = (r: string) => Y.createAbsolutePositionFromRelativePosition(Y.decodeRelativePosition(unb64(r)), doc)?.index ?? -1;
    const start = at(a.start);
    const end = at(a.end);
    if (start >= 0 && end > start) out = [pos + 1 + Math.min(start, node.content.size), pos + 1 + Math.min(end, node.content.size)];
  });
  return out;
}

/** The selected text as a new anchor: within its first block, as Yjs relative positions (works in a read-only doc too). */
export function selectionAnchor(editor: Editor, client: SyncClient): { anchor: NonNullable<Thread['anchor']>; quote: string } | null {
  let { from, to } = editor.state.selection;
  if (from === to) {
    const sel = window.getSelection();
    if (!sel || sel.isCollapsed || !editor.view.dom.contains(sel.anchorNode)) return null;
    try {
      const a = editor.view.posAtDOM(sel.anchorNode!, sel.anchorOffset);
      const f = editor.view.posAtDOM(sel.focusNode!, sel.focusOffset);
      [from, to] = a < f ? [a, f] : [f, a];
    } catch {
      return null;
    }
  }
  const $from = editor.state.doc.resolve(from);
  if ($from.depth < 1 || !$from.parent.isTextblock) return null;
  const blockStart = $from.start(1);
  const blockEnd = blockStart + $from.parent.content.size;
  const end = Math.min(to, blockEnd);
  if (end <= from) return null;
  const id = String($from.node(1).attrs.id);
  const t = client.doc(id).getText('t');
  const rel = (i: number) => b64(Y.encodeRelativePosition(Y.createRelativePositionFromTypeIndex(t, i)));
  return {
    anchor: { blockId: id, start: rel(from - blockStart), end: rel(end - blockStart) },
    quote: editor.state.doc.textBetween(from, end, ' ', '￼'),
  };
}

export const commentsKey = new PluginKey('rox-comments');

/** Highlights the words of every open thread; redrawn on each change. */
export function commentsPlugin(threads: () => Thread[], client: SyncClient, active: () => string | null) {
  return new Plugin({
    key: commentsKey,
    props: {
      decorations(state) {
        const decos: Decoration[] = [];
        for (const th of threads()) {
          if (th.state !== 'open' || !th.anchor) continue;
          const r = anchorRange(state, th.anchor, client);
          if (r) decos.push(Decoration.inline(r[0], r[1], { class: th.id === active() ? 'rx-comment rx-comment-on' : 'rx-comment', 'data-thread': th.id }));
        }
        return DecorationSet.create(state.doc, decos);
      },
    },
  });
}

/** A comment's Markdown as plain text, with mentions shown as @name. */
const plain = (md: string) => md.replace(/@\[([^\]]*)\]\((?:user|doc|story):[^)]+\)/g, '@$1');

type Props = {
  projectKey: string;
  docId: string;
  editor: Editor | null;
  client: SyncClient;
  canComment: boolean;
  threads: Thread[];
  active: string | null;
  setActive: (id: string | null) => void;
  draft: Draft | null;
  setDraft: (d: Draft | null) => void;
  onClose: () => void;
};

type Draft = { anchor?: NonNullable<Thread['anchor']>; quote?: string };

/** Writing a new thread, on chosen words or on the whole doc. */
export function Composer({ projectKey, docId, draft, setDraft, onCreated }: {
  projectKey: string; docId: string; draft: Draft; setDraft: (d: Draft | null) => void; onCreated: (id: string) => void;
}) {
  const qc = useQueryClient();
  const toast = useToast();
  const [body, setBody] = useState('');
  const create = useMutation({
    mutationFn: () => call(api.POST('/v1/projects/{key}/docs/{doc}/threads', { params: { path: { key: projectKey, doc: docId } }, body: { body, anchor: draft.anchor, quote: draft.quote } })),
    onSuccess: (th) => { setDraft(null); setBody(''); onCreated(th.id); void qc.invalidateQueries({ queryKey: threadKeys(projectKey, docId) }); },
    onError: (e) => toast(message(e), 'error'),
  });
  return (
    <form className={s.thread} onSubmit={(e) => { e.preventDefault(); if (body.trim()) create.mutate(); }}>
      {draft.quote ? <blockquote className={s.quote}>{draft.quote}</blockquote> : <p className="muted">On the whole doc</p>}
      <textarea aria-label="New comment" value={body} onChange={(e) => setBody(e.target.value)} rows={3} autoFocus
        onKeyDown={(e) => { if (e.key === 'Escape') { e.preventDefault(); setDraft(null); } if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) e.currentTarget.form?.requestSubmit(); }} />
      <div className={s.threadActions}>
        <Button size="sm" variant="primary" type="submit" disabled={!body.trim() || create.isPending}>Comment</Button>
        <Button size="sm" variant="ghost" onClick={() => setDraft(null)}>Cancel</Button>
      </div>
    </form>
  );
}

/** Every thread of the doc, opened from the toolbar: whole-doc comments, detached ones, and the resolved. */
export function CommentsPanel({ projectKey, docId, editor, client, canComment, threads, active, setActive, draft, setDraft, onClose }: Props) {
  // each thread's words (and whether they are still there) follow the doc as anyone types
  const [, setTick] = useState(0);
  useEffect(() => {
    if (!editor) return;
    let t: ReturnType<typeof setTimeout> | undefined;
    const changed = () => { clearTimeout(t); t = setTimeout(() => setTick((x) => x + 1), 150); };
    editor.on('update', changed);
    return () => { clearTimeout(t); editor.off('update', changed); };
  }, [editor]);
  const open = threads.filter((t) => t.state !== 'resolved');
  const resolved = threads.filter((t) => t.state === 'resolved');

  return (
    <aside className={s.comments} aria-label="Comments" onKeyDown={(e) => { if (e.key === 'Escape' && !e.defaultPrevented) onClose(); }}>
      <div className={s.commentsHead}>
        <h2>Comments</h2>
        {canComment && !draft && <Button size="sm" variant="ghost" onClick={() => setDraft({})}>Comment on doc</Button>}
        <Button size="sm" variant="ghost" aria-label="Close comments" title="Close (Esc)" onClick={onClose}>✕</Button>
      </div>
      {draft && <Composer projectKey={projectKey} docId={docId} draft={draft} setDraft={setDraft} onCreated={setActive} />}
      {open.length === 0 && !draft && <p className={s.muted}>No open comments</p>}
      {open.map((th) => <ThreadCard key={th.id} th={th} projectKey={projectKey} docId={docId} editor={editor} client={client}
        canComment={canComment} active={active === th.id} onFocus={() => setActive(th.id)} />)}
      {resolved.length > 0 && (
        <details className={s.resolved}>
          <summary>Resolved ({resolved.length})</summary>
          <section aria-label="Resolved">
            {resolved.map((th) => <ThreadCard key={th.id} th={th} projectKey={projectKey} docId={docId} editor={editor} client={client}
              canComment={canComment} active={active === th.id} onFocus={() => setActive(th.id)} />)}
          </section>
        </details>
      )}
    </aside>
  );
}

export function ThreadCard({ th, projectKey, docId, editor, client, canComment, active, onFocus }: {
  th: Thread; projectKey: string; docId: string; editor: Editor | null; client: SyncClient; canComment: boolean; active: boolean; onFocus: () => void;
}) {
  const qc = useQueryClient();
  const toast = useToast();
  const [reply, setReply] = useState('');
  const ref = useRef<HTMLElement>(null);
  const path = { key: projectKey, doc: docId, thread: th.id };
  const done = () => qc.invalidateQueries({ queryKey: threadKeys(projectKey, docId) });
  const send = useMutation({
    mutationFn: () => call(api.POST('/v1/projects/{key}/docs/{doc}/threads/{thread}/comments', { params: { path }, body: { body: reply } })),
    onSuccess: () => { setReply(''); void done(); },
    onError: (e) => toast(message(e), 'error'),
  });
  const resolve = useMutation({
    mutationFn: (to: boolean) => call(api.POST(to ? '/v1/projects/{key}/docs/{doc}/threads/{thread}/resolve' : '/v1/projects/{key}/docs/{doc}/threads/{thread}/reopen', { params: { path } })),
    onSuccess: () => void done(),
    onError: (e) => toast(message(e), 'error'),
  });
  useEffect(() => { if (active) ref.current?.scrollIntoView({ block: 'nearest' }); }, [active]);
  // the words as they are now, or detached when they were deleted
  const range = editor && th.anchor ? anchorRange(editor.state, th.anchor, client) : null;
  const detached = th.state === 'detached' || (th.state === 'open' && !!th.anchor && !!editor && !range);
  const words = range && editor ? editor.state.doc.textBetween(range[0], range[1], ' ', '￼') : th.quote;
  return (
    <article ref={ref} className={`${s.thread} ${active ? s.threadOn : ''}`} aria-label={`Thread: ${th.quote ?? 'whole doc'}`} onClick={onFocus}>
      <div className={s.threadMeta}>
        {th.anchor ? <blockquote className={s.quote}>{words}</blockquote> : <span className={s.muted}>On the whole doc</span>}
        {detached && <Pill tone="amber">Detached</Pill>}
        {th.state === 'resolved' && <Pill tone="green">Resolved</Pill>}
      </div>
      <ol className={s.commentList}>
        {th.comments.map((c) => (
          <li key={c.id}>
            <strong>{c.author.displayName}</strong> <span className={s.muted}>{formatDate(c.createdAt, true)}{c.viaToken ? ` via token ${c.viaToken}` : ''}</span>
            <p>{plain(c.bodyMd)}</p>
          </li>
        ))}
      </ol>
      {canComment && th.state !== 'resolved' && (
        <form onSubmit={(e) => { e.preventDefault(); if (reply.trim()) send.mutate(); }}>
          <textarea aria-label="Reply" value={reply} onChange={(e) => setReply(e.target.value)} rows={2}
            onKeyDown={(e) => { if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) e.currentTarget.form?.requestSubmit(); }} />
          <div className={s.threadActions}>
            <Button size="sm" type="submit" disabled={!reply.trim() || send.isPending}>Reply</Button>
            <Button size="sm" variant="ghost" onClick={() => resolve.mutate(true)}>Resolve</Button>
          </div>
        </form>
      )}
      {canComment && th.state === 'resolved' && (
        <div className={s.threadActions}><Button size="sm" variant="ghost" onClick={() => resolve.mutate(false)}>Reopen</Button></div>
      )}
    </article>
  );
}
