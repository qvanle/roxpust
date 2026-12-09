# roxpust is the real implementation (8 Dec 2026)

Decided by the user. This replaces the strangler plan (Java and Rust side by side) wherever an older document or pma
card describes it.

| Topic | Decision |
| --- | --- |
| roxpro and roxpust | roxpro is the prototype. roxpust is the real implementation, in Rust only |
| Java | None at runtime: no shared database, sessions or routes |
| Behaviour | Where roxpro and the FR, AC or TD documents disagree, roxpro wins |
| Stale writes | As roxpro: 409 `version.conflict` for entities; 428 and 412 only for Markdown content ETags |
| Live data | None to take over |
| Frontend | roxpro's React app, kept as it is, so the API stays the same |
| Source files | The parts roxpust needs are copied in and owned here: `openapi.yaml`, test realms, seed, e2e tests, frontend. roxpro's SQL is reference only |
| roxpro folder | `example/roxpro` is a local reference copy, ignored by git |
| Database | A clean new schema, designed one phase at a time |
| Technology | yrs, Meilisearch, Typst, Cloudflare file storage |
| pma | New cards for P1 to P5, then the cards they replace are deleted. P0 cards stay |

## Card numbers

Replaced on 8 Dec 2026. Older documents use the old numbers. Add 25 to an old number to get the new one: #180 to #204
became #205 to #229, in the same order.

| Old | New | Phase |
| --- | --- | --- |
| #180 to #185 | #205 to #210 | P1 Foundation |
| #186 to #190 | #211 to #215 | P2 Wiki and live editing |
| #191 to #195 | #216 to #220 | P3 Task |
| #196 to #200 | #221 to #225 | P4 Files, search, import and export |
| #201 to #204 | #226 to #229 | P5 |

Two cards are new in substance: #210 (frontend served, AC-1 green) and #227 (every Must scenario green).

## Notes

- The P0 session-sharing findings (#179) no longer apply. Its findings on UTC database sessions and on giving each job
  one owner still apply between Rust instances.
- The project tracker still has an old title for the hardening phase.
