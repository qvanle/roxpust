# Configuration

Roxpust reads every setting from an environment variable named `ROX_*`. The Compose file and the Helm chart set these
for you; this page is the reference for all of them.

Unless a row says otherwise, a missing variable takes its default. A value that is not valid stops the app at start,
with the name of the variable in the error.

## Where people reach it

| Variable | Default | Meaning |
| --- | --- | --- |
| `ROX_PUBLIC_ORIGIN` | `http://localhost:8080` | The address in the browser, with no trailing slash. Used in every link and redirect. |
| `ROX_BASE_PATH` | `/` | The path the app is served under, such as `/roxpust`. Set at start: one image serves any path. |
| `ROX_PORT` | `8080` | The port the app listens on. |
| `ROX_MANAGEMENT_PORT` | `9090` | Health and metrics (`/api/actuator/...`). Keep it off the public internet. |
| `ROX_COOKIE_SECURE` | `true` | Session cookies are `Secure`. Only `false` turns it off, for plain-http testing. |
| `ROX_TRUSTED_PROXIES` | `127.0.0.1,::1` | Addresses or ranges (CIDR) of the proxies whose `X-Forwarded-For` is believed, such as `10.0.0.0/8`. |

## Database

| Variable | Default | Meaning |
| --- | --- | --- |
| `ROX_DB_URL` | `postgresql://localhost:5432/roxpust` | A Postgres connection URL. `sslmode=require` and `verify-full` work; the system's CA store is trusted. |
| `ROX_DB_USER` | `roxpust` | The user. Overrides any user in the URL. |
| `ROX_DB_PASSWORD` | `roxpust` | The password. Overrides any password in the URL. Set it: the default is public. |
| `ROX_DB_POOL_SIZE` | `10` | Connections per instance, from 1 to 500. |

Migrations run at start, under a lock, so several instances may start together.

## Sign-in

| Variable | Default | Meaning |
| --- | --- | --- |
| `ROX_AUTH_LOCAL` | `true` | Email and password accounts. Set `false` when only an identity provider signs people in. |
| `ROX_AUTH_SIGNUP` | `invite` | `invite`: a site admin invites each account. `open`: anyone can make one. |
| `ROX_OIDC_ISSUER` | *(off)* | The OpenID Connect issuer URL. Setting it turns on single sign-on. |
| `ROX_OIDC_CLIENT_ID` | | The client ID at the provider. Required with an issuer. |
| `ROX_OIDC_CLIENT_SECRET` | | The client secret. |
| `ROX_OIDC_SCOPES` | `openid,profile,email` | Scopes requested. |
| `ROX_OIDC_ALLOWED_DOMAINS` | *(any)* | Comma-separated email domains allowed to sign in with SSO. |
| `ROX_OIDC_CLAIM_SUBJECT` | `sub` | The claim that identifies the person. |
| `ROX_OIDC_CLAIM_EMAIL` | `email` | The claim for the email. |
| `ROX_OIDC_CLAIM_NAME` | `name` | The claim for the display name. |
| `ROX_OIDC_CLAIM_AVATAR` | `picture` | The claim for the picture. |
| `ROX_BOOTSTRAP_ADMIN_USER` | *(off)* | A break-glass site admin, with no account row. Use it when no site admin can sign in. |
| `ROX_BOOTSTRAP_ADMIN_PASSWORD_HASH` | | Its password, as a bcrypt or argon2 hash. A plain-text `ROX_BOOTSTRAP_ADMIN_PASSWORD` stops the app. |

The first start with no accounts logs a one-time setup link for the first site admin. `roxpust setup-link` makes a new
one while there are no accounts.

## Files

| Variable | Default | Meaning |
| --- | --- | --- |
| `ROX_STORAGE_ENDPOINT` | *(off)* | The S3-compatible endpoint the app reaches, such as `http://minio:9000`. Unset, files are off and file calls answer 503. |
| `ROX_STORAGE_PUBLIC` | the endpoint | The endpoint browsers reach. It is signed into their links, so it must be the host they use. |
| `ROX_STORAGE_BUCKET` | `roxpust` | The bucket. The app creates it on first use. |
| `ROX_STORAGE_REGION` | `auto` | The region the signature uses. |
| `ROX_STORAGE_KEY`, `ROX_STORAGE_SECRET` | | Access keys for the bucket. Required with an endpoint. |

The bucket must be private and allow `PUT`, `GET` and `HEAD` from `ROX_PUBLIC_ORIGIN` (CORS). Uploads go straight to the
bucket through links valid for 15 minutes; downloads are links valid for 5 minutes.

## Search

| Variable | Default | Meaning |
| --- | --- | --- |
| `ROX_SEARCH_URL` | *(off)* | A Meilisearch instance, such as `http://meilisearch:7700`. Unset, search answers 503. |
| `ROX_SEARCH_KEY` | | The Meilisearch master key. |
| `ROX_SEARCH_INDEX` | `roxpust` | The index name. Letters, digits, `-` and `_`. |
| `ROX_SEARCH_INDEXER` | `true` | Whether this instance keeps the index up to date. Only `false` turns it off. |

## Roles and logs

| Variable | Default | Meaning |
| --- | --- | --- |
| `ROX_ROLE` | `all` | `all` serves and runs the jobs. `web` serves only. `worker` runs the jobs (and the indexer) and serves too. |
| `ROX_LOG_FORMAT` | `ecs` | `ecs` writes JSON logs. Any other value writes text. |
| `RUST_LOG` | `info` | Log filter, for example `roxpust=debug`. |

## Test-only settings

| Variable | Meaning |
| --- | --- |
| `ROX_E2E=1` | Enables the endpoints that move the clock and run jobs. Refused unless `ROX_PUBLIC_ORIGIN` is localhost. |
| `ROX_E2E_ALLOW_ANY=1` | Lets `ROX_E2E` run against another origin. Do not use it. |

## Settings the image sets

| Variable | Value | Meaning |
| --- | --- | --- |
| `ROX_STATIC_DIR` | `/app/static` | The built web app. |
| `ROX_REQUIRE_BUILD_INFO` | `true` | Refuse to start without the web app. |
