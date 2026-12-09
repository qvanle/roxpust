# TD-4 · Block sync protocol

Dec 6, 2026 · @qvanle

## Summary

Two kinds of change travel separately. **Text** inside a block is a Yjs update that merges on its own, in any order, with no server decision. **Structure** changes (insert, move, delete, split, join, attributes) are decided by the server one at a time per doc, using block versions, and anyone with a stale view is told and re-synced. Neither kind of change is ever silently lost: every concurrent case below ends with each person's typing somewhere in the doc.

|  | Text | Structure |
| --- | --- | --- |
| What | Characters and inline marks in one block | Which blocks exist, their type, attributes, parent and order |
| Decided by | Nobody; Yjs merges | The server, in a transaction holding the doc's lock |
| Conflict | Impossible by design | Version check; the later change is rejected or rebased |
| Stored as | `block_updates`, compacted into `blocks.ytext` | `blocks` rows and an `events` row |
| Client applies | At once | At once (optimistic); undone if rejected |

The same protocol serves wiki docs and story descriptions (ADR-1). This doc fixes the messages and rules; the spike in the last section proves them before the real build.

## Flow of one change

Every structure change takes this path. Text updates take the same path without the lock and the version check.

&#91;embedded content: one structure change across two replicas · 5 steps\]

Postgres is the only place a structure decision is made, so two replicas can never disagree.

## Messages

One WebSocket per open doc or story description at `/pma/api/v1/sync` (TD-3). JSON frames carry control and structure; binary frames carry Yjs updates as a 16-byte block ID followed by the update. Every client message has a `cid` (client message ID); the server answers each one with `ack` or `reject` naming it.

### Client → server

| Message | Fields | Meaning |
| --- | --- | --- |
| `hello` | `owner` (doc or story), `blocks: [{ id, version, sv }]` (sv = Yjs state vector), `token?` | Start or resume; tells the server what the client already holds |
| `text` (binary) | block ID + Yjs update | Typed or formatted text in one block |
| `insert` | `cid`, `tempId`, `parentId`, `afterId`, `type`, `attrs`, `text?` (initial Yjs update) | New block after a sibling (null = first) |
| `move` | `cid`, `id`, `version`, `parentId`, `afterId` | Reorder or re-parent |
| `delete` | `cid`, `id`, `version` | Delete a block and its children |
| `restore` | `cid`, `id` | Undo a delete while the doc is open |
| `attrs` | `cid`, `id`, `version`, `patch` | Type or attributes: heading level, checked, language, linked doc |
| `split` | `cid`, `id`, `version`, `at` (Yjs relative position), `tempId`, `newType` | Enter in the middle of a block |
| `join` | `cid`, `id`, `version`, `intoId`, `intoVersion` | Backspace at the start of a block |
| `presence` | `cursor`, `selection` (relative positions), `name`, `color` | Not stored |

### Server → client

| Message | Fields | Meaning |
| --- | --- | --- |
| `snapshot` | `blocks: [{ id, parentId, sortKey, type, attrs, version }]`, `gone: [id]`, then binary diffs per block | Everything the client lacks after `hello`; a full tree on first open |
| `ack` | `cid`, `id` (real ID for a `tempId`), `version`s changed, `sortKey` | The change is stored and broadcast |
| `reject` | `cid`, `code`, `current: [blocks]` | Not applied; the client undoes its optimistic change and takes `current` |
| `op` | One of `insert`, `move`, `delete`, `restore`, `attrs`, `split`, `join` as applied, with `actor` and new versions | Another editor's structure change |
| `text` (binary) | block ID + Yjs update | Another editor's text |
| `gone` | `id`, `by`, `mergedInto?` | The block you are typing in was deleted or joined |
| `presence` | `user`, `cursor`, `selection` | Others' cursors (FR-2.4.2) |
| `error` | `code` | Fatal: `auth.required`, `role.forbidden`, `owner.gone`; the socket closes |

Reject codes: `version.conflict`, `parent.gone`, `block.gone`, `cycle` (moving a block under its own child), `guard` (a structure the doc type forbids), `too_large`.

## Conflict rules

Three principles: the first structure change to reach the server wins; typing is never dropped; a delete never removes a block someone changed after the deleter last saw it.

| A does | B does at the same time | Result |
| --- | --- | --- |
| Types in block X | Types in block X | Both kept; Yjs merges (FR-2.4.1) |
| Moves X | Moves X elsewhere | First move wins; the second gets `version.conflict` and sees X where the first put it |
| Moves X | Deletes X | Whichever arrives first wins; the other is rejected with the current state. A stale delete never removes a moved block |
| Types in X | Deletes X | Delete applies (typing does not bump the version). A's later text is kept on the deleted row; A gets `gone` with **Restore**, which brings X back with A's text |
| Types near the end of X | Splits X (Enter) | The split point is a Yjs relative position, so it lands where B meant even after A's typing. A's characters before the point stay in X; after it they move to the new block. Text A sends after the split that targets the moved part lands at the end of X: shifted, not lost |
| Types in Y | Joins Y into X (Backspace) | Join applies; Y is marked `mergedInto: X`. A's late text for Y is re-applied at the join point in X, and A gets `gone` pointing at X |
| Inserts after X | Deletes X | Insert is placed after X's nearest surviving earlier sibling, or first under the parent; it is never rejected only because its anchor went |
| Inserts under X | Deletes X | `parent.gone`; the client re-sends the insert at X's former position |
| Changes X's attributes | Changes X's attributes | First wins; second gets `version.conflict` and re-applies only if still meaningful (a checkbox toggle is re-sent; a heading level is dropped) |
| Any change | A Markdown write through the API | The write is broken into the same messages and goes through these rules like any editor's (see Markdown writes) |

