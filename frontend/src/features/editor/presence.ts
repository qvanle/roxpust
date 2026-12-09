// Others' cursors and selections (FR-2.4.2). A spot is a block id plus a Yjs relative position in its text, so it
// stays on the same character while anyone types; it is drawn as ProseMirror decorations in the person's colour.
import type { Node as PMNode } from '@tiptap/pm/model';
import { Plugin, PluginKey, type EditorState } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';
import * as Y from 'yjs';
import { b64, unb64, type Spot, type SyncClient } from './sync';

export type Peer = { origin: string; user: string | null; name: string; color: string; at?: { anchor: Spot; head: Spot }; seen: number };

export const presenceKey = new PluginKey('rox-presence');

const COLORS = ['#e11d48', '#2563eb', '#16a34a', '#d97706', '#7c3aed', '#0891b2', '#db2777', '#65a30d'];

/** A person's colour, the same in every browser. */
export function colorOf(id: string | null): string {
  let h = 0;
  for (const c of id ?? '') h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return COLORS[h % COLORS.length];
}

/** Where a document position is, as a spot that survives others' typing. */
export function spotOf(doc: PMNode, pos: number, client: SyncClient): Spot | null {
  const $p = doc.resolve(Math.min(pos, doc.content.size));
  if ($p.depth < 1) {
    const after = $p.nodeAfter ?? $p.nodeBefore;
    return after ? { b: String(after.attrs.id), p: null } : null;
  }
  const node = $p.node(1);
  const id = String(node.attrs.id);
  if (!node.isTextblock) return { b: id, p: null };
  const offset = pos - $p.before(1) - 1;
  const rel = Y.createRelativePositionFromTypeIndex(client.doc(id).getText('t'), offset);
  return { b: id, p: b64(Y.encodeRelativePosition(rel)) };
}

/** A spot back to a document position now, or null when its block is gone. */
export function posOf(state: EditorState, s: Spot, client: SyncClient): number | null {
  let out: number | null = null;
  state.doc.forEach((node, pos) => {
    if (out !== null || node.attrs.id !== s.b) return;
    if (!node.isTextblock || !s.p) { out = pos; return; }
    const abs = Y.createAbsolutePositionFromRelativePosition(Y.decodeRelativePosition(unb64(s.p)), client.doc(s.b));
    out = pos + 1 + Math.min(abs?.index ?? 0, node.content.size);
  });
  return out;
}

function caret(peer: Peer) {
  const el = document.createElement('span');
  el.className = 'rx-caret';
  el.style.borderColor = peer.color;
  el.setAttribute('aria-hidden', 'true');
  // the name is drawn by CSS from data-name, so it is never part of the doc's text, a copy or a screen reader's reading
  el.dataset.name = peer.name;
  el.style.setProperty('--peer', peer.color);
  return el;
}

/** Draws every peer's caret, with their name, and their selection; redrawn when told (meta) or the doc changes. */
export function presencePlugin(peers: () => Peer[], client: SyncClient) {
  return new Plugin({
    key: presenceKey,
    props: {
      decorations(state) {
        const decos: Decoration[] = [];
        for (const peer of peers()) {
          if (!peer.at) continue;
          const head = posOf(state, peer.at.head, client);
          const anchor = posOf(state, peer.at.anchor, client);
          if (head === null) continue;
          if (anchor !== null && anchor !== head) {
            const [from, to] = anchor < head ? [anchor, head] : [head, anchor];
            decos.push(Decoration.inline(from, to, { class: 'rx-remote-sel', style: `background: ${peer.color}33` }));
          }
          decos.push(Decoration.widget(head, () => caret(peer), { key: `caret-${peer.origin}-${peer.name}-${peer.color}`, side: -1 }));
        }
        return DecorationSet.create(state.doc, decos);
      },
    },
  });
}
