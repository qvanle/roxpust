# P1 Foundation

Requirement: P1 Foundation (pma project 29) #205, #206, #207, #208, #209, #210 · Cycle: none (no sprint is open)
Status: approved by the user, 8 Dec 2026 (the build plan: "i approve, build all step")

No independent review (Codex has no credit). `qa` has not reviewed the test plan.

## Goal

Every `e2e/ac-1/*.spec.ts` passes against roxpust, which serves the React frontend itself, with no Java anywhere.
Decisions: `docs/decisions/261208-rust-only.md`. The prototype (`example/roxpro`) wins over the FR, AC and TD
documents, and the frontend is unchanged, so the HTTP behaviour matches the prototype.

## Requirements

The pma cards are the source of truth; this is a short index.

| Card | Requirements |
| --- | --- |
| #205 scaffold | R1 container in its own compose stack · R2 JSON logs, health, readiness, metrics · R3 `make build/test/it/run` from a clean clone · R4 CI · R5 applies its own migrations on start |
| #206 contract-first API | R1 typed from `api/openapi.yaml`, drift fails the build · R2 same `problem+json` · R3 `ETag`/`If-Match` as the prototype |
| #207 sign-in | R1 sign-in creates a session · R2 12 h idle, 7 d absolute · R3 bootstrap admin · R4 API tokens · R5 CSRF · R6 `/v1/me` |
| #208 projects | R1 create, rename, archive, delete · R2 members, invites, roles · R3 an outsider gets 404 |
| #209 platform | R1 events and `LISTEN/NOTIFY` · R2 SSE replay · R3 notifications · R4 a job runs once across instances · R5 injectable clock |
| #210 frontend | R1 roxpust serves the frontend under the base path · R2 frontend and e2e tests live here · R3 one make target starts the stack, loads data and runs AC-1 |

## Approach

One Cargo package, one binary: axum 0.8, sqlx 0.8, tokio, Rust 1.95. Modules: `platform` (configuration, database,
logs, errors, clock, access, audit, events, SSE, jobs), `api` (types from the contract), `identity`, `project`,
`notify`, and `stubs`. Crates are added by the card that needs them.

Migrations are roxpust's own (`migrations/`, embedded, applied on start). The prototype's SQL is reference only.

| Migration | Card | Tables |
| --- | --- | --- |
| `0001_base` | #205 | `citext` |
| `0002_identity` | #207 | `users`, `api_tokens`, `sessions`, `audit_log` |
| `0003_projects` | #208 | `projects`, `project_keys`, `memberships`, `invites`, `user_project_prefs`, `gates`, `api_token_projects`, `events`, `notifications` |
| `0004_platform` | #209 | `job_locks` |

