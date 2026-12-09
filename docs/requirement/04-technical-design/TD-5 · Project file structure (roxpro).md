# TD-5 · Project file structure (roxpro)

Dec 6, 2026 · @qvanle

## Summary

The product's code is named **roxpro** and lives in `roxpro/`, beside the `example/prototype` it grew from. One folder holds everything: the Spring Boot backend (web and worker roles, TD-2), the React frontend, the Node Yjs helper (ADR-16), the API contract (TD-3), the end-to-end tests (AC-1 to AC-3) and the local stack.

This replaces TD-2's location. Deployment manifests live with the deployment tooling, not in this folder.

| Folder | Owns | Built with |
| --- | --- | --- |
| `backend/` | API, block sync, jobs, indexer | Gradle, Java 21 |
| `frontend/` | Every screen | npm, Vite, TypeScript |
| `helper/` | Server-side Yjs | npm, Node 22 |
| `api/` | OpenAPI contract | Spectral, generators |
| `e2e/` | Playwright suites per AC doc | npm |
| `deploy/` | Docker Compose stack and test realm | Docker |

## Names

One name everywhere, so a log line, a pod and a package all point at the same thing. The URL stays `/pma`: users keep their bookmarks, and the Keycloak client `pma` is reused (ADR-15).

| Thing | Name |
| --- | --- |
| Java package root | `com.example.roxpro` |
| Gradle project and group | `roxpro`, `com.example` |
| Frontend and helper packages | `@roxpro/frontend`, `@roxpro/helper`, `@roxpro/e2e` |
| Container image | `roxpro` (one image, roles by `ROX_ROLE`) and `roxpro-helper` |
| Kubernetes namespace and Deployments | `roxpro`; `roxpro-web`, `roxpro-worker` |
| Postgres database and StatefulSet | `roxpro`; `roxpro-postgres` |
| MinIO bucket | `roxpro-files` |
| OpenSearch index alias | `roxpro-docs`, `roxpro-stories` |
| Environment variables | `ROX_` prefix, unchanged from TD-2 (`ROX_ROLE`, `ROX_BASE_PATH`) |
| Public URL | the deployment's `/pma` address (unchanged) |

TD-2's namespace and Postgres names become `roxpro` and `roxpro-postgres`.

## Top-level tree

```
roxpust/                        this repo (src/, frontend/, example/ is a local ignored copy)
└── roxpro/
    ├── README.md              start here: run, test, layout, links to FR, AC and TD docs
    ├── Makefile               make up | test | e2e | api | lint | image
    ├── Dockerfile             frontend build → backend build → one roxpro image
    ├── .woodpecker.yml        CI: lint, test, image, e2e on compose, push digest
    ├── .editorconfig
    ├── .env.example           every ROX_ variable with a safe local value
    ├── package.json           npm workspaces: frontend, helper, e2e share one lockfile
    ├── api/                   OpenAPI contract (TD-3)
    ├── backend/               Spring Boot app, web and worker roles
    ├── frontend/              React app
    ├── helper/                Node Yjs sidecar
    ├── e2e/                   Playwright suites for AC-1, AC-2, AC-3
    ├── deploy/                compose.yaml, Keycloak test realm, seed data
    ├── docs/
    │   ├── adr/               one file per ADR (ADR-1 … ADR-16), short form
    │   └── links.md           where FR-1–3, AC-1–3 and TD-1–5 live
    └── tools/                 scripts: seed, reset, generate, release notes
```

The `roxpro/` folder is self-contained: nothing in it imports from the plugin, and the plugin does not import from it. That keeps the option of moving it to its own repo later with `git subtree split`.

## Backend

One Gradle project, not one per module. Module boundaries are Java packages checked by Spring Modulith (ADR-9). Data access uses an ORM: **Spring Data JPA with Hibernate** (ADR-17). Flyway still owns the schema, and Hibernate only validates it (`ddl-auto=validate`). TD-1's rules map onto JPA as follows:

