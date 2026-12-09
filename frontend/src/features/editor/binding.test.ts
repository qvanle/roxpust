import { afterEach } from 'vitest';
import { Editor } from '@tiptap/core';
import { Extension } from '@tiptap/core';
import { UndoRedo } from '@tiptap/extensions';
import { TextSelection } from '@tiptap/pm/state';
import * as Y from 'yjs';
import { Binding, REMOTE_META, blockIds } from './binding';
import { SCHEMA, setBlock } from './schema';
import { REMOTE, SyncClient, b64, type Meta, type Reply, type Structure } from './sync';

/** A SyncClient with no socket: it records what would be sent, and the test plays the server. */
class FakeClient extends SyncClient {
  sent: Structure[] = [];
  replies: ((r: Reply) => void)[] = [];
  constructor() {
    super('ws://test');
    this.canEdit = true;
  }
  override send(msg: Structure): Promise<Reply> {
    this.sent.push(msg);
    return new Promise((resolve) => this.replies.push(resolve));
  }
  override flushText() {}
  /** The server's first snapshot. */
  open(blocks: { id: string; text: string }[]) {
    blocks.forEach((b, i) => {
      const doc = new Y.Doc();
      doc.getText('t').insert(0, b.text);
      Y.applyUpdate(this.doc(b.id), Y.encodeStateAsUpdate(doc), REMOTE);
      this.metas.set(b.id, { id: b.id, parentId: null, sortKey: String.fromCharCode(86 + i), type: 'paragraph', attrs: {}, version: 0 });
    });
    this.on.snapshot?.([...this.metas.values()], [], true);
  }
  text(id: string) {
    return this.doc(id).getText('t').toString();
  }
}

const A = '018c0000-0000-7000-8000-00000000000a';
const B = '018c0000-0000-7000-8000-00000000000b';

/** Every editor made here is destroyed after its test, so no ProseMirror timer outlives jsdom. */
const editors: Editor[] = [];
afterEach(() => { editors.splice(0).forEach((e) => e.destroy()); });

function setup(blocks = [{ id: A, text: 'hello world' }, { id: B, text: 'second' }]) {
  const client = new FakeClient();
  const editor = new Editor({ extensions: [...SCHEMA, UndoRedo, Extension.create({ name: 'ids', addProseMirrorPlugins: () => [blockIds] })] });
  editors.push(editor);
  const binding = new Binding(editor, client);
  editor.on('transaction', ({ transaction }) => {
    if (transaction.docChanged && !transaction.getMeta(REMOTE_META)) binding.local(transaction.before, editor.state.doc);
  });
  client.open(blocks);
  return { client, editor, binding };
}

const texts = (e: Editor) => { const out: string[] = []; e.state.doc.forEach((n) => out.push(n.textContent)); return out; };
const cursor = (e: Editor, pos: number) => e.view.dispatch(e.state.tr.setSelection(TextSelection.create(e.state.doc, pos)));

