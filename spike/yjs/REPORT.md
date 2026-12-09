# P0 spike: can yrs replace the Node Yjs helper? (pma #175)

8 Dec 2026. yrs 0.28.2 against yjs 13.6.33, the version in roxpro. Run: `./run.sh` (`SEED`, `N` change the scenarios).

## Answer

**Yes, use yrs.** Nothing has to stay in another runtime for the Yjs operations.

**Acceptance (decided by the user, 8 Dec 2026):** "same content and same state vector after loading" replaces the
card's "encoded states are equal". #175 is closed on that criterion.

## Method

Node generates random concurrent editing sessions (Vietnamese, emoji, marks, links, mentions; reordered, repeated and
missing updates) and records what roxpro's `helper/src/yops.ts` answers. Rust repeats each operation with yrs. The
browser's yjs loads the yrs output and compares. Four seeds, about 41,000 cases, no panics.

## Results

Four seeds, against roxpro with the two helper fixes below.

| Operation | Result |
| --- | --- |
| compact, sync, stale, apply, init | Same content and state vectors (blocks with a missing update: see below) |
| split, join, edit, relative positions, comment spans | Same |
| Late join | Text same in every case; formatting differs in about 5% |

## Not equal

1. **Bytes.** Encoded states are usually not byte-identical, so the card's "encoded states are equal" is not met
   literally. yrs does not give the same bytes in two of its own runs. The browser loads the same document.
   Replaced by the accepted criterion above.
2. **Missing update.** While a block has a gap, yrs often reads more text than yjs (cause not confirmed). In the
   filled-gap cases both agreed. It could affect the search text and server edits made during the gap.
3. **Late-join formatting.** Not yet determined which side is right.
4. **State vectors.** yrs may list a client at clock 0. Equal in meaning; do not compare the bytes.

## Notes for the port

- Set `OffsetKind::Utf16`. The yrs default counts bytes.
- yrs 0.28.2 needs a newer compiler than 1.93; pinned to 1.95 here.
- Rust strings cannot hold half a surrogate pair, which JavaScript strings can.

## Bugs found in roxpro, fixed

Fixed in roxpro commit `c7f0cae` (branch `fix/helper-latejoin-spans`, not pushed), with helper tests.

1. **`lateJoin` could lose a late edit.** yjs can fire a second change event after formatting cleanup, and the code
   kept the last one. It differed from yrs in 233 of 3,000 late joins. It now keeps the first. Seen only with random
   multi-editor histories; real frequency unknown.
2. **`spans` quoted the wrong text after a mention.** It sliced `toString()`, which leaves mentions out, with positions
   that count them. A mention now reads as `@label`.

## Not covered

The Markdown operations (`parse`, `render`, `plan`: card #176), real recorded traffic, performance and memory, and an
index inside a surrogate pair.
