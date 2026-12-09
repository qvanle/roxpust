# TD-2 · Architecture overview

Dec 6, 2026 · @My

## Summary

rox workspace is one Spring Boot application built as a single image, which serves the React app, the REST API, live sync and live updates under `/pma`. The same image runs in two roles: **web** handles requests and scales out, and **worker** runs the background jobs and the search indexer as one instance. Postgres holds all data (TD-1). Cloudflare R2 holds files (MinIO on a local stack), Meilisearch serves search, and Keycloak signs people in.

In production it runs behind the cluster's ingress at `/pma`, deployed by GitOps, and replaces the earlier task and wiki tools. For tests it runs as a Docker Compose stack with the same image.

Choices marked *(proposed)* need sign-off; the rest follow from FR-1 to FR-3, TD-1 or how aos already runs.

## System diagram

Browsers and tools reach the app only through the ingress. The app is the only thing that talks to the data stores.

&#91;embedded content: system overview · production on the rum cluster\]

The local stack has the same shape in one Compose file, with one app container running both roles.

## Components

| Component | Runs as | Owns | Talks to |
| --- | --- | --- | --- |
| React app | Static files inside the app image, built with Vite `base=/pma/` | Every screen; the block editor (TipTap with a Yjs binding per block); live updates over SSE | The app's REST API, WebSocket and SSE |
| App, web role | Spring Boot 3, Java 21; 2 replicas | REST API, sign-in, sessions, tokens, access checks, the guard, gates, block sync over WebSocket, SSE streams, file upload and download | Postgres, object storage, Meilisearch (queries), Keycloak |
| App, worker role | Same image, `ROX_ROLE=worker`; 1 replica | The 12 jobs in TD-1, the search indexer, block compaction | Postgres, object storage, Meilisearch (writes) |
| Postgres 16 | StatefulSet `rox-postgres` in its own namespace, like `pma-postgres` today | All data (TD-1), sessions, the events table, job locks | — |
| MinIO | StatefulSet, one bucket per environment | Attachments; WAL archives and dumps (ADR-8) | — |
| Meilisearch | Single node, 512 MiB (card #222); lost data is rebuilt from Postgres | The search index; rebuilt from Postgres when needed | — |
| Keycloak | Existing OpenID Connect provider | Sign-in (OIDC) | — |
| Ingress | Existing cluster ingress | TLS, access limited to the internal network, routing `/pma` to the app | App, web role |
| roxctl and agents | Outside the cluster | Call the REST API with personal tokens | Ingress |

There is no Redis, message broker or separate sync server. Postgres `LISTEN/NOTIFY` carries live changes between replicas (see Runtime), which keeps the service count low.

## Runtime

Any web replica can serve any user, because live changes travel through Postgres rather than through replica memory. That removes sticky sessions and a separate message broker.

**Roles.** `ROX_ROLE` picks what a process runs. `web` serves HTTP, WebSocket and SSE. `worker` runs scheduled jobs (with ShedLock, so a second worker would idle safely) and the search indexer. Locally one process can run both (`ROX_ROLE=all`).

**Live changes, step by step:**

1. A browser sends a block change over its WebSocket to whichever web replica it reached.
2. That replica checks access and the block version. In one transaction it writes the change (`block_updates` or the block row) and an `events` row, then issues `NOTIFY rox_events` with the event ID only, since NOTIFY payloads are capped at 8 KB.
3. Every web replica is listening. Each reads the event by ID and forwards it to its own clients that follow that doc (WebSocket) or project (SSE).
4. The worker's indexer reads the same `events` rows in order and updates Meilisearch.
5. A client that drops reconnects with its last event ID, gets what it missed from `events` (kept 24 hours), and re-syncs any block whose version moved.

**When a dependency fails:**

| Down | Effect |
| --- | --- |
| Postgres | The app answers 503; nothing is saved; clients keep local edits and retry (FR-2.4.4) |
| Meilisearch | Search shows "temporarily unavailable"; everything else works; the indexer catches up from `events` |
| MinIO | Uploads and downloads fail with a clear message; docs and stories still work |
| Keycloak | New sign-ins fail; existing sessions and tokens keep working; the bootstrap admin can still sign in (FR-1.3.2) |
| Worker | Jobs and indexing pause; the web role is unaffected; jobs catch up on restart |

**Scale.** Two web replicas and one worker cover the FR targets (20 editors in one doc, a 2-second 95th percentile). If `LISTEN/NOTIFY` becomes a bottleneck, replace it with Redis pub/sub without changing the events table.

## Main request paths

Every request passes the same chain: the ingress with TLS, then the app's auth filter (session cookie or Bearer token), then the project resolver (key → `project_id`, redirect if it is an old key), then the role check, then the handler. The prefix `/pma` is **not** stripped: the app is built for it (FR-1.8),.

| Path | What happens |
| --- | --- |
| Sign-in | `/pma/` with no session → redirect to Keycloak (code flow + PKCE) → `/pma/auth/callback` → user matched by issuer and subject, created if new → server-side session, cookie `Path=/pma` → back to the page asked for |
| Page load | `/pma/<key>/wiki/...` → the app returns `index.html` for any client route (FR-1.8.9) → the React app loads assets from `/pma/assets/` and calls the API |
| API call | `/pma/api/...` with a cookie (plus CSRF token) or `Authorization: Bearer rox_...` → token looked up by prefix, hash checked, scope and the creator's current role applied → handler → JSON |
| Live edit | WebSocket `/pma/api/sync?doc=<id>` (or `story=<id>`) → initial block tree and Yjs states → changes flow as in Runtime |
| Live updates | SSE `/pma/api/projects/<key>/events` → board, tree, waiting list and bell updates |
| File download | `/pma/api/files/<id>` → access check on the owning doc or story → 302 to a storage URL signed for 5 minutes; the bucket is never public (FR-2.7.6, card #221) |
| File upload | Slot (pending `attachments` row, PUT URL signed for 15 minutes) → the browser PUTs to storage → complete (size read from storage, row ready); no size limit (card #221) |
| Search | `/pma/api/projects/<key>/search?q=` → Meilisearch query filtered by `projectId` → results re-checked for archived or deleted docs before returning |
| Markdown write | API `PUT` with Markdown → diffed against current blocks → applied as block changes → broadcast to live editors (FR-2.4.5) |

## Code and repo layout

One repository, and one deployable: a modular monolith. Modules have hard boundaries inside the codebase, so one can be split into its own service later if load demands it, without the cost of microservices now.

```
roxpust/
  api/openapi.yaml        the contract (TD-3); generates server interfaces and the TS client
  backend/                Spring Boot, Gradle
    identity/             users, sessions, OIDC, bootstrap admin, tokens
    project/              projects, keys, memberships, invites, lifecycle
    wiki/                 docs, slugs, guard, templates, versions, snapshots
    blocks/               block rows, Yjs merge, WebSocket sync, Markdown in and out
    task/                 stories, gates, approvals, sprints, reports
    search/               Meilisearch queries and the indexer
    files/                MinIO, attachments
    platform/             events, SSE, notifications, audit, jobs, config
  frontend/               React, TypeScript, Vite, CSS Modules, TipTap, dnd-kit
  e2e/                    Playwright suites for AC-1, AC-2, AC-3
  deploy/compose.yaml     local stack
  Dockerfile              builds frontend, then backend, into one image
```

| Rule | How it is kept |
| --- | --- |
| Modules call each other only through a public service package or domain events | Spring Modulith verification test fails the build otherwise |
| Every repository query is scoped by `project_id` | A shared base repository; an ArchUnit test bans raw queries outside it |
| The API and the TS client never drift | Both are generated from `api/openapi.yaml` in the build |
| Database changes only through Flyway | Versioned scripts in `backend/.../db/migration`; CI runs them on an empty database |

The CI pipeline (Woodpecker, as for other aos services) runs:

1. Unit tests.
2. Integration tests on real Postgres, MinIO and Meilisearch.
3. The image build.
4. The AC suites against the Compose stack.
5. A push of the image digest to the registry, after which the manifest repo is updated. A release needs every Must scenario green (AC docs).

## Deployment

Production is shipped by GitOps, with a base manifest and a cluster overlay. There is no staging, by decision; all testing runs on the local stack.

| Piece | Production (`rum` cluster) | Local stack (`deploy/compose.yaml`) |
| --- | --- | --- |
| App | Deployment `roxpust-web` (2 replicas) and `roxpust-worker` (1), same image digest | One container, `ROX_ROLE=all` |
| Image | Built by Woodpecker, pushed to the cluster registry, digest pinned in the overlay | Built locally or pulled by digest |
| Routing | Ingress rule for the `/pma` path, TLS, no strip-prefix | `localhost:8080/pma` |
| Postgres | Managed Postgres, or a StatefulSet outside any service mesh | `postgres:16` container |
| MinIO | StatefulSet with PVC, out of the mesh | `minio` container |
| Meilisearch | Single-node StatefulSet with PVC, out of the mesh, master key sealed | `meilisearch` container (card #222) |
| Keycloak | Existing OpenID Connect provider, with a client for the app | Keycloak container with a test realm and the AC fixture users |
| Secrets | SealedSecrets: OIDC client secret, DB password, MinIO keys, bootstrap admin hash | `.env.local`, never committed |
| Namespace | `roxpust` | — |

**Cutover.** The old task tool is removed outright, with nothing migrated from it by the app. The new app's route takes `/pma` in the same deployment change. The old wiki stays up read-only while it is copied by hand, then is retired.

## Cross-cutting

| Concern | Approach |
| --- | --- |
| Sign-in | Spring Security OAuth2 client, generic OIDC (FR-1.1); server-side sessions in Postgres (Spring Session JDBC); cookie `HttpOnly`, `Secure`, `SameSite=Lax`, `Path=/pma` |
| API tokens | `rox_<prefix>_<secret>`; argon2 hash of the secret; scope and the creator's role checked on each call (FR-1.7) |
| CSRF | Required for cookie requests that change data; not for Bearer tokens |
| Access | One `AccessService` answers "can this actor do this in this project" from the role matrix (FR-1); handlers never check roles themselves |
| Proxy trust | `X-Forwarded-*` accepted only from the ingress's network (FR-1.8.7) |
| Files | Signed URLs only after an access check, 15 minutes to upload and 5 to download; the bucket has no public access |
| Logs | JSON to stdout, collected by Loki; every line carries request ID, user ID and project key; no tokens or secrets |
| Metrics | Micrometer, scraped into the existing monitoring stack; dashboards for request time per endpoint, WebSocket sessions, event lag and indexer lag |
| Traces | OpenTelemetry to Tempo, covering request → Postgres, object storage and Meilisearch |
| Performance budget | Every endpoint and page load at the 95th percentile under 2 seconds (AC rule); an alert fires at 1.5 seconds *(proposed)* |
| Configuration | Environment variables only, prefixed `ROX_`; the same image everywhere; `ROX_BASE_PATH` is checked at startup against the build (FR-1.8.3) |
| Time | UTC in storage; project time zone for day boundaries; a clock bean the AC suites can move forward |

## Decisions

These continue the ADR numbering from TD-1.

| ADR | Decision | Status |
| --- | --- | --- |
| ADR-9 | Modular monolith: one repo, one image, module boundaries enforced by tests | Proposed |
| ADR-10 | Two roles from one image, 2 web and 1 worker to start: `web` (scaled) and `worker` (single) | Proposed |
| ADR-11 | Live fan-out through Postgres `LISTEN/NOTIFY` plus the `events` table; no Redis or broker | Proposed |
| ADR-12 | Block sync over WebSocket inside the app; no separate Yjs server | Proposed |
| ADR-13 | The app serves under `/pma` itself; the ingress does not strip the prefix | Follows FR-1.8 |
| ADR-14 | Own Postgres and Meilisearch StatefulSets (files on R2) in the `roxpust` namespace | Proposed |
| ADR-15 | Reuse the existing OIDC client; Vikunja is removed at once, with no migration from it | Confirmed |

## Open questions

None. Answered on 6 Dec 2026: the repo is this one; start with 2 web, 1 worker and one Meilisearch node; Vikunja is removed at once; Keycloak client `pma` is reused (ADR-15). ADR-9, ADR-11, ADR-12 and ADR-14 stay proposed until the TD-4 spike confirms live sync works on this layout.