describe('Binding', () => {
  it('loads the snapshot in sort-key order', () => {
    const { editor } = setup();
    expect(texts(editor)).toEqual(['hello world', 'second']);
  });

  it('typing changes only that block\'s Y.Text, and sends no structure', () => {
    const { editor, client } = setup();
    cursor(editor, 6);   // after "hello"
    editor.commands.insertContent(',');
    expect(client.text(A)).toBe('hello, world');
    expect(client.text(B)).toBe('second');
    expect(client.sent).toEqual([]);
  });

  it('Enter in the middle sends one split and shows it at once (F4); the ack reconciles typing made meanwhile', () => {
    const { editor, client } = setup();
    cursor(editor, 7);   // after "hello "
    editor.commands.splitBlock();
    expect(texts(editor)).toEqual(['hello ', 'world', 'second']);
    expect(client.sent).toHaveLength(1);
    const split = client.sent[0];
    expect(split.type).toBe('split');
    expect(split.id).toBe(A);
    const newId = String(split.newId);
    // typed into the new block before the ack: buffered, not sent as text for an unknown block
    editor.commands.insertContent('big ');
    expect(texts(editor)).toEqual(['hello ', 'big world', 'second']);
    // the server's split: A loses its tail, the new block gets it
    const server = new Y.Doc();
    Y.applyUpdate(server, Y.encodeStateAsUpdate(client.doc(A)));
    const before = Y.encodeStateVector(server);
    server.getText('t').delete(6, 5);
    const tail = new Y.Doc();
    tail.getText('t').insert(0, 'world');
    const metas: Meta[] = [
      { id: A, parentId: null, sortKey: 'V', type: 'paragraph', attrs: {}, version: 1 },
      { id: newId, parentId: null, sortKey: 'VV', type: 'paragraph', attrs: {}, version: 0 },
    ];
    client.replies[0]({ type: 'ack', cid: 'c1', effect: { op: 'split', blocks: metas,
      states: { [newId]: b64(Y.encodeStateAsUpdate(tail)) }, updates: [{ id: A, update: b64(Y.encodeStateAsUpdate(server, before)) }] } });
    return Promise.resolve().then(() => {
      expect(client.text(A)).toBe('hello ');
      expect(client.text(newId)).toBe('big world');
      expect(texts(editor)).toEqual(['hello ', 'big world', 'second']);
    });
  });

  it('Backspace at the start of a block sends one join into the block before', () => {
    const { editor, client } = setup();
    cursor(editor, 13 + 1);   // start of "second"
    editor.commands.joinBackward();
    expect(texts(editor)).toEqual(['hello worldsecond']);
    expect(client.sent).toHaveLength(1);
    expect(client.sent[0]).toMatchObject({ type: 'join', id: B, intoId: A, version: 0, intoVersion: 0 });
  });

  it('others\' text arrives as steps: the cursor stays where it was, and undo covers only my change', () => {
    const { editor, client } = setup();
    cursor(editor, 12);   // end of "hello world"
    editor.commands.insertContent('!');
    expect(texts(editor)[0]).toBe('hello world!');
    // another editor types at the start of the same block
    const other = new Y.Doc();
    Y.applyUpdate(other, Y.encodeStateAsUpdate(client.doc(A)));
    const sv = Y.encodeStateVector(other);
    other.getText('t').insert(0, 'Oh, ');
    Y.applyUpdate(client.doc(A), Y.encodeStateAsUpdate(other, sv), REMOTE);
    expect(texts(editor)[0]).toBe('Oh, hello world!');
    expect(editor.state.selection.from).toBe(12 + 4 + 1);
    editor.commands.undo();
    expect(texts(editor)[0]).toBe('Oh, hello world');
    expect(client.text(A)).toBe('Oh, hello world');
  });

  it('a new block typed at the end is one insert with its text, after the block before', () => {
    const { editor, client } = setup();
    cursor(editor, editor.state.doc.content.size - 1);
    editor.commands.splitBlock();
    editor.commands.insertContent('third');
    expect(client.sent[0]).toMatchObject({ type: 'insert', afterId: B, blockType: 'paragraph' });
    expect(texts(editor)).toEqual(['hello world', 'second', 'third']);
  });

  it('opening an empty doc sends nothing; the first keystroke inserts its first block', () => {
    const { editor, client } = setup([]);
    expect(texts(editor)).toEqual(['']);
    expect(client.sent).toEqual([]);
    cursor(editor, 1);
    editor.commands.insertContent('Hi');
    expect(client.sent).toHaveLength(1);
    expect(client.sent[0]).toMatchObject({ type: 'insert', afterId: null, blockType: 'paragraph' });
    expect(typeof client.sent[0].text).toBe('string');
  });

  it('a block turned into a heading sends attrs with the type and level', () => {
    const { editor, client } = setup();
    cursor(editor, 1);
    setBlock(editor, 'heading', { level: 2 });
    expect(client.sent.some((m) => m.type === 'attrs' && (m.patch as Record<string, unknown>).type === 'heading' && (m.patch as Record<string, unknown>).level === 2)).toBe(true);
  });
});
