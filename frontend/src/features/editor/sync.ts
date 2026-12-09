// The client side of the block sync protocol (TD-4): one socket per open doc, one Y.Doc per text block.
// Text is sent as Yjs updates, batched per block every 50 ms; structure messages carry a cid and wait for ack or reject.
// On reconnect the client says what it holds (hello with versions and state vectors) and sends exactly the text the
// server lacks (spike F3): no operation log is needed.
import * as Y from 'yjs';
import { bytesToUuid, uuidToBytes } from './model';

export type Meta = { id: string; parentId: string | null; sortKey: string; type: string; attrs: Record<string, unknown>; version: number; deleted?: boolean; mergedInto?: string };
export type Effect = { op: string; blocks: Meta[]; states: Record<string, string>; updates: { id: string; update: string }[] };
export type Status = 'connecting' | 'online' | 'offline' | 'closed';
export type Structure = { type: 'insert' | 'move' | 'delete' | 'restore' | 'attrs' | 'split' | 'join'; [k: string]: unknown };
export type Reply = { type: 'ack'; cid: string; effect: Effect } | { type: 'reject'; cid: string; code: string; current: Meta[] };

/** Origins of Y.Doc changes: typed here, from another editor, or the server's own result of a split or join. */
export const LOCAL = 'local';
export const REMOTE = 'remote';
export const SERVER = 'server';

const TEXT_EVERY = 50;
const MAX_PENDING = 1000;

/**
 * Whether a reconnect diff holds anything the server lacks (F3): new items, or deletions its delete set (sent in the
 * snapshot's diff) does not cover. A diff always carries the whole delete set, so its size alone says nothing, and
 * sending it anyway would make merely opening a doc look like an edit.
 */
export function hasNews(diff: Uint8Array, serverDiff?: string): boolean {
  const mine = Y.decodeUpdate(diff);
  if (mine.structs.length) return true;
  const theirs = serverDiff ? Y.decodeUpdate(unb64(serverDiff)).ds.clients : new Map<number, { clock: number; len: number }[]>();
  for (const [client, items] of mine.ds.clients) {
    const known = theirs.get(client) ?? [];
    for (const it of items) {
      const covered = known.some((k) => k.clock <= it.clock && it.clock + it.len <= k.clock + k.len);
      if (!covered) return true;
    }
  }
  return false;
}

export const b64 = (u: Uint8Array) => { let s = ''; for (const c of u) s += String.fromCharCode(c); return btoa(s); };
export const unb64 = (s: string) => Uint8Array.from(atob(s), (c) => c.charCodeAt(0));

export type Listener = {
  ready?: (canEdit: boolean) => void;
  snapshot?: (metas: Meta[], gone: { id: string; mergedInto?: string }[], first: boolean) => void;
  op?: (effect: Effect, actor: string | null) => void;
  gone?: (id: string, by: string | null, mergedInto: string | null) => void;
  status?: (s: Status, pending: number) => void;
  fatal?: (code: string) => void;
  /** A block's Y.Doc was made: observe its text. */
  doc?: (id: string, doc: Y.Doc) => void;
  /** Another editor's text; return true to hold it (a block frozen by a pending split or join). */
  text?: (id: string, update: Uint8Array) => boolean;
  /** Another editor's cursor, or that they left (FR-2.4.2). */
  presence?: (p: Presence) => void;
  /** Anything worth keeping changed: blocks, text or pending structure (offline, TD-4 step 3). */
  changed?: () => void;
  /** A version or snapshot replaced the doc's blocks (FR-2.5.4): what is held here is stale; load afresh. */
  reset?: (by: string | null) => void;
};

/** Where someone is: a block and a Yjs relative position in its text, for the anchor and the head of the selection. */
export type Spot = { b: string; p: string | null };
export type Presence = { origin: string; user: string | null; handle: string; at?: { anchor: Spot; head: Spot }; gone?: boolean };

/** What is kept in IndexedDB for one doc: enough to show it and resume after the tab closed offline (TD-4, F3). */
export type Saved = { metas: Meta[]; states: Record<string, string>; pending: Structure[]; canEdit: boolean };

export class SyncClient {
  readonly docs = new Map<string, Y.Doc>();
  readonly metas = new Map<string, Meta>();
  status: Status = 'connecting';
  canEdit = false;
  private ws: WebSocket | null = null;
  private cid = 0;
  private readonly waiting = new Map<string, { msg: Structure; resolve: (r: Reply) => void }>();
  private readonly textQueue = new Map<string, Uint8Array[]>();
  private textTimer: ReturnType<typeof setTimeout> | null = null;
  private bufferTimer: ReturnType<typeof setInterval> | null = null;
  private pingTimer: ReturnType<typeof setInterval> | null = null;
  private lastPong = 0;
  private retry = 500;
  private closed = false;
  private first = true;

  constructor(private readonly url: string, readonly on: Listener = {}) {}