- The `version` columns become `@Version` fields, so a stale write fails with 409 (FR-3.4.15).
- The owner-row structure lock becomes `@Lock(PESSIMISTIC_WRITE)` (TD-4).
- Partial indexes, composite foreign keys and triggers live in the Flyway SQL.
- A repository may use a native query where JPA cannot express something, such as `NOTIFY` or bulk purges.

```
backend/
├── build.gradle.kts
├── settings.gradle.kts
├── gradle/libs.versions.toml          every dependency version in one place
└── src/
    ├── main/java/com/example/roxpro/
    │   ├── RoxproApplication.java
    │   ├── identity/      users, OIDC, sessions, bootstrap admin, API tokens
    │   ├── project/       projects, keys, members, invites, gates, lifecycle
    │   ├── wiki/          docs, slugs, guard, templates, versions, snapshots, trash
    │   ├── blocks/        block rows, sync WebSocket, Markdown in and out, helper client
    │   ├── task/          stories, approvals, sprints, reports, filters
    │   ├── search/        OpenSearch queries and the indexer
    │   ├── files/         MinIO, attachments
    │   └── platform/      access, events, SSE, notifications, audit, jobs, errors, config, base path
    ├── main/resources/
    │   ├── application.yaml               shared settings
    │   ├── application-web.yaml           ROX_ROLE=web
    │   ├── application-worker.yaml        ROX_ROLE=worker
    │   └── db/migration/                  V001__identity.sql, V002__projects.sql, …
    ├── test/java/com/example/roxpro/      unit tests, same packages as main
    │   ├── ModularityTest.java            module boundaries (Spring Modulith)
    │   └── ArchitectureTest.java          project_id scoping, entities only in internal/, no field injection (ArchUnit)
    └── integrationTest/java/…             real Postgres, MinIO, OpenSearch via Testcontainers
```

Every module has the same three layers. Only the top-level package is visible to other modules:

```
task/
├── package-info.java          @ApplicationModule
├── TaskApi.java               what other modules may call
├── StoryMoved.java            events other modules may listen to
├── web/
│   ├── StoriesController.java implements the generated StoriesApi interface
│   └── SprintsController.java
└── internal/
    ├── StoryService.java      rules: status flow, version check, ranking
    ├── ApprovalService.java   gates, one pending per story
    ├── SprintService.java
    ├── StoryRepository.java   Spring Data JPA, always scoped by project_id
    └── Story.java             JPA entity; never leaves internal/
```

The generated OpenAPI interfaces and models land in `build/generated/openapi/` and are never committed. The frontend build is copied into `static/` only inside the Docker image.

## Frontend

A client-rendered single-page app: Vite builds static files, and React renders everything in the browser. There is no server-side rendering. The app is organised by feature, mirroring the backend modules, so a wiki change touches `features/wiki` and nothing else. Styling is CSS Modules plus one tokens file ported from `example/prototype/css/tokens.css`, with light and dark themes. API data is fetched and cached in the browser with TanStack Query, and live events refresh that cache.

```
frontend/
├── package.json
├── vite.config.ts                 base: '/pma/'
├── tsconfig.json
├── index.html
└── src/
    ├── main.tsx
    ├── app/
    │   ├── App.tsx
    │   ├── router.tsx             /:key/wiki, /:key/task, /:key/agent, /:key/plugin, /:key/settings
    │   ├── providers.tsx          query client, theme, current user, SSE connection
    │   └── shell/                 TopBar, ProjectSwitcher, TabBar, Bell, StatusBar
    ├── features/
    │   ├── identity/              profile, API tokens, admin pages
    │   ├── projects/              project list, settings, members, gates, templates
    │   ├── wiki/                  tree, page, properties bar, versions, trash, import
    │   ├── editor/                TipTap setup, per-block Yjs binding, sync client, offline queue
    │   ├── task/                  calendar, board, list, backlog, report, story drawer, approvals
    │   ├── search/
    │   ├── comments/              threads for docs and stories
    │   └── in-development/        Agent and Plugin placeholders (FR-1.4.11)
    ├── components/                shared UI, each as Name.tsx + Name.module.css
    │   ├── Button/  Pill/  Avatar/  Dialog/  Drawer/  Menu/  Table/  Toast/  …
    ├── styles/
    │   ├── tokens.css             colours, type, spacing, radii; light and dark
    │   └── base.css               reset and element defaults
    ├── lib/                       api client wrapper, sse.ts, ws.ts, time.ts, ids.ts
    └── api/generated/             TypeScript types from api/openapi.yaml (not committed)
```