Structure messages from one client are applied in the order sent. A client keeps sending while waiting for acks; if one is rejected, its later messages that depend on it (for example typing into a block whose insert failed) are re-based by the client before re-sending.

## Connect, reconnect and offline

The client never needs an operation log to resume: it says what it holds, and the server sends the difference. That works the same after 2 seconds or 2 days offline.

1. **Open.** The client sends `hello` with an empty block list. The server answers with a full `snapshot`: the tree plus each block's Yjs state.
2. **Edit.** Text is applied locally and sent at once. Structure is applied locally, sent, and kept in a pending queue until its `ack`.
3. **Drop.** The editor shows "Offline" (FR-2.4.4). The user keeps typing and restructuring; text updates and structure messages queue in memory and in IndexedDB, so a closed tab keeps them.
4. **Reconnect.** The client sends `hello` with each block's `version` and Yjs state vector. The server returns only changed and new blocks, the IDs of deleted ones, and per block the Yjs diff since that state vector.
5. **Merge.** The client applies the snapshot, then sends queued text updates, which always merge. Then it re-sends queued structure messages with their old versions; any that now conflict are rejected and handled by the rules above.
6. **Settled.** When the queue is empty, "Offline" clears and the doc matches everyone else's.

A reconnect that would send more than 5,000 block states (a very large doc) asks for a fresh full snapshot instead *(proposed)*. If the doc was deleted or access was removed while offline, the server sends `error owner.gone` or `role.forbidden`; the client keeps the unsent text in IndexedDB and offers to copy it out.

## Server side

Web replicas hold no doc state in memory. They check access, write to Postgres, and relay. That is what lets any replica serve any editor (TD-2).

| Message | Transaction | Lock | Writes |
| --- | --- | --- | --- |
| `text` | Short; no version check | None | One `block_updates` row; `NOTIFY` with its ID |
| `insert`, `move`, `delete`, `restore`, `attrs` | One per message | `docs` (or `stories`) row of the owner, `for update` | Block rows with new versions, one `events` row (topic `blocks`), `NOTIFY` |
| `split`, `join` | One per message | Owner row, plus the block rows involved | As above, plus the Yjs changes that move text between the blocks, computed on the server from `ytext` plus pending updates |
| `presence` | None | None | `NOTIFY` only, carrying the small payload directly; never stored |

The owner lock serializes structure changes for one doc, which makes "first wins" exact. Text never takes it, so typing is not slowed by someone dragging blocks. With 20 editors, structure changes are rare (a few a minute) and each transaction is under 10 ms, so the lock is not a bottleneck *(proposed, measured in the spike)*.

**Fan-out.** `NOTIFY rox_events` carries `kind:id`. Each web replica reads the row and sends it to its sockets for that owner, skipping the sender, who already got `ack`.

**Yjs on the server.** Text relay needs no Yjs: updates are opaque bytes. Four jobs do need to read and change Yjs state: split, join, compaction and Markdown writes. Options:

| Option | For | Against |
| --- | --- | --- |
| A small Node helper beside the app, calling the official Yjs library | Exactly the same merge code as the browser; least risk of drift | One more process; a local call per split or join |
| Yrs (the Rust port of Yjs) from Java through FFI | Stays in the JVM | No mature Java binding; Java 21's foreign-memory API is still a preview |
| Do split and join in the client, send the result | No server Yjs for those two | The server cannot check them; offline clients could send splits that no longer fit |

The recommendation is the **Node helper**, run as a sidecar container in the same pod and reached over a Unix socket. Compaction and Markdown writes run in the worker role's helper; split and join use the web pod's helper. Confirmed as ADR-16.

**Compaction.** The worker folds a block's `block_updates` into `ytext` after 30 seconds idle or 500 updates, under the block's row lock. It also refreshes `plain_text` and tells the indexer (TD-1).

## Markdown writes through the API

roxctl and agents read a doc as Markdown, edit it, and write it back while people may be typing (FR-2.4.5, FR-2.8.3). A blind replace would erase their typing, so the server does a three-way merge: what the client read (base), what it sends (theirs), and the doc now (current).