Copied from the prototype and owned here afterwards: test realms (#205), `openapi.yaml` and lint rules (#206), seed
data rewritten to the new schema (#207, #208), frontend and e2e tests (#210). Nothing needs `example/roxpro` to
build, test or run.

Interfaces are the prototype's: the same paths, bodies, error codes, cookie, CSRF header and `ROX_` variables. The app
listens on 8080 and the management endpoints on 9090; the test endpoints (`/api/test/*`) exist only with `ROX_E2E=1`.

## Deviations

- #206 R3: the card allows 412 for a stale entity write; the prototype answers 409 `version.conflict`, and so does
  roxpust. 428 and 412 apply only to Markdown content (P2).
- Sessions are one `sessions` table, not the prototype's two framework tables.
- #205 R4 (CI) stays open until the repository has a remote.
- An optional field with no value is left out of a response; the prototype appears to send `null`. Both fit the
  contract, and the frontend reads either.
- Types come from the contract, but length and pattern limits are checked in the handlers, so a broken limit names
  its field.
- `ROX_TRUSTED_PROXIES` is a comma-separated list of addresses; the prototype takes a regular expression.
- `/api/openapi.json` was not served in P1. It is served from P2's fix branch on (public, with `servers` set to the base path), because AC-2.8.8 reads it.
- Kept as the prototype does it, and open to change: a read-only or project-limited token can create a project, and a
  read-only token can save project preferences; creating a project-limited token tells whether a key exists, without a
  membership check, which weakens #208 R3 for keys; reading the audit log and the invites needs a write right, so an
  archived project answers 409 and a read-only token 403; setting a member's role to the role they have answers without
  a permission check.
- An audit `limit` outside 1 to 200 answers 400 `validation.invalid`; the exact field code is roxpust's choice.
- Expired sessions are removed when next presented, and an hourly job sweeps the rest.
- As in the prototype, a live stream keeps the access it was opened with: a member who is removed still receives that
  project's events until the stream ends, at most 30 minutes later. A live event whose id is lower than one already
  sent on the stream is skipped.
- One channel feeds every live stream of an instance, so the 1000-event backlog limit counts all events, not only
  those for one reader.
- The e2e run-now endpoint runs a job without taking its lock, as the prototype does. `ROX_E2E=1` is set only in the
  local test stack.
- `sqlx` queries are checked by the integration tests, not at compile time, so the build needs no database.

## Stubs (replaced in P2 and P3)

The wiki and task calls that the AC-1 pages make, in `src/stubs.rs`. Each checks project access.

| Call (`/v1/projects/{key}/...`) | Answer |
| --- | --- |
| `docs/tree` | empty; under `ROX_E2E=1`, one placeholder chain doc (user's choice, for AC-1.8.9) |
| `sprints`, `approvals`, `activity` | empty list |
| `stories/summary` | all counts zero |
| `docs/{doc}` | not served: the 404 shows "Doc not found" |

## Test plan

| Card | Tests | Level |
| --- | --- | --- |
| #205 | container healthy; health, readiness (database up and stopped), metrics; JSON log lines; empty database migrated, second start applies nothing, changed or unknown applied migration stops the start; UTC sessions on a non-UTC server | integration |
| #206 | every served route is a contract operation; response bodies validate against their schemas; problem bodies and rejection codes; `If-Match` parsing | unit, integration |
| #207 | sign-in against Keycloak, session limits with a moved clock, CSRF, bootstrap lockout, token scopes, expiry and rate limit, handle rules | unit, integration |
| #208 | role matrix, access order, lifecycle, last owner, invites, outsider 404, old keys | unit, integration |
| #209 | a second instance receives events, rollback sends nothing, replay, role filter, notifications, one job run across instances | integration |
| #210 | `make e2e`: all 11 `ac-1` spec files, from a fresh clone | e2e |

Each card: `make lint test it` passes before its commit. Out of scope: the AC-1 rows of `tools/ops-checks.sh` (P5,
#226 R3). The test that the prototype skips (`ac-1.5`, "Docs, stories and comments") stays skipped.

## Results

| Card | Result (8 Dec 2026) |
| --- | --- |
| #205 | `make lint`, `make test` (3 unit, 3 HTTP), `make it` (4 database tests, 11 stack checks), `make run`, `make build` pass. The clean-clone run is made at the end of P1. R4 (CI) open: no remote. |
| #206 | `make lint`, `make test` (5 unit, 4 contract, 3 HTTP), `make it` pass. All 130 schemas are generated by `typify`. Response bodies are validated as each endpoint is added (#207 to #210). |
| #207 | `make lint`, `make test` (16 unit, 4 contract, 3 HTTP), `make it` (4 database and 11 identity tests, 17 stack checks including a real Keycloak sign-in and sign-out) pass. R4 project scope is finished in #208. |
| #208 | `make lint`, `make test` (20 unit, 4 contract, 3 HTTP), `make it` (4 database, 11 identity and 11 project tests, 17 stack checks) pass. AC-1 of the card (the project and member e2e specs) is run in #210. |
| #209 | `make lint`, `make test` (24 unit, 4 contract, 3 HTTP), `make it` (4 database, 11 identity, 11 project and 9 live tests, 17 stack checks) pass. |

### #210 (9 Dec 2026)

- `make lint test it` passes (17 stack checks). `make e2e`: 85 passed, 6 skipped, 0 failed in the last run. The root
  build serves `/`. No independent review (Codex out of credit).
- Skipped: four `ac-1.1-config` tests and AC-1.3.3 (need ops-checks modes, #226), and AC-1.5.11/12 (prototype skips it).
- Frontend differs from the prototype in `ProjectLayout.tsx`: the tab is saved only after `/v1/me` has given the CSRF
  token (user's choice).
- It also differs in `ProjectSwitcher.tsx`: the current project is listed first, because the list can be read before
  the visit is saved (AC-1.4.9; user's choice).
- Security headers are copied from the prototype. Only `helper/src/markdown.ts` is copied from `helper`.
- Fixed here: a bootstrap admin editing a user got 500 (audit row had no source IP).
- Clean clone of `4ed8d45`, empty database (9 Dec 2026): `make up && make e2e` gave 85 passed, 6 skipped, 0 failed.
  **P1's exit rule is met.** An earlier run of `72beaeb` failed AC-1.4.9; three full runs and 15 repeats of that test
  passed after the fix. Frontend unit tests: 45 pass.
- #205 R3, clean clone of `72beaeb`: `make build test it` pass (17 stack checks) and `make run` answers health.
- Open: #205 R4 (CI).

## Review notes

Verified at commit b2f09aba0794b49e791617ca1bae390b4c6e46eb on 2026-12-09 by qvanle (qc subagent; verifier is not the implementer).
Tree dirty: only `docs/specs/261209-p2-wiki.md` (review notes of other verifications); no code or test file differs, and the
results below do not depend on it. This is main after P2, so P1 stand-ins that P2 replaced are gone and the P1 `Results`
table above was not used as evidence. All commands were run by the verifier. Compose stack: local test data only.

Shared commands (run once, reused by every card):

| Id | Command | Exit | Result |
| --- | --- | --- | --- |
| C1 | `make lint` | 0 | fmt and clippy `-D warnings` clean |
| C2 | `make test` | 0 | 46 unit, 4 `contract`, 3 `http`, 1 `frontend` pass; DB tests ignored |
| C3 | `make it` | 0 | all `--ignored` DB tests pass (db 4, identity 11, projects 11, live 9, plus P2 files) and 17 stack checks PASS |
| C4 | `make e2e E2E="ac-1/"` (repo) | 0 | 85 passed, 6 skipped, 0 failed |
| C5 | clean `git clone` of this commit (no `example/`, `target/`, `node_modules/`): `make build`, `make test`, `make it`, `make run` (answers `/pma/api/health` and readiness 200, then stopped) | 0, 0, 0, 0 | R3 of #205 from a clean clone |
| C6 | same clone, `make e2e E2E="ac-1/"`, 5 runs, each reseeded | 2, 0, 0, 0, 0 | 85 passed / 6 skipped in 4 runs; run 1: 1 failed (AC-1.5.4), 79 passed |
| C7 (inferred) | in the clone, `api/openapi.yaml` `Health.status` renamed, `cargo check --locked` | 101 | build breaks in `src/app.rs`; the clone was then reset |
| C8 (inferred) | in the clone's stack, app restarted with each ops mode (second issuer, `ROX_OIDC_CLAIM_NAME`, `ROX_OIDC_ALLOWED_DOMAINS`, provider stopped), then Playwright with `ROX_E2E_CONFIG` for AC-1.1.2, 1.1.4, 1.1.9, 1.1.10, 1.3.3 | 0 each | the 5 specs that `make e2e` skips pass in their modes |

Findings:

- **Intermittent failure.** C6 run 1 failed AC-1.5.4 ("member1 leaves", `not.toHaveURL(/key/)`: the page stayed on
  `/<key>/wiki`, the project just left). It passed in C4 and in C6 runs 2 to 5, and in 6 isolated repeats. So 1 failure in 7
  full runs, cause not found. It looks like the same family as the AC-1.4.9 race noted in `Results` (home opens the project
  read from a list or visit that still holds the left project). Needs an engineer (sr-se) to find the race.
- **Environment note.** Colima shares only `$HOME`: a clone under `/private/tmp/...` starts Keycloak with empty realm mounts
  (login 503, `make it` fails at the sign-in check). The clean clone was therefore made under `$HOME` and removed after. Not a
  product defect.
- **#205 R4 / acceptance 2 (CI)** has no workflow file and the repo has no remote: not provable, as the spec's Deviations say.
- **#208 R3** is as the prototype does it, and the spec lists the exception: creating a project-limited token answers
  `token.project_unknown` for a key that does not exist, so it tells an outsider whether a key exists.
- Running Playwright by hand on a used database (without `make e2e`'s seed) fails AC-1.4.11 every time; the suite needs the
  seed. Not a finding against the card.
- **Not checked:** equality of every error body and code with the prototype (only the builder's tests and AC-1 specs);
  `tools/ops-checks.sh` rows (out of scope, #226); a database that is empty at the start of C6 (the stack's volume was reused;
  `make e2e` empties it and reseeds, and the empty-database migration is covered by `an_empty_database_is_migrated_once`);
  no load, no browsers other than Chromium; the Docker image's non-UTC Postgres is the stack's own setting.

| Card | R-id | Command | Exit | Proves | Does not prove | Inferred? | Verdict |
| --- | --- | --- | --- | --- | --- | --- | --- |
| #205 | R1 | C3, C5 | 0 | image builds and runs in its own compose stack; container reports healthy (stack check); also from a clean clone | an image built outside this machine | no | pass |
| #205 | R2 | C2 `http`, C3 stack.sh | 0 | JSON log lines with `@timestamp`, `log.level`, `message`, `requestId`; health `{"role":"all","status":"up"}`, liveness, readiness 200 and 503 with the database stopped, back to 200; 3 metric names; a safe request id is kept | the full metric set of the prototype; log fields beyond the checked ones | no | pass |
| #205 | R3 | C5 | 0, 0, 0, 0 | `make build`, `test`, `it`, `run` work from a clean clone with no `example/` | `make down` and the first-ever `up` on a machine with no images | no | pass |
| #205 | R4 | none | n/a | nothing: no `.github`, no remote | that CI builds or tests anything | no | unproven (card open by the spec's own Deviations) |
| #205 | R5 | C3 `db` tests, stack start | 0 | an empty database is migrated, a second run applies nothing, a changed or unknown applied migration stops the start, sessions are UTC on a non-UTC server; the app starts on the stack's database | upgrade from an older roxpust schema | no | pass |
| #205 | acceptance | C3, C5 | 0 | stack starts, roxpust container healthy. Second line (CI runs the tests) is not met | CI | no | partly: line 1 pass, line 2 unproven |
| #206 | R1 | C2 `contract`, C7 | 0, 101 | every served route is a contract operation; bodies validate against their schemas (`assert_schema` across identity, project and live tests); a contract change that no longer matches the code breaks the build; request bodies refuse unknown fields (422) | the reverse direction (a contract operation with no handler is not flagged by a test); a drift in a field that handlers do not touch | C7 inferred | pass |
| #206 | R2 | C2 `contract`, C3 | 0 | problem+json media type, schema, codes for 404, 405, 401, 406, 415, 422, 400, 500, 429 (`Retry-After`), and the domain codes in the DB tests, each validated against `Problem` | that bodies equal the prototype's byte for byte | no | pass |
| #206 | R3 | C3 `projects` (`renaming_checks_the_version...`), C4 | 0 | `ETag` `"1"` after a write, stale `If-Match` gives 409 `version.conflict`; `If-Match` parsing is unit-tested (46 unit tests) | 412/428 (P2 scope per Deviations) | no | pass |
| #206 | acceptance | C4 | 0 | the AC-1 API calls get their expected status and code (85 pass) | the 6 skipped specs unless C8 is counted | no | pass |
| #207 | R1 | C3 stack.sh, C4 | 0 | a real Keycloak sign-in and sign-out create and end a session and return to the start path; e2e sign-in specs | a second real provider beyond the test realms | no | pass |
| #207 | R2 | C3 `a_session_ends_after_12_hours_idle_or_7_days` | 0 | idle 12 h and absolute 7 d with a moved clock (alive at 11 h, dead at 23 h 1 min; busy session dies by day 7) | exact off-by-one at the limit | no | pass |
| #207 | R3 | C3 `the_bootstrap_admin_...`, `without_configuration_...`, C4 (AC-1.3.x), C8 (AC-1.3.3) | 0 | form at `/admin/login`, cookie flags, CSRF on the form, 5 failures lock out even the right password for 15 min, session id changes at sign-in, bootstrap acts as a site admin but cannot own tokens or edit a profile, audit rows carry the source IP; no config means 404 | AC-1.3.2 (plain-text hash stops start), 1.3.6 (ops-checks, out of scope) | C8 inferred | pass |
| #207 | R4 | C3 `tokens_are_made_used_and_revoked`, `a_token_expires_is_limited_and_dies_with_its_user`, C3 `projects` token test, C4 | 0 | secret shown once, scopes (read, read_write, per project), expiry 30 d, no expiry, wrong/unknown secret, revocation 401, a disabled user kills its tokens, a token cannot make tokens, 300/min rate limit gives 429 | the 90 and 365 day choices in the API (UI list checked in AC-1.7.4) | no | pass |
| #207 | R5 | C3 `a_cookie_call_that_changes_something_needs_the_csrf_token`, `logout_takes_the_csrf_token_from_the_form`, C4 (`ac-1.n-csrf`) | 0 | missing or wrong token gives 403 `csrf.invalid` on PATCH and POST with a session; bearer calls are not asked for it | every state-changing route (two methods on `/me` and the logout and bootstrap forms are exercised; others rely on one shared layer) | no | pass |
| #207 | R6 | C3 `me_needs_a_session...`, `site_admins_manage_users`, C4 | 0 | `/v1/me` 401 without session, `Me` schema, csrfToken, handle rules (`handle.invalid`, `handle.taken`), time zone check, PATCH validation | optional fields sent as `null` by the prototype (Deviations) | no | pass |
| #207 | acceptance | C4, C8 | 0 | the AC-1 sign-in, session and token specs pass (the 1.1 ops-mode ones pass only under C8) | those under plain `make e2e`, where they skip | C8 inferred | pass |
| #208 | R1 | C3 `projects` (create, archive, delete, cancel, rename, key change), C4 | 0 | create (owner, 7 gates, key rules), rename with version, archive/restore, delete with `confirmKey`, 7-day hold, cancel, purge by job, old key keeps answering with `Deprecation` and `Link`, key reserved 90 days | a very large project's purge time | no | pass |
| #208 | R2 | C3 `roles_grant_their_rights`, `the_database_keeps_an_owner`, invite tests, `gate_owners_must_be_members`, C4 `ac-1.5` | 0 | owner/admin/member/guest rights, admin cannot add an owner, last owner cannot leave or step down (also by the database), invite for an email with no account, accepted on sign-in, expired not accepted, 409 and 422 codes | AC-1.5.11/12 comment and edit rows (skipped by the prototype and spec; P2 owns them) | no | pass |
| #208 | R3 | C3 `an_outsider_sees_the_same_404_everywhere` | 0 | 15 calls, existing and missing key, all `404 not_found`; tokens scoped to other projects get 404; prefs for an outsider 404 | project-limited token creation, which reveals whether a key exists (the Deviation, same as the prototype) | no | pass (with the listed exception) |
| #208 | acceptance | C4 | 0 | the AC-1.4 and AC-1.5 specs pass; AC-1.5.4 failed once in 7 full runs (see Findings) | that AC-1.5.4 is stable | no | pass, flaky once |
| #209 | R1 | C3 `live` (`another_instance_receives_what_is_committed`, `a_lost_listener_reconnects_and_misses_nothing`) | 0 | events stored then `NOTIFY`; a second instance on the same database, with its own listener, delivers a committed event; a rollback sends nothing; a dropped listener reconnects without loss | more than two instances; multiple databases | no | pass |
| #209 | R2 | C3 `a_reconnect_replays_the_last_day`, `who_may_open_a_stream` | 0 | `Last-Event-ID` replays missed events for project and user streams, drops older than 24 h, role and user filters, 401/404/403 for who may open | the 30-minute stream cap; the 1000-event backlog behaviour (stated in Deviations) | no | pass |
| #209 | R3 | C3 `notices_are_listed_and_marked_read`, `a_deleted_project_is_warned_about_then_purged`, C4 | 0 | notices created by lifecycle events, listed with link and unread count, marked read by id or all, someone else's id changes nothing, `NotificationList` schema | email or push delivery (not in scope) | no | pass |
| #209 | R4 | C3 `one_instance_runs_a_job` and the job tests | 0 | a held lock keeps a second instance out, a dead owner's lock expires, a finished run releases it | two real processes racing in the same instant (the lock is a table row, tested by pre-inserting it) | no | pass |
| #209 | R5 | C3 `the_clock_and_job_endpoints_exist_only_for_e2e`, session and job tests, C4 (`advance`) | 0 | one clock in `AppState`; tests move it for sessions, tokens, invites, purge; the test endpoints exist only with `ROX_E2E=1` | that no code path reads `now()` directly: the database `now()` is still used in some SQL (the tests work around it by backdating rows) | no | pass |
| #209 | acceptance | C3, C4 | 0 | notification and lifecycle specs and the live-update checks pass | live-update behaviour in more than Chromium | no | pass |
| #210 | R1 | C3 `frontend` (2 tests), C4 `ac-1.8-subpath`, C5 | 0 | roxpust serves the built React frontend under `/pma` and the root build under `/`; assets 200 | other base paths | no | pass |
| #210 | R2 | repo layout, C5 | 0 | `frontend/`, `e2e/` and `helper/src/markdown.ts` are tracked here; a clone with no `example/` builds and runs them | that `helper/` beyond `markdown.ts` is not needed | no | pass |
| #210 | R3 | C4, C6 | 0, 2 (run 1), 0 x4 | `make e2e` alone starts the stack, seeds and runs AC-1 from a clean clone (85 passed, 6 skipped) | stability: 1 failed run of 7 (AC-1.5.4) | no | pass |
| #210 | acceptance | C4, C6, C8 | 0 | every AC-1 spec passes: 85 of 91 in `make e2e` and the other 5 of the skipped (4 config, AC-1.3.3) pass in their ops modes (C8); AC-1.5.11/12 are skipped by the prototype and spec | the run 1 failure in C6 | C8 inferred | pass, with the flake as a finding |

Verdicts: #205 unproven on R4 (CI, needs a remote); #206, #207, #208, #209 pass; #210 pass with a flake finding (AC-1.5.4, 1 in 7).
