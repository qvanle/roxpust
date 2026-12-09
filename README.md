<div align="center">

<img src="frontend/public/favicon.png" alt="Roxpust logo" width="120" />

# Roxpust

**Docs and sprints in one place.** A wiki and a task tracker in one self-hosted app.

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust 2024](https://img.shields.io/badge/Rust-2024-orange.svg)](https://www.rust-lang.org/)
[![PostgreSQL 16](https://img.shields.io/badge/PostgreSQL-16-336791.svg)](https://www.postgresql.org/)

</div>

---

Write docs as a tree. Plan work in a backlog and sprint board. Keep both searchable, shared, and under version history.
Roxpust is one Rust binary with Postgres, and it runs anywhere Docker or Kubernetes does.

## Install

### Docker Compose

```bash
mkdir roxpust && cd roxpust
curl -fsSLO https://raw.githubusercontent.com/qvanle/roxpust/main/deploy/compose/compose.yaml
curl -fsSL https://raw.githubusercontent.com/qvanle/roxpust/main/deploy/compose/.env.example -o .env
# edit .env: set POSTGRES_PASSWORD and MEILI_MASTER_KEY (openssl rand -hex 24), and MINIO_ROOT_PASSWORD for files
docker compose --profile minio up -d
docker compose logs roxpust | grep "first site admin"    # the one-time setup link
```

Open the setup link, make the first account, and you are a site admin. Without files, leave out `--profile minio`.

### Helm

```bash
helm install roxpust oci://ghcr.io/qvanle/charts/roxpust --version 0.1.0 \
  --set ingress.host=roxpust.example.com \
  --set database.url='postgresql://db.example.com:5432/roxpust?sslmode=require' \
  --set database.existingSecret=roxpust-db
```

Create the database Secret first, with a `password` key. The [configuration reference](docs/configuration.md) lists
every setting, and the chart's `values.yaml` shows how each one maps to it.

## Features

| Area | What you get |
| --- | --- |
| **Wiki** | A tree of docs with templates, history, comments, mentions, trash and archive |
| **Files** | Attachments of any size, sent straight to S3-compatible storage through short-lived signed links |
| **Search** | Full-text search across docs and stories, typo tolerant, with access checked on every hit |
| **Backlog and sprints** | A ranked backlog, sprint board and list, calendar, reports and burndown |
| **Import and export** | Markdown and CSV import with a preview before anything is written; Markdown, PDF and CSV export |
| **Access** | Owners, admins, members and guests per project. Sign in with email and password, or any OpenID Connect provider |
| **API** | A documented REST API (OpenAPI) with personal access tokens |

## Configuration

Everything is an environment variable named `ROX_*`. The full reference, with defaults, is
[docs/configuration.md](docs/configuration.md).

The settings most installs change:

| Variable | Why |
| --- | --- |
| `ROX_PUBLIC_ORIGIN` | The address people use, such as `https://docs.example.com` |
| `ROX_BASE_PATH` | Serve under a sub-path, such as `/roxpust`. Default `/` |
| `ROX_DB_URL`, `ROX_DB_PASSWORD` | Your Postgres |
| `ROX_AUTH_SIGNUP` | `invite` (default) or `open` |
| `ROX_OIDC_ISSUER`, `ROX_OIDC_CLIENT_ID`, `ROX_OIDC_CLIENT_SECRET` | Single sign-on |
| `ROX_STORAGE_*` | An S3-compatible bucket for files |
| `ROX_SEARCH_URL`, `ROX_SEARCH_KEY` | A Meilisearch for search |

## Development

You need Docker with Compose, Rust (see `rust-toolchain.toml`) and Node 22.

```bash
make up      # the development stack: Postgres, MinIO, Meilisearch and a Keycloak with test accounts
make seed    # test projects and people
make test    # unit tests
make lint    # rustfmt and clippy, warnings are errors
make it      # integration tests against the stack
make e2e     # browser tests against the stack, with fresh data
make down    # stop the stack and delete its data
```

The development stack lives in [`deploy/dev`](deploy/dev). Its passwords and realms are for testing only.

Frontend tests run with `npm --workspace frontend run test`, and the type check with `npm --workspace frontend run lint`.

## Architecture

- **Backend:** Rust 2024 with axum and sqlx. One binary serves the API, the live channels and the web app.
- **Frontend:** React with Vite, built into the same image.
- **Data:** Postgres holds everything, including events and jobs. Files live in an S3-compatible bucket. The search index is
  rebuilt from Postgres when needed.
- **Scaling:** run `ROX_ROLE=web` replicas for traffic and one or more `worker` replicas for the schedule and the search
  indexer. The Helm chart's `split` mode does this.

## Contributing

Issues and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md). To report a security problem, see
[SECURITY.md](SECURITY.md).

## License

Roxpust is released under the [MIT License](LICENSE).
