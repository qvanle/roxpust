import { writeFileSync } from 'node:fs';
import { expect, test, type Browser } from '@playwright/test';
import * as Y from 'yjs';
import { BASE, signIn } from '../fixtures/accounts';
import { call, expectProblem } from '../fixtures/api';

// AC-2.N.2 (run and reported, not blocking): 20 editors type into one 1 MB doc for 5 minutes. Each editor is a
// protocol client (TD-4) holding a real session; every typed marker carries its send time, so each receiver measures
// delivery. Passes when all 20 end identical and p95 is under 2 s (target 1 s). `make n2`; N2_SECONDS shortens it.

const SECONDS = Number(process.env.N2_SECONDS ?? 300);
const EDITORS = Number(process.env.N2_EDITORS ?? 20);
const EDIT_EVERY_MS = 250;
const MOVE_EVERY_MS = 10_000;
const origin = process.env.ROX_ORIGIN ?? 'http://localhost:8080';
const prefix = BASE === '/' ? '' : BASE;

type Meta = { id: string; sortKey: string; version: number; deleted?: boolean };

const b64 = (u: Uint8Array) => Buffer.from(u).toString('base64');
const unb64 = (s: string) => new Uint8Array(Buffer.from(s, 'base64'));
const uuidBytes = (id: string) => Uint8Array.from(Buffer.from(id.replace(/-/g, ''), 'hex'));
const uuidOf = (b: Uint8Array) => { const h = Buffer.from(b.subarray(0, 16)).toString('hex'); return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`; };

class Editor {
  readonly docs = new Map<string, Y.Doc>();
  readonly metas = new Map<string, Meta>();
  readonly latencies: number[] = [];
  ws!: WebSocket;
  sent = 0;
  moves = 0;
  rejects = 0;
  private cid = 0;

  constructor(readonly n: number, private readonly cookie: string, private readonly docId: string) {}

  open(): Promise<void> {
    return new Promise((resolve, reject) => {
      const url = `${origin.replace(/^http/, 'ws')}${prefix}/api/v1/sync?project=alpha&doc=${this.docId}`;
      this.ws = new WebSocket(url, { headers: { Cookie: this.cookie, Origin: origin } } as unknown as string[]);
      this.ws.binaryType = 'arraybuffer';
      this.ws.onerror = () => reject(new Error(`editor ${this.n}: socket error`));
      this.ws.onmessage = (e) => {
        if (typeof e.data !== 'string') { this.text(new Uint8Array(e.data as ArrayBuffer)); return; }
        const m = JSON.parse(e.data);
        if (m.type === 'ready') this.ws.send(JSON.stringify({ type: 'hello', blocks: [] }));
        else if (m.type === 'snapshot') {
          for (const b of m.blocks as Meta[]) this.metas.set(b.id, b);
          for (const [id, s] of Object.entries(m.states as Record<string, string>)) Y.applyUpdate(this.doc(id), unb64(s), 'server');
          resolve();
        } else if (m.type === 'ack' || m.type === 'op') {
          for (const b of (m.effect?.blocks ?? []) as Meta[]) this.metas.set(b.id, b);
        } else if (m.type === 'reject') {
          this.rejects++;
          for (const b of (m.current ?? []) as Meta[]) this.metas.set(b.id, b);
        } else if (m.type === 'error') reject(new Error(`editor ${this.n}: ${m.code}`));
      };
    });
  }

  doc(id: string) {
    let d = this.docs.get(id);
    if (!d) {
      d = new Y.Doc();
      d.getText('t').observe((ev, tr) => {
        if (tr.origin !== 'remote') return;
        for (const op of ev.delta) {
          if (typeof op.insert !== 'string') continue;
          for (const m of op.insert.matchAll(/⟦(\d+):\d+:(\d+)⟧/g)) if (Number(m[1]) !== this.n) this.latencies.push(Date.now() - Number(m[2]));
        }
      });
      this.docs.set(id, d);
    }
    return d;
  }

  private text(frame: Uint8Array) {
    Y.applyUpdate(this.doc(uuidOf(frame)), frame.slice(16), 'remote');
  }

  live() {
    return [...this.metas.values()].filter((m) => !m.deleted);
  }

  /** Types a marker at a random place in a random block, and sends it at once. */
  edit() {
    const blocks = this.live();
    const b = blocks[Math.floor(Math.random() * blocks.length)];
    const d = this.doc(b.id);
    const t = d.getText('t');
    const before = Y.encodeStateVector(d);
    t.insert(Math.floor(Math.random() * (t.length + 1)), ` ⟦${this.n}:${++this.sent}:${Date.now()}⟧`);
    const u = Y.encodeStateAsUpdate(d, before);
    const f = new Uint8Array(16 + u.length);
    f.set(uuidBytes(b.id));
    f.set(u, 16);
    this.ws.send(f);
  }

  /** Moves a random block after another: the structure path under the doc lock. */
  move() {
    const blocks = this.live();
    const b = blocks[Math.floor(Math.random() * blocks.length)];
    const after = blocks[Math.floor(Math.random() * blocks.length)];
    if (b.id === after.id) return;
    this.moves++;
    this.ws.send(JSON.stringify({ type: 'move', cid: `m${++this.cid}`, id: b.id, version: b.version, parentId: null, afterId: after.id }));
  }

  /** The body as this editor sees it: blocks in order with their text. */
  digest() {
    return this.live().sort((a, b) => (a.sortKey < b.sortKey ? -1 : a.sortKey > b.sortKey ? 1 : a.id < b.id ? -1 : 1))
      .map((m) => `${m.id}:${this.doc(m.id).getText('t').toString()}`).join('\n');
  }
}

async function cookieFor(browser: Browser, user: string) {
  const ctx = await browser.newContext();
  const page = await ctx.newPage();
  await signIn(page, user);
  const c = (await ctx.cookies()).map((x) => `${x.name}=${x.value}`).join('; ');
  return { c, page, ctx };
}

const pct = (xs: number[], p: number) => { const s = [...xs].sort((a, b) => a - b); return s[Math.min(s.length - 1, Math.floor((p / 100) * s.length))] ?? NaN; };

test('AC-2.N.2 20 editors on a 1 MB doc for 5 minutes end identical, each seeing the others within 1 s', async ({ browser }) => {
  test.setTimeout((SECONDS + 300) * 1000);
  const users = await Promise.all(['member1', 'admin1', 'owner1'].map((u) => cookieFor(browser, u)));
  // 1,950 paragraphs of 500 characters: just under the 1 MB cap
  const para = 'Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua. '.repeat(5).slice(0, 499);
  const markdown = Array.from({ length: 1950 }, (_, i) => `${i} ${para}`.slice(0, 500)).join('\n\n') + '\n';
  const t0 = Date.now();
  const created = await call(users[0].page, 'POST', '/v1/projects/alpha/docs', { root: 'free', title: `N2 load ${Date.now()}`, markdown });
  expectProblem(created, 201);
  const createMs = Date.now() - t0;

  const editors = Array.from({ length: EDITORS }, (_, i) => new Editor(i + 1, users[i % users.length].c, created.body.id));
  const loadStart = Date.now();
  const loadTimes: number[] = [];
  await Promise.all(editors.map(async (e) => { const s = Date.now(); await e.open(); loadTimes.push(Date.now() - s); }));
  const loadAllMs = Date.now() - loadStart;

  const until = Date.now() + SECONDS * 1000;
  await Promise.all(editors.map(async (e) => {
    let nextMove = Date.now() + Math.random() * MOVE_EVERY_MS;
    while (Date.now() < until) {
      e.edit();
      if (Date.now() > nextMove) { e.move(); nextMove = Date.now() + MOVE_EVERY_MS; }
      await new Promise((r) => setTimeout(r, EDIT_EVERY_MS * (0.5 + Math.random())));
    }
  }));
  // quiet: let the last deliveries land
  await new Promise((r) => setTimeout(r, 5_000));

  const truth = new Editor(0, users[0].c, created.body.id);
  await truth.open();
  const want = truth.digest();
  const same = editors.filter((e) => e.digest() === want).length;
  const all = editors.flatMap((e) => e.latencies);
  const sent = editors.reduce((n, e) => n + e.sent, 0);
  const report = {
    editors: EDITORS, seconds: SECONDS, blocks: truth.live().length,
    chars: truth.live().reduce((n, m) => n + truth.doc(m.id).getText('t').length, 0),
    createMs, firstLoad: { p50: pct(loadTimes, 50), max: Math.max(...loadTimes), allMs: loadAllMs },
    edits: sent, moves: editors.reduce((n, e) => n + e.moves, 0), rejects: editors.reduce((n, e) => n + e.rejects, 0),
    deliveriesExpected: sent * (EDITORS - 1), deliveriesSeen: all.length,
    latencyMs: { p50: pct(all, 50), p95: pct(all, 95), p99: pct(all, 99), max: all.reduce((a, b) => (a > b ? a : b), 0) },
    identical: `${same}/${EDITORS}`,
  };
  console.log(JSON.stringify(report, null, 2));
  writeFileSync('report/n2.json', JSON.stringify(report, null, 2));
  for (const e of [...editors, truth]) e.ws.close();
  for (const u of users) await u.ctx.close();

  expect(same, 'every editor ends with the same doc').toBe(EDITORS);
  expect(report.latencyMs.p95, 'p95 delivery (target 1 s, fails over 2 s)').toBeLessThan(2_000);
});