  connect() {
    this.closed = false;
    this.setStatus(this.first ? 'connecting' : 'offline');
    const ws = new WebSocket(this.url);
    ws.binaryType = 'arraybuffer';
    this.ws = ws;
    ws.onmessage = (e) => (typeof e.data === 'string' ? this.onJson(JSON.parse(e.data)) : this.onBinary(new Uint8Array(e.data as ArrayBuffer)));
    ws.onopen = () => {
      this.lastPong = Date.now();
      if (this.pingTimer) clearInterval(this.pingTimer);
      this.pingTimer = setInterval(() => {
        if (this.ws !== ws) return;
        if (Date.now() - this.lastPong > 12_000) { ws.close(); return; }
        this.sendJson({ type: 'ping' });
      }, 5_000);
    };
    ws.onclose = () => {
      if (this.pingTimer) { clearInterval(this.pingTimer); this.pingTimer = null; }
      if (this.ws !== ws) return;
      this.ws = null;
      if (this.closed) return;
      this.setStatus('offline');
      setTimeout(() => !this.closed && this.connect(), this.retry);
      this.retry = Math.min(this.retry * 2, 10_000);
    };
  }

  /** The browser lost or regained the network (FR-2.4.4). */
  networkChanged(online: boolean) {
    if (this.closed) return;
    if (!online) { this.ws?.close(); this.setStatus('offline'); }
    else if (!this.ws) { this.retry = 500; this.connect(); }
  }

  close() {
    this.closed = true;
    this.flushText();
    this.ws?.close();
    this.setStatus('closed');
  }

  /** The block's Y.Doc, made on first use; its local updates are queued for sending. */
  doc(id: string): Y.Doc {
    let d = this.docs.get(id);
    if (!d) {
      d = new Y.Doc();
      d.on('update', (u: Uint8Array, origin: unknown) => {
        if (origin === LOCAL) this.queueText(id, u);
        this.on.changed?.();
      });
      this.docs.set(id, d);
      this.on.doc?.(id, d);
    }
    return d;
  }

  /** Structure waiting for its ack, plus text not yet sent or still in the socket's buffer: "Saved" waits for all (FR-2.4.3). */
  pending() {
    return this.waiting.size + (this.textQueue.size ? 1 : 0) + ((this.ws?.bufferedAmount ?? 0) > 0 ? 1 : 0);
  }

  // ---- incoming

  private onJson(m: Record<string, unknown>) {
    this.lastPong = Date.now();
    switch (m.type) {
      case 'ready':
        this.canEdit = !!m.canEdit;
        this.retry = 500;
        this.on.ready?.(this.canEdit);
        this.hello();
        break;
      case 'snapshot': this.onSnapshot(m); break;
      case 'pong': this.lastPong = Date.now(); break;
      case 'ack':
      case 'reject': {
        const w = this.waiting.get(String(m.cid));
        // a message restored from IndexedDB has no waiter: its effect is shown like another editor's
        if (!w) { if (m.type === 'ack') this.onOp(m.effect as Effect, null); break; }
        this.waiting.delete(String(m.cid));
        if (m.type === 'ack') this.applyMetas((m.effect as Effect).blocks);
        w.resolve(m as unknown as Reply);
        this.setStatus(this.status, this.pending());
        this.on.changed?.();
        break;
      }
      case 'op': this.onOp(m.effect as Effect, (m.actor as string) ?? null); break;
      case 'presence': this.on.presence?.(m as unknown as Presence); break;
      case 'reset': this.on.reset?.((m.by as string) || null); break;
      case 'gone': this.on.gone?.(String(m.id), (m.by as string) ?? null, (m.mergedInto as string) ?? null); break;
      case 'error': {
        if (m.id) break;   // a refused text frame: the role check will close or the next resync fixes it
        this.closed = true;
        this.on.fatal?.(String(m.code));
        this.setStatus('closed');
        break;
      }
    }
  }

  private onBinary(b: Uint8Array) {
    const id = bytesToUuid(b);
    const update = b.slice(16);
    if (this.on.text?.(id, update)) return;
    Y.applyUpdate(this.doc(id), update, REMOTE);
  }

  private hello() {
    const blocks = [...this.metas.values()].filter((m) => !m.deleted).map((m) => ({
      id: m.id, version: m.version, sv: this.docs.has(m.id) ? b64(Y.encodeStateVector(this.docs.get(m.id)!)) : undefined,
    }));
    this.sendJson({ type: 'hello', blocks: this.first ? [] : blocks });
  }

