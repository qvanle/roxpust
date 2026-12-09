import * as Y from 'yjs';
import { bytesToUuid, diffDelta, lis, uuidToBytes, uuidv7, type Delta } from './model';

/** Applies the diff to a Y.Text holding `before` and returns what it then holds. */
function roundTrip(before: Delta, after: Delta) {
  const doc = new Y.Doc();
  const t = doc.getText('t');
  t.applyDelta(before);
  t.applyDelta(diffDelta(before, after));
  return t.toDelta();
}

describe('diffDelta', () => {
  it('turns one text into another', () => {
    expect(roundTrip([{ insert: 'hello world' }], [{ insert: 'hello brave world' }])).toEqual([{ insert: 'hello brave world' }]);
    expect(roundTrip([{ insert: 'abc' }], [])).toEqual([]);
    expect(roundTrip([], [{ insert: 'x', attributes: { bold: true } }])).toEqual([{ insert: 'x', attributes: { bold: true } }]);
  });

  it('keeps the prefix and suffix, so a middle insert is small', () => {
    expect(diffDelta([{ insert: 'hello world' }], [{ insert: 'hello big world' }])).toEqual([{ retain: 6 }, { insert: 'big ' }]);
  });

  it('a formatting-only change is a format op, not a delete and insert', () => {
    const ops = diffDelta([{ insert: 'one two' }], [{ insert: 'one ' }, { insert: 'two', attributes: { bold: true } }]);
    expect(ops).toEqual([{ retain: 4 }, { retain: 3, attributes: { bold: true } }]);
    expect(roundTrip([{ insert: 'a' }, { insert: 'b', attributes: { italic: true } }], [{ insert: 'ab' }])).toEqual([{ insert: 'ab' }]);
  });

  it('mentions are one position', () => {
    const m = { mention: { kind: 'user' as const, id: 'u1', label: 'Adam' } };
    expect(roundTrip([{ insert: 'hi ' }], [{ insert: 'hi ' }, { insert: m }, { insert: '!' }])).toEqual([{ insert: 'hi ' }, { insert: m }, { insert: '!' }]);
    expect(diffDelta([{ insert: 'a' }, { insert: m }, { insert: 'b' }], [{ insert: 'a' }, { insert: m }, { insert: 'cb' }])).toEqual([{ retain: 2 }, { insert: 'c' }]);
  });

  it('no change is no ops', () => {
    expect(diffDelta([{ insert: 'same', attributes: { code: true } }], [{ insert: 'same', attributes: { code: true } }])).toEqual([]);
  });
});

describe('lis', () => {
  it('keeps the longest run in order, so only the others move', () => {
    expect([...lis([0, 1, 2, 3])].sort()).toEqual([0, 1, 2, 3]);
    // block 3 moved to the front: only it moves
    expect([...lis([3, 0, 1, 2])].sort()).toEqual([1, 2, 3]);
    expect(lis([]).size).toBe(0);
  });
});

describe('uuidv7', () => {
  it('is a v7 UUID that orders by time and survives the binary frame', () => {
    const a = uuidv7(1_700_000_000_000);
    const b = uuidv7(1_700_000_000_001);
    expect(a).toMatch(/^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
    expect(a < b).toBe(true);
    expect(bytesToUuid(uuidToBytes(a))).toBe(a);
  });
});

describe('hasNews', () => {
  it('a reconnect diff with only the delete set the server has is not news; new text or deletions are', async () => {
    const { hasNews, b64 } = await import('./sync');
    const server = new Y.Doc();
    server.getText('t').insert(0, 'hello world');
    server.getText('t').delete(0, 6);
    const client = new Y.Doc();
    Y.applyUpdate(client, Y.encodeStateAsUpdate(server));
    const serverDiff = b64(Y.encodeStateAsUpdate(server, Y.encodeStateVector(client)));
    expect(hasNews(Y.encodeStateAsUpdate(client, Y.encodeStateVector(server)), serverDiff)).toBe(false);
    client.getText('t').delete(0, 1);
    expect(hasNews(Y.encodeStateAsUpdate(client, Y.encodeStateVector(server)), serverDiff)).toBe(true);
    const typed = new Y.Doc();
    Y.applyUpdate(typed, Y.encodeStateAsUpdate(server));
    typed.getText('t').insert(0, '!');
    expect(hasNews(Y.encodeStateAsUpdate(typed, Y.encodeStateVector(server)), serverDiff)).toBe(true);
  });
});
