<div align="center">

<img src="frontend/public/favicon.png" alt="Roxpust logo" width="120" />

# Roxpust

**A wiki and task tracker that keeps your docs and your sprints in one place.**

Write docs as a tree, plan work in a backlog and sprint board, and keep both searchable, shared and under version
history, all in one self-hosted app.

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust 2024](https://img.shields.io/badge/Rust-2024-orange.svg)](https://www.rust-lang.org/)
[![PostgreSQL 16](https://img.shields.io/badge/PostgreSQL-16-336791.svg)](https://www.postgresql.org/)

</div>

---

## Why Roxpust

- **One app for docs and delivery.** Wiki pages, stories, sprints and reports share one database and one search.
- **Fast by design.** A single Rust binary serves the API, live sync and the web app. Thousands of docs and stories
  stay responsive.
- **Live, everywhere.** Edits and comments appear for everyone at once, over WebSocket and server-sent events.
- **Self-hosted.** Your data stays in your Postgres, your bucket and your search index.
- **Built to be run.** A `docker compose` stack brings up every dependency locally, and the test suite runs against it.

## Features

| Area | What you get |
| --- | --- |
| **Wiki** | A tree of docs with templates, version history, comments, mentions, trash and archive |
| **Files** | Attachments with no size limit set by the app, sent straight to S3-compatible storage through short-lived signed links |
| **Search** | Full-text search across docs and stories, with snippets, typo tolerance and access checks on every hit |
| **Backlog and sprints** | Ranked backlog, sprint board and list, calendar, reports and burndown |
| **Import and export** | Markdown and CSV import with a preview before commit; Markdown, PDF and CSV export |
| **Access** | Owners, admins, members and guests per project; sign-in through any OpenID Connect provider |
| **API** | A documented REST API (OpenAPI) with personal access tokens |

## Quick start

You need Docker with Compose, plus Rust (see `rust-toolchain.toml`) if you want to build outside the container.

```bash
git clone https://github.com/qvanle/roxpust.git
cd roxpust
make up      # builds the app and starts Postgres, MinIO, Meilisearch and Keycloak
make seed    # loads test projects and people
```

Open **http://localhost:8080/pma/** and sign in with one of the test accounts listed in
[`deploy/dev/keycloak/realm-test.json`](deploy/dev/keycloak/realm-test.json).

Stop the stack and delete its data with `make down`.

## Configuration

Roxpust reads its settings from environment variables. The local stack's values are in
[`deploy/dev/compose.env`](deploy/dev/compose.env), and they are for testing only.

| Variable | Purpose |
| --- | --- |
| `ROX_BASE_PATH` | The path the app is served under. The frontend is built for it, so it is fixed at build time. Default `/pma` |
| `ROX_PUBLIC_ORIGIN` | The public address users reach, for example `https://docs.example.com` |
| `ROX_DB_URL` | The Postgres connection URL |
| `ROX_OIDC_ISSUER`, `ROX_OIDC_CLIENT_ID`, `ROX_OIDC_CLIENT_SECRET` | Your OpenID Connect provider |
| `ROX_STORAGE_ENDPOINT`, `ROX_STORAGE_PUBLIC`, `ROX_STORAGE_BUCKET`, `ROX_STORAGE_KEY`, `ROX_STORAGE_SECRET` | An S3-compatible bucket for files. Unset, files are off and everything else works |
| `ROX_SEARCH_URL`, `ROX_SEARCH_KEY` | A Meilisearch instance for search |
| `ROX_ROLE` | `web`, `worker` or `all`. Run one `worker` for background jobs and the search indexer |

`ROX_E2E=1` enables test-only endpoints that move the clock and run jobs. Never set it outside a test environment.

## Architecture

```
         browser
            │  HTTPS, WebSocket, SSE
   ┌────────▼────────┐        ┌─────────────┐
   │  roxpust (web)  │◀──────▶│ PostgreSQL  │  all data, events, jobs
   └────────┬────────┘        └──────▲──────┘
            │ signed URLs           │
   ┌────────▼────────┐        ┌─────┴───────┐
   │ S3-compatible   │        │ roxpust     │  jobs, search indexer
   │ storage (files) │        │ (worker)    │
   └─────────────────┘        └─────┬───────┘
                                    │
                             ┌──────▼──────┐
                             │ Meilisearch │  search index, rebuildable
                             └─────────────┘
```

- **Backend:** Rust 2024 with axum and sqlx. Migrations run on start, under an advisory lock.
- **Frontend:** React with Vite, built into the same image and served by the app.
- **Storage:** Postgres holds everything. Files go to S3-compatible storage. Search is rebuilt from Postgres if lost.

## Development

```bash
make build     # release build
make test      # unit tests
make lint      # rustfmt and clippy, warnings are errors
make run       # run the app against the local stack's database
make it        # integration tests against the stack
make e2e       # browser tests (Playwright) against the stack, with fresh data
```

Frontend tests run with `npm --workspace frontend run test`, and the type check with `npm --workspace frontend run lint`.

## Contributing

Issues and pull requests are welcome. Please run `make lint test` before you open a pull request, and add a test for
any behaviour you change.

## License

Roxpust is released under the [MIT License](LICENSE).