  private onSnapshot(m: Record<string, unknown>) {
    const metas = (m.blocks as Meta[]) ?? [];
    const gone = (m.gone as { id: string; mergedInto?: string }[]) ?? [];
    const states = (m.states as Record<string, string>) ?? {};
    const svs = (m.svs as Record<string, string>) ?? {};
    for (const g of gone) {
      const cur = this.metas.get(g.id);
      if (cur) this.metas.set(g.id, { ...cur, deleted: true, mergedInto: g.mergedInto });
    }
    for (const x of metas) this.metas.set(x.id, x);
    this.on.changed?.();
    for (const [id, s] of Object.entries(states)) Y.applyUpdate(this.doc(id), unb64(s), REMOTE);
    const first = this.first;
    this.first = false;
    this.on.snapshot?.(metas, gone, first);
    // exactly the text the server lacks, per block (F3); then structure that was waiting
    for (const [id, sv] of Object.entries(svs)) {
      const d = this.docs.get(id);
      if (!d) continue;
      const diff = Y.encodeStateAsUpdate(d, unb64(sv));
      if (hasNews(diff, states[id])) this.sendText(id, diff);
    }
    // the diffs just sent hold any text typed offline, so the queue is done
    this.textQueue.clear();
    if (this.textTimer) { clearTimeout(this.textTimer); this.textTimer = null; }
    const resend = [...this.waiting.values()];
    for (const w of resend) this.sendJson(w.msg);
    this.setStatus('online');
  }

  private onOp(e: Effect, actor: string | null) {
    for (const [id, s] of Object.entries(e.states ?? {})) Y.applyUpdate(this.doc(id), unb64(s), REMOTE);
    this.applyMetas(e.blocks);
    this.on.op?.(e, actor);
  }

  /** A meta replaces what is held unless it is older. */
  applyMetas(metas: Meta[]) {
    for (const x of metas) {
      const cur = this.metas.get(x.id);
      if (!cur || x.version >= cur.version) this.metas.set(x.id, x);
    }
  }

  // ---- outgoing

  private queueText(id: string, u: Uint8Array) {
    const q = this.textQueue.get(id);
    if (q) q.push(u); else this.textQueue.set(id, [u]);
    if (!this.textTimer) this.textTimer = setTimeout(() => this.flushText(), TEXT_EVERY);
    this.setStatus(this.status);
  }

  /** Sends batched text now: before any structure message, so the server decides on the latest text (F10). */
  flushText() {
    if (this.textTimer) { clearTimeout(this.textTimer); this.textTimer = null; }
    if (!this.isOpen()) return;   // offline: the text stays in the Y.Docs and goes on reconnect (F3)
    for (const [id, us] of this.textQueue) this.sendText(id, us.length === 1 ? us[0] : Y.mergeUpdates(us));
    this.textQueue.clear();
    this.setStatus(this.status);
    this.watchBuffer();
  }

  /** Re-reports the status once the socket has sent what it buffered. */
  private watchBuffer() {
    if (this.bufferTimer || !this.ws?.bufferedAmount) return;
    this.bufferTimer = setInterval(() => {
      if (this.ws?.bufferedAmount) return;
      clearInterval(this.bufferTimer!);
      this.bufferTimer = null;
      this.setStatus(this.status);
    }, 50);
  }

  private sendText(id: string, update: Uint8Array) {
    if (!this.isOpen()) return;
    const frame = new Uint8Array(16 + update.length);
    frame.set(uuidToBytes(id), 0);
    frame.set(update, 16);
    this.ws!.send(frame);
    this.watchBuffer();
  }

  /** Sends a structure message; resolves with its ack or reject. Offline, it waits in order. */
  send(msg: Structure): Promise<Reply> {
    this.flushText();
    const cid = `c${++this.cid}`;
    const full = { ...msg, cid };
    return new Promise((resolve) => {
      this.waiting.set(cid, { msg: full, resolve });
      this.on.changed?.();
      if (this.waiting.size > MAX_PENDING) this.on.fatal?.('too_many_pending');
      if (this.isOpen() && this.status === 'online') this.sendJson(full);
      this.setStatus(this.status, this.pending());
    });
  }

  private sendJson(m: unknown) {
    if (this.isOpen()) this.ws!.send(JSON.stringify(m));
  }

  private isOpen() {
    return this.ws?.readyState === WebSocket.OPEN;
  }

  private setStatus(s: Status, pending = this.pending()) {
    this.status = s;
    this.on.status?.(s, pending);
  }

  sendPresence(at: { anchor: Spot; head: Spot } | null) {
    if (this.status === 'online') this.sendJson({ type: 'presence', at });
  }

  /** What to keep in IndexedDB. */
  saved(): Saved {
    const states: Record<string, string> = {};
    for (const [id, d] of this.docs) states[id] = b64(Y.encodeStateAsUpdate(d));
    return { metas: [...this.metas.values()], states, pending: [...this.waiting.values()].map((w) => w.msg), canEdit: this.canEdit };
  }

  /** Starts from what IndexedDB kept: the doc shows at once, and the first hello says what is held (F3). */
  restore(s: Saved) {
    for (const m of s.metas) this.metas.set(m.id, m);
    for (const [id, st] of Object.entries(s.states)) Y.applyUpdate(this.doc(id), unb64(st), 'restore');
    for (const msg of s.pending) {
      const cid = `r${++this.cid}`;
      this.waiting.set(cid, { msg: { ...msg, cid }, resolve: () => {} });
    }
    this.canEdit = s.canEdit;
    this.first = s.metas.length === 0;
  }

  /** The block's state vector as the server last confirmed it, for a delete (F1). */
  sv(id: string): string {
    const d = this.docs.get(id);
    return d ? b64(Y.encodeStateVector(d)) : '';
  }
}
