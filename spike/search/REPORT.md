# Spike #178: Meilisearch for docs and stories

**Verdict: use Meilisearch (v1.60.0).** All four requirements are met. It matches near-spellings and has no stemmer,
so some results differ from today's OpenSearch.

`./run.sh` (needs Docker; `MEM=512m` limits memory; `./run.sh down` removes the container).

Data: 10,000 docs and 20,000 stories, generated in Vietnamese and English, 30.8 MB of title and body, plus fixtures
modelled on the AC-2.7 tests. The vocabulary is small, so a real corpus will probably give a larger index.

**Accepted by the user, 8 Dec 2026**, including the R2 limit: a title ranks first only when title and body match the
same words.

## Requirements

| | Result |
|---|---|
| R1 marks | Pass: `duong` and `đường`, `da nang` and `Đà Nẵng` (đ/Đ too), upper case and NFD input, with the highlight on the marked word |
| R2 title first | Pass when both match the same words. But a body with *all* the words ranks above a title with only some |
| R3 filters, snippet | Pass: project, type, author, status, archived; the highlight converts to `SnippetPart` |
| R4 memory, size | Below |

AC-2.7 and n1 queries: the expected hit comes first in every one, including story references (`ALP-9000`).

| Measure | Value |
|---|---|
| Memory, empty or just restarted | 15 MiB |
| Memory after indexing | about 100 MiB anonymous, 107 to 163 MiB by `docker stats` |
| Memory after 800 queries | about 160 MiB anonymous |
| Index on disk | 235 MB |
| Indexing 30,018 entries | 12.5 s |
| Query p95, 1 and 10 at a time | 52 ms and 187 ms (target 500 ms) |
| One write to searchable | about 30 ms (AC-2.7.3 allows 10 s) |

For comparison, roxpro's OpenSearch container used about 853 MiB when idle.

**Memory limit: give it 512 MiB.** With 256 MiB it indexed and answered, then was killed for lack of memory when a
settings change re-indexed everything. 384 MiB passed once.

## Settings to use

- `searchableAttributes`: `ref`, `title`, `body` (in this order)
- `filterableAttributes`: `projectId`, `type`, `status`, `author`, `archived`, `kind`, `number`
- `rankingRules`: `words`, `typo`, `proximity`, `attributeRank`, `sort`, `wordPosition`, `exactness`
- `typoTolerance`: on, with `disableOnNumbers`
- Rebuild into a second index and swap, as the alias switch does today (tested).

Meilisearch's default rules also passed these checks, so the tuning is not proven necessary by this data.

## Where behaviour differs from OpenSearch

1. **Near-spellings match.** A search for one generated word also returns words one or two characters away. The
   right hit is first, but a test that expects exactly one result can fail if such words exist.
2. **No stemmer.** `runbooks` finds `runbook` only through typo tolerance, which needs five letters: `disks` does not
   find `disk`. The singular finds the plural by prefix. Turning typo tolerance off loses the plural case of AC-2.7.1.
3. **Snippets are cut by words**, not characters: up to about 190 characters at 30 words, against 160 today. The
   backend can use fewer words or trim.

## Not tested

- The `extra` field of stories, which roxpro also searches. Add it after `body`.
- A story reference with a project's old key (today a second clause on `number`; here it needs a second query).
- The indexer reading events, and the browser tests against a real stack.
- Backup and upgrade of Meilisearch data. A full re-index from Postgres is the simple way back.