Inside a feature: `pages/` for routed screens, `components/` for that feature's parts, `hooks/` for data access, and `*.test.tsx` beside the file it tests (Vitest and Testing Library).

## Helper, API, tests and deploy

```
helper/                         Node Yjs sidecar (ADR-16), reached over a Unix socket
├── package.json
├── Dockerfile                  roxpro-helper image
└── src/
    ├── server.ts               socket server, one endpoint per job
    ├── split.ts  join.ts       move text between blocks at a relative position
    ├── compact.ts              fold updates into a block's state, return plain text
    ├── markdown.ts             blocks ↔ Markdown, three-way merge plan (TD-4)
    └── *.test.ts

api/
├── openapi.yaml                info, security, tags, $refs
├── paths/                      identity, projects, wiki, task, search, files
├── components/                 schemas, parameters, responses
└── .spectral.yaml              lint rules (TD-3)

e2e/                            Playwright; one folder per AC doc
├── playwright.config.ts        baseURL http://localhost:8080/pma
├── fixtures/                   the AC fixture users, projects, CSV and zip files
├── ac-1/                       ac-1.1-sign-in.spec.ts … ac-1.8-subpath.spec.ts
├── ac-2/
└── ac-3/

deploy/
├── compose.yaml                app, helper, postgres, minio, opensearch, keycloak
├── keycloak/realm-test.json    test realm with the AC users
└── seed/                       SQL and files for the AC fixtures
```

Spec files are named after their AC section, and each test is titled with its AC ID (`AC-3.2.4 …`), so a CI failure names the scenario directly. Production manifests are not here; they live in aos under `manifest/services/roxpro`.

## Rules

| Rule | Detail | Checked by |
| --- | --- | --- |
| Folders depend one way | `frontend` and `backend` depend on `api`; `backend` calls `helper` only through `blocks`; `e2e` touches only the running stack | Build order; code review |
| Generated code is never committed | `backend/build/generated/`, `frontend/src/api/generated/` | `.gitignore`; CI regenerates |
| Java names | `PascalCase` classes, one public type per file, JPA entities inside internal/, records for API models and events, constructor injection | ArchUnit |
| SQL migrations | `V<NNN>__<what>.sql`, never edited after merge; a fix is a new file | Flyway checksum |
| TypeScript and CSS names | Components `PascalCase.tsx` with `PascalCase.module.css`; hooks `useThing.ts`; others `kebab-case.ts` | ESLint |
| Tests beside code | Java tests mirror the package; TS tests sit beside the file; end-to-end tests in `e2e/` by AC | CI layout check |
| One source per fact | Tokens only in `styles/tokens.css`; versions only in `libs.versions.toml` and `package.json`; error codes only in `api/` | Review |
| Docs | Each ADR in `docs/adr/` is about 20 lines and links its TD doc; FR, AC and TD stay in Claude docs, linked from `docs/links.md` | Review |

## Open questions

None. Answered on 6 Dec 2026:

- `roxpro/` stays a folder in the repository.
- The names stay as drafted: `roxpro`, the `ROX_` prefix and `/pma`.
- Data access uses an ORM, Spring Data JPA with Hibernate (ADR-17).
- The frontend is client-rendered only (Vite, React, CSS Modules) and uses TanStack Query.
- npm workspaces.

ADR-17 changes one TD-4 assumption: structure locks use JPA pessimistic locks instead of `select … for update` written by hand, with the same effect.