1. **Read.** `GET /docs/{doc}` with `Accept: text/markdown` returns the Markdown and an `ETag`. The server keeps that exact Markdown for 24 hours under its ETag.
2. **Write.** `PUT /docs/{doc}/content` sends the new Markdown with `If-Match: <ETag>`.
3. **Diff base → theirs.** Both are parsed into block lists and aligned (same type and similar text pair up). The result is the client's intent: blocks added, removed, moved, retyped, and per-block text edits.
4. **Apply to current.** Each intended change becomes the same message an editor would send: `insert`, `delete`, `move`, `attrs`, or a Yjs text update made from a character diff of that block. They run through the normal conflict rules.
5. **Result.** One transaction; open editors see the changes arrive as the token's user (FR-2.8.6). The response is the new Markdown and ETag, plus a list of any of the client's changes that conflicted and were skipped.

| Case | Outcome |
| --- | --- |
| Nobody else changed the doc | Exactly the client's Markdown |
| Someone typed in a block the client did not touch | Their typing stays |
| Both changed the same block's text | Both edits merge, as two editors would |
| Client deleted a block someone else just edited | Delete skipped and reported |
| ETag older than 24 hours or unknown | `412 Precondition Failed`, code `etag.expired`; read again |
| No `If-Match` | `428 Precondition Required`; a blind overwrite is never allowed |

Story descriptions use the same path through `PUT /stories/{n}/description`.

## Limits and performance

The targets come from the FRs and ACs; the limits keep one doc or one client from hurting the rest. All are *(proposed)* until the spike measures them.

| Item | Value | Why |
| --- | --- | --- |
| Edit seen by others | Within 1 second at the 95th percentile, 20 editors | AC-2.N.2 (non-blocking check) |
| Any REST call | Under 2 seconds at the 95th percentile | The release rule (AC docs) |
| Text batching | The client sends at most every 50 ms per block, merging updates in between | Fewer rows and messages while typing fast |
| Presence | At most every 100 ms per client | Cursors stay smooth without flooding |
| Blocks per doc | 5,000 | Keeps snapshots and state vectors small |
| Doc size | 1 MB of text | FR-2 non-functional scale |
| One text update | 64 KB; larger pastes are split | Under the NOTIFY and frame limits with room to spare |
| Sockets per user | 20 open docs | One tab per doc is normal; this stops leaks |
| Pending structure queue offline | 1,000 messages | Beyond it the client asks the user to reconnect before editing more |

## Spike plan

The spike decides whether block rows (ADR-1) hold up before any product code depends on them. It is throwaway code, timeboxed to 2 weeks for one engineer, and starts without a separate review of this doc.

**Scope:** Spring Boot web role, Postgres with `blocks`, `block_updates` and `events`, the Node Yjs helper, and a bare React page with TipTap bound to Yjs per block. Paragraphs, headings and bullets only; no auth beyond a name field; two web replicas behind a local proxy.

**The hardest part is the editor binding.** TipTap's standard Yjs binding ties a whole document to one Yjs doc. Here each block has its own, so the spike must build a binding that maps each top-level node to its block's Yjs text and turns structure edits into protocol messages. Start there.

| Test | Pass when | From |
| --- | --- | --- |
| Same paragraph, two browsers on different replicas | Both end identical with both edits | AC-2.4.1 |
| Offline 2 minutes while restructuring, then reconnect | Edits merge; nobody's text is lost | AC-2.4.4 |
| API Markdown write while two people type | Typing stays; the write lands; open editors see it | AC-2.4.5, FR-2.8.3 |
| Split during typing, join during typing, delete during typing | Every rule in Conflict rules holds; no characters lost | This doc |
| 20 scripted editors, 5 minutes, 1 MB doc | Identical end state; 95th percentile under 1 s | AC-2.N.2 |
| Kill one replica mid-session | Clients reconnect to the other and resume | TD-2 Runtime |

**Decision gate.**

- **All pass:** confirm ADR-1, ADR-9, ADR-11, ADR-12 and ADR-14, and keep the spike's binding and protocol code as the starting point.
- **Only the binding is too hard:** fall back to one Yjs doc per wiki doc. Text and structure would then both live in one Yjs doc, synced by a standard provider, and block rows would be written from it after each save. That keeps live editing and loses only row-level structure control.
- **Merging fails:** revisit ADR-1 entirely before building.

## Changes to other docs

This protocol needs a few additions elsewhere. They are listed here and not yet made: TD-1 and TD-2 belong to the previous account, and TD-3 should change once this protocol is reviewed.

| Doc | Change |
| --- | --- |
| TD-1 | `blocks.merged_into` (for joins) and a `content_etags` table: `doc_id`, `etag`, `markdown`, `created_at`, kept 24 hours |
| TD-1 | `docs` and `stories` rows are the structure lock for their blocks |
| TD-2 | A Node helper sidecar in the web and worker pods (ADR-16) |
| TD-3 | `PUT /docs/{doc}/content` returns `412 etag.expired` and requires `If-Match` (`428`); the WebSocket messages are as in this doc |

## Open questions

None. Answered on 6 Dec 2026:

- Server-side Yjs runs in a Node helper sidecar (ADR-16).
- Typing into a deleted block offers **Restore**; the text is kept on the deleted row.
- Offline edits are kept in IndexedDB.
- The spike is 2 weeks, starting now, with no review first.
