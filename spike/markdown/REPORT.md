# Spike #176: Markdown, keep the helper or port it

**Verdict: port it to Rust.** A line-by-line port writes byte-identical Markdown and reads Markdown into the same
blocks. The differences that remain are listed below; none changes the words in a document.

`./run.sh` (needs roxpro beside this repo, with `node_modules`). `SEED`, `N` choose the random cases, `SHOW=n`
prints differences. It exits 1, because the differences below are counted and not hidden.

**Acceptance (decided by the user, 8 Dec 2026):** the fixed corpus must match exactly; in random cases the same words
with rarely different formatting, and `{}` for non-object directive arguments, are accepted. This replaces R3's "stays
as a sidecar" for these differences. Checked on 8 Dec 2026: all 369 fixed bodies parse and init identically on seeds 1,
7, 42 and 1234, and a one-off parse-then-render round trip of the same bodies (not part of `run.sh`) had no
differences. The seeded docs have no bodies, so they add nothing to the corpus. The helper can be removed only after
the operations listed as not ported are ported too.

## What was ported

`parse`, `init`, `render`, `renderMany` and `plan`: all of `markdown.ts` and `plan.ts`, on the yrs code of #175.
The parser is roxpro's own and not CommonMark, so `pulldown-cmark` and `comrak` were not used (a change from the
plan). `initMany`, `compactMany` and the other helper operations were not part of this spike.

## R1: parity, over seeds 1, 7, 42 and 1234

Corpus per seed: 369 fixed Markdown bodies (the 13 templates, strings from the helper's tests and the e2e specs),
3,000 random documents (many of them broken Markdown), 3,000 random inline strings, 3,000 renders and 300
`renderMany` of blocks edited by two people at once, 3,000 merge plans. Yjs bytes are compared by what they load to.

| Area | Result |
|---|---|
| `render`, `renderMany` (Markdown out) | identical in all cases |
| `parse`, `init` | identical, except non-object directive arguments (1) |
| `plan`, no emoji | 0 to 1 differences per 3,000, formatting only (2) |
| `plan`, with emoji, against the helper | the helper itself corrupts 231 to 289 of 3,000 (3) |
| `plan`, with emoji, against a corrected copy | 1 to 3 differences per 3,000, formatting only (2) |

1. `:::file 7` or `:::doc [1]`: the helper passes the number or array through as the block's attributes; the port
   gives `{}`. 80 to 101 of the 3,000 random documents, which write such arguments on purpose.
2. yjs and yrs disagree when text is inserted where two people changed the formatting at the same time: the same
   words, other marks. 7 of 12,000 plans against the corrected copy. In the cases read, yjs keeps a bold or link
   that the insert asked to clear, and yrs clears it.
3. **A bug in roxpro, fixed after the spike** (branch `fix/helper-emoji-split`, not pushed; the table above was
   measured without the fix). `plan.ts` diffs text by UTF-16 unit, so changing one emoji to another that
   shares its first half writes broken text: `deploy 😀` to `deploy 😁` gives `deploy ��`. It affects Markdown writes
   through the API. The port works on whole characters. `reference.mjs` makes the corrected copy of `plan.ts`.
   The random cases hit it often because they use a handful of emoji; real writes will far less.

## R2: memory and time (macOS, Node 26, release build)

| Load | Node helper | Rust |
|---|---|---|
| one small request | 96 MiB, 0.21 s | 3 MiB, 0.00 s |
| 3,000-block document, parse and render | 153 MiB, 0.82 s | 29 MiB, 0.09 s |
| 10,038 requests in a row | 273 MiB, 2.65 s | 74 MiB, 0.53 s |

Peak resident size of a process that reads all requests at once, so the larger rows include the input. These do not
compare with the running helper container, which idled at about 21 MiB by `docker stats`: that is the real saving
to expect when it is removed, plus the Unix socket and one image.

## R3: sidecar or not

Parity is good enough to drop the sidecar. If any difference above is not acceptable, the fallback is to keep the
helper for `plan` only: `render` and `parse` can move on their own.

## For the real port

- Port by hand and keep this harness until the helper is gone: it is the specification.
- JavaScript behaviour that had to be copied: what counts as white space and as `.`, `encodeURI`/`decodeURI`, the
  key order of marks, and `1024.0` printing as `1024`.
- Documents already stored with the emoji corruption stay corrupted; the port does not repair them.
