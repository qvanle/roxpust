# TD-1 · Data model

Dec 6, 2026 · @My

## Summary and conventions

All data lives in one PostgreSQL 16 database, one schema, 36 tables, with every project-owned row carrying `project_id`. Wiki docs and story descriptions are stored as block rows, each block's text a small Yjs doc for live merging. Files go to MinIO and search runs on OpenSearch, both fed from Postgres. Flyway migrations own the schema, and every table traces to FR-1, FR-2 or FR-3.

| Convention | Rule |
| --- | --- |
| Primary keys | `id uuid`, UUID v7 made by the app, so IDs sort by creation time |
| Human IDs | Keys, slugs and story numbers live in their own columns or alias tables, never in a primary key |
| Project scope | Every project-owned table has `project_id uuid not null`; foreign keys between two such tables use `(project_id, id)` so a row can never point into another project |
| Time | `timestamptz` in UTC; day-based logic converts with the project's `time_zone` |
| Audit columns | `created_at`, `created_by`, and `updated_at` where rows change |
| Trash | `deleted_at` and `deleted_by`; rows stay until a purge job removes them |
| Enums | `text` with a `CHECK` list, which is easier to migrate than Postgres enum types |
| Case-insensitive text | `citext` for emails, handles, keys, slugs and label names |
| Ordering | `sort_key text` holding a fractional index, so moving one item rewrites one row |
| Naming | Plural snake\_case tables, `<table>_id` foreign keys, `ix_` / `ux_` index prefixes |

Type sizes and index lists below cover what the FRs need. Fine-tuning comes after the first load test.

## Key decisions

Eight choices shape every table below. All were confirmed in review on 6 Dec 2026.

| ADR | Decision | Why | Cost |
| --- | --- | --- | --- |
| ADR-1 Content as block rows | A wiki doc's body and a story's description are rows in `blocks`: type, parent block, order and attributes. Each block's text is a small Yjs doc, so two people typing in one paragraph merge. Adding, moving and deleting blocks are row operations with a version check. | Content can be queried and moved block by block in SQL; text still merges live (FR-2.4.1) | We build the structure sync ourselves: block insert, move and delete must broadcast and resolve conflicts without Yjs |
| ADR-2 IDs and aliases | UUID v7 keys everywhere. Project keys and doc slugs each live in one alias table holding current and old values, with one unique index over both | Renames and 301 redirects (FR-1.4.5, FR-2.1.2) and reserved old keys (FR-1.4.6) become one lookup | Every URL lookup reads the alias table first; it is small and indexed |
| ADR-3 Tenancy | One schema shared by all projects; every query filters on `project_id`; composite foreign keys stop cross-project links | Few projects, one team; simple migrations, backups and cross-project doc links (FR-2.3.7) | Access checks must never forget `project_id`; a repository base class adds it |
| ADR-4 Delete | Soft delete with `deleted_at`, plus purge jobs that hard-delete after the FR windows | Trash and restore (FR-2.5.9, FR-3.1.10) and project deletion pending (FR-1.6) | Queries filter `deleted_at is null`; partial indexes keep that fast |
| ADR-5 History | Append-only `audit_log`, `story_activity` and `block_updates`; no shared event table for history | Different readers and retention for each | Three similar shapes to maintain |
| ADR-6 Search | Meilisearch v1.60 (512 MiB) (card #222), fed by an indexer that reads the `events` table; a reindex job rebuilds from Postgres into a second index and swaps it in | Title-first ranking and Vietnamese with or without marks at a fifth of OpenSearch's memory (P0 #178). No stemmer: plurals match by prefix and typo tolerance (`disks` does not find `disk`), and near-spellings match | One more service to run; search lags writes by seconds, within FR-2.7.3's 10 seconds |
| ADR-7 Files | Cloudflare R2, a private bucket (MinIO on a local stack); browsers PUT and GET through URLs the app signs after an access check, 15 minutes to upload and 5 to download (card #221) | Keeps file bytes out of Postgres and out of the app, with no size limit (FR-2.7.5, FR-2.7.6) | A signed URL works for anyone holding it until it expires |
| ADR-8 Backups | Nightly `pg_dump` plus continuous WAL archiving to MinIO; the MinIO bucket is mirrored off-cluster; a restore is tested monthly. The search index is rebuilt, not backed up | Point-in-time recovery for the database; files recoverable | Mirror target and drill owner to be set in deployment |

## Entity map

The map shows the 15 core tables. Lines down the left of an area join child tables to their parent, and the arrow from `users` joins people to projects through `memberships`.

&#91;embedded content: core tables by area · 15 of about 35\]

The one link across areas is the 1:1 pair of a cycle doc and its sprint. Stories also point to a tactic doc through `tactic_doc_id`.

## Identity and projects (FR-1)

Nine tables. The bootstrap admin has no row; it comes from `.env` and shows in the audit log as actor type `bootstrap`.

### users

| Column | Type | Rules |
| --- | --- | --- |
| id | uuid | PK |
| oidc\_issuer, oidc\_subject | text | Unique together (FR-1.1.4) |
| email | citext | From claims; not unique |
| display\_name, avatar\_url | text | Refreshed at each sign-in (FR-1.2.2) |
| handle | citext | Unique; used for `@` (FR-1.2.3) |
| theme, time\_zone | text | Profile settings (FR-1.2.4) |
| is\_site\_admin | boolean | Default false |
| disabled\_at | timestamptz | Set means disabled (FR-1.2.5) |
| last\_login\_at, created\_at | timestamptz |  |

### projects

| Column | Type | Rules |
| --- | --- | --- |
| id | uuid | PK |
| name | text | Required |
| state | text | `active`, `archived`, `deletion_pending` (FR-1.6); purge deletes the row |
| archived\_at, deletion\_requested\_at | timestamptz | Purge runs 7 days after `deletion_requested_at` |
| time\_zone | text | Default `Asia/Ho_Chi_Minh` (FR-3.5.8) |
| story\_seq, plan\_seq, cycle\_seq | integer | Next number to hand out; only ever rises (FR-2.2.6, FR-3.1) |
| created\_by, created\_at |  |  |

### project\_keys

One row per key a project has ever had. The current key is the one with `is_current`.

| Column | Type | Rules |
| --- | --- | --- |
| key | citext | PK, so a key can never be used twice at once; format and reserved-word checks (FR-1.4.2, FR-1.4.3) |
| project\_id | uuid | Null after the project is purged |
| is\_current | boolean | One current key per project (partial unique index) |
| reserved\_until | timestamptz | Set on rename or purge to now + 90 days (FR-1.4.6, FR-1.6.7); a job deletes the row after it |

### memberships

| Column | Type | Rules |
| --- | --- | --- |
| project\_id, user\_id | uuid | PK together (FR-1.5.1) |
| role | text | `owner`, `admin`, `member`, `guest` |
| added\_by, added\_at |  | Shown in the member list (FR-1.5.7) |

### invites

| Column | Type | Rules |
| --- | --- | --- |
| id | uuid | PK |
| project\_id, email, role |  | One open invite per email per project |
| invited\_by, created\_at |  |  |
| expires\_at | timestamptz | created\_at + 14 days (FR-1.2.8) |
| accepted\_at, accepted\_user\_id |  | Set at the email's first sign-in |

### api\_tokens and api\_token\_projects

| Column | Type | Rules |
| --- | --- | --- |
| id | uuid | PK |
| user\_id | uuid | The creator; the token acts as them (FR-1.7.3) |
| name | text | Unique per user |
| prefix | text | Unique, shown in lists, e.g. `rox_ab12` (FR-1.7.4) |
| secret\_hash | text | Hash only; the token is shown once |
| access | text | `read` or `read_write` |
| all\_projects | boolean | False means only the rows in `api_token_projects(token_id, project_id)` |
| expires\_at | timestamptz | Null means no expiry (FR-1.7.5) |
| last\_used\_at, revoked\_at, created\_at | timestamptz |  |

### sessions

Server-side sessions (Spring Session JDBC): `id`, `user_id`, `created_at`, `last_seen_at`, `attributes`. Expiry follows the 12-hour idle and 7-day absolute limits.

### user\_project\_prefs

| Column | Type | Rules |
| --- | --- | --- |
| user\_id, project\_id | uuid | PK together |
| last\_tab, last\_visited\_at |  | Opening `/<key>` and switcher order (FR-1.4.4, FR-1.4.8) |
| expanded\_nodes | jsonb | Sidebar tree state (FR-2.1.7) |
| swimlanes | boolean | Board setting (FR-3.4.8) |
| recent\_docs | uuid\[\] | Last 10 opened (FR-2.1.8) |

## Wiki (FR-2)

Eleven tables. `docs` holds the tree and metadata; the body lives in `blocks`, so tree queries never load content. Story descriptions use the same `blocks` table (ADR-1).

### docs

| Column | Type | Rules |
| --- | --- | --- |
| id, project\_id | uuid | PK; project scope |
| area | text | `chain` or `free` |
| parent\_id | uuid | Null at an area's root; same project |
| type | text | `pillar`, `strategy`, `tactic`, `plan`, `cycle`, `subdoc`, `free` |
| subdoc\_kind | text | `brief`, `scope`, `team`, `risks`, `kickoff`, `daily`, `review`; only when type is `subdoc` |
| number | integer | Plan N, Cycle N, Daily NN; null otherwise (FR-2.2.4, FR-2.2.6) |
| title | text | Required |
| sort\_key | text | Order among siblings (FR-2.1.6) |
| status | text | `draft` or `ratified` for chain types; null for others (FR-2.2.9) |
| ratified\_by, ratified\_at |  | Cleared when the doc is edited (FR-2.2.11) |
| state | text | `active` or `archived` (FR-2.5.8) |
| deleted\_at, deleted\_by |  | Trash (FR-2.5.9) |
| created\_by, created\_at, updated\_by, updated\_at |  | Properties bar (FR-2.1.9) |

### doc\_slugs

`project_id`, `slug citext`, `doc_id`, `is_current`, `created_at`. PK is `(project_id, slug)`, so current and old slugs never clash; old slugs redirect (FR-2.1.2).

### blocks and block\_updates

| Column | Type | Rules |
| --- | --- | --- |
| id, project\_id | uuid |  |
| owner\_type, owner\_id |  | `doc` or `story`; the doc or story this block belongs to |
| parent\_block\_id | uuid | Null at the top level; same owner (list items, toggles, table cells nest) |
| sort\_key | text | Order among siblings |
| type | text | Every block in FR-2.3.1: `heading`, `paragraph`, `bullet`, `numbered`, `check`, `quote`, `code`, `table`, `row`, `cell`, `divider`, `image`, `file`, `callout`, `toggle`, `doc_link`, `task_list` |
| attrs | jsonb | Per type: heading level, code language, checked, attachment ID, linked doc, saved filter |
| ytext | bytea | The block's text as a Yjs doc, with inline marks and mention chips; null for blocks without text |
| plain\_text | text | Derived copy for the indexer and Markdown export |
| version | integer | Rises on every structure change; a stale move or delete gets 409 and the client re-syncs |
| deleted\_at | timestamptz | Set on delete so concurrent edits can be refused cleanly; purged with the owner |

`block_updates`: `block_id`, `seq bigint`, `update bytea`, `actor_user_id`, `token_id`, `at`. Append-only live text edits, folded into `blocks.ytext` by the compaction job.

Markdown for export and the API (FR-2.3.10, FR-2.8.2) is built from the rows on request. A Markdown write through the API is diffed against the current blocks and applied as block operations, so live editors see it merge in (FR-2.4.5).

Search is served by Meilisearch (ADR-6, card #222), not by a Postgres index.

### doc\_versions and doc\_snapshots

| Table | Columns | Rules |
| --- | --- | --- |
| doc\_versions | `id`, `doc_id`, `kind`, `name`, `note`, `title`, `content jsonb`, `created_by`, `created_at` | `content` is the full block tree with each block's Yjs state encoded; `kind` is `named`, `ratified` or `before_restore` (FR-2.5.1, FR-2.5.4, FR-2.5.5) |
| doc\_snapshots | `id`, `doc_id`, `day date`, `content jsonb`, `created_at` | Same encoding; unique `(doc_id, day)`; hidden from Versions; deleted after 30 days (FR-2.5.6) |

### comment\_threads and comments

Shared by docs and stories.

| Table | Columns | Rules |
| --- | --- | --- |
| comment\_threads | `id`, `project_id`, `target_type` (`doc`, `story`), `target_id`, `anchor jsonb`, `state` (`open`, `resolved`, `detached`), `resolved_by`, `resolved_at`, `created_at` | `anchor` holds the block ID and Yjs relative positions inside that block, so it follows edits (FR-2.4.8) |
| comments | `id`, `thread_id`, `author_id`, `body_md`, `edited_at`, `deleted_at`, `deleted_by`, `created_at` | Only the author edits; Owners and Admins may delete (FR-3.6.9) |

### mentions

`project_id`, `source_type` (`doc`, `comment`, `story`), `source_id`, `target_type` (`user`, `doc`, `story`), `target_id`. Rebuilt when a source is saved. It powers the Docs list on a story (FR-2.6.7) and mention notices.

### attachments

| Column | Type | Rules |
| --- | --- | --- |
| id, project\_id | uuid |  |
| owner\_type, owner\_id |  | `doc`, `story`, `subtask`, `comment` or `import` |
| file\_name, mime | text |  |
| size\_bytes | bigint | ≥ 0; declared at the slot, then read from storage on complete; no upper limit (card #221) |
| storage\_key | text | `p/<project>/<id>`; reached only through signed URLs (FR-2.7.6) |
| state, expires\_at | text, timestamptz | `pending` until the upload completes, with `expires_at` 15 minutes on; a slot never completed is dropped with its object; `ready` rows are listed and served (card #221) |
| orphaned\_at | timestamptz | Set when nothing references it; erased 30 days later (FR-2.7.10) |

### templates

`project_id`, `doc_type`, `subdoc_kind`, `markdown`, `updated_by`, `updated_at`. PK `(project_id, doc_type, subdoc_kind)`. No row means the built-in template is used, and **Reset to built-in** deletes the row (FR-2.2.7, FR-2.2.8).

## Task (FR-3)

Eleven tables. A sprint is one row tied 1:1 to its cycle doc, so the doc and the sprint can never drift apart.

### sprints

| Column | Type | Rules |
| --- | --- | --- |
| id, project\_id | uuid |  |
| cycle\_doc\_id | uuid | Unique, not null; the cycle doc (FR-2.6.2) |
| plan\_doc\_id | uuid | The cycle's plan; for velocity per plan (FR-3.5.3) |
| start\_date, end\_date | date | Edited only through the cycle doc (FR-2.6.4) |
| goal | text | Same |
| state | text | `planned`, `active`, `closed` (FR-3.4.2) |
| started\_at, closed\_at, closed\_by |  |  |
| burndown\_final | jsonb | Frozen at close (FR-3.5.5) |

### sprint\_days

`sprint_id`, `day date`, `open_count`, `added_count`. PK `(sprint_id, day)`. Written at local midnight in the project's time zone (FR-3.5.1, FR-3.5.2, FR-3.5.8).

### stories

| Column | Type | Rules |
| --- | --- | --- |
| id, project\_id | uuid |  |
| number | integer | Unique per project; shown as `<KEY>-<number>` (FR-3.1) |
| title | varchar(200) | Required |
| description | blocks | Not a column: block rows owned by the story, live co-edited like wiki docs; Markdown in the API (ADR-1, FR-3.7.4) |
| status | text | The seven statuses (FR-3.2.1) |
| sprint\_id | uuid | Null means backlog; one sprint at most (FR-3.4.4) |
| sort\_key | text | Rank in the backlog or in its sprint (FR-3.3.2, FR-3.4.9) |
| assignee\_id | uuid | One member or null (T10) |
| priority | text | `urgent`, `high`, `medium`, `low`; default `medium` |
| due\_date | date |  |
| tactic\_doc\_id | uuid | A tactic doc in the same project (FR-3.1.8) |
| reporter\_id, created\_at, updated\_at |  |  |
| version | integer | Rises on every change; a move must quote it, so the first move wins (FR-3.4.15) |
| deleted\_at, deleted\_by |  | Trash for 7 days (FR-3.1.10) |

### subtasks

`id`, `story_id`, `title`, `assignee_id`, `done boolean`, `sort_key`, `created_at` (FR-3.1.3).

### story\_links

`id`, `project_id`, `from_story_id`, `to_story_id`, `kind` (`blocks`, `relates`). Unique `(from, to, kind)`; from and to must differ. "Blocked by" is read from the other side, so it is never stored twice (FR-3.1.6).

### labels and story\_labels

`labels`: `id`, `project_id`, `name citext`, `color`; unique `(project_id, name)`. `story_labels`: `story_id`, `label_id`, PK together (FR-3.1.5).

### gates

`project_id`, `gate_no` (0–6), `owner_user_id` (nullable). PK `(project_id, gate_no)`; seven rows are made with each project (FR-3.2.3).

### approvals

| Column | Type | Rules |
| --- | --- | --- |
| id, project\_id, story\_id | uuid |  |
| gate\_no | smallint | 2–6 |
| from\_status, to\_status | text | One forward step |
| requested\_by, requested\_at |  |  |
| owner\_user\_id | uuid | Current approver; changes when the gate owner changes (FR-3.2.10) |
| state | text | `pending`, `approved`, `rejected`, `cancelled`, `self_approved` |
| decided\_by, decided\_at, note |  | Rejection note becomes a comment (FR-3.2.5) |

A partial unique index on `story_id` where `state = 'pending'` allows one pending approval per story (FR-3.2.13). Wiki ratification does not use this table; it lives on `docs`.

### story\_activity

`id bigserial`, `project_id`, `story_id`, `actor_user_id`, `token_id`, `kind`, `data jsonb`, `at`. Append-only. `kind` covers field changes, moves, approval requests and decisions, backward moves with their comment, cancels and imports (FR-3.2.11, FR-3.6.5).

### saved\_filters

`id`, `project_id`, `name`, `query jsonb`, `created_by`, `created_at`. Unique `(project_id, name)`; shared with every member and used by wiki Task list blocks (FR-3.3.5).

## Shared tables

Five tables serve every area.

### audit\_log

| Column | Type | Rules |
| --- | --- | --- |
| id | bigserial | PK; append-only, no updates or deletes from the app role |
| at | timestamptz |  |
| project\_id | uuid | Null for site-wide actions |
| actor\_type | text | `user`, `token`, `bootstrap`, `system` |
| actor\_user\_id, token\_id | uuid | Whichever applies |
| action | text | For example `member.role_changed`, `project.key_renamed`, `token.revoked`, `site_admin.read_project` |
| target\_type, target\_id |  |  |
| data | jsonb | Old and new values |
| source\_ip | inet | Required for bootstrap actions (FR-1.3.5) |

Indexed on `(project_id, at)`. Kept 1 year.

### notifications

`id`, `user_id`, `project_id`, `kind` (`mention`, `reply`, `assigned`, `approval_requested`, `project_lifecycle`, `token_expiry`), `target_type`, `target_id`, `read_at`, `created_at`. Indexed on `(user_id, read_at)` for the bell's unread count (FR-2.4.10, FR-3.6.6).

### events

`id bigserial`, `project_id`, `topic` (`doc`, `story`, `sprint`, `approval`), `payload jsonb`, `at`. Written in the same transaction as the change it describes, then pushed over Server-Sent Events and read by the search indexer. `id` is the SSE event ID, so a client that reconnects with `Last-Event-ID` gets what it missed (FR-2.8.8, FR-3.7.7). Kept 24 hours.

### imports

`id`, `project_id`, `kind` (`markdown`, `csv`), `state` (`preview`, `committed`, `failed`), `attachment_id` (the uploaded file), `report jsonb` (rows to create, refusals, duplicate-title warnings), `created_by`, `created_at`. A commit writes every row in one transaction, or none (FR-2.9.6, FR-3.8.4).

### indexer\_offsets

`consumer` (PK, `meilisearch-v1`; a new suffix when the index settings change forces a rebuild), `last_event_id`, `updated_at`. The indexer reads `events` after this ID, writes to Meilisearch and waits for it to apply the write, then advances it; it also re-reads the last 5 minutes for events committed behind the ID. If the indexer falls more than 24 hours behind, the events it needs are gone, so it runs a full reindex instead (ADR-6).

## Invariants

Rules that would corrupt data if broken are enforced in the database, not only in Java. The service layer checks first to give a clear message; the database is the last line.

| Rule | FR | Enforced by |
| --- | --- | --- |
| A project always has at least one Owner | FR-1.5.3 | Deferred constraint trigger on `memberships` that fails the transaction if a project ends with zero owners |
| A key or slug is never held by two projects or docs | FR-1.4.2, FR-2.1.2 | PK on `project_keys.key`; PK on `doc_slugs(project_id, slug)` |
| One current key per project, one current slug per doc | FR-1.4.5 | Partial unique indexes where `is_current` |
| A user is matched by issuer and subject | FR-1.1.4 | Unique `(oidc_issuer, oidc_subject)` |
| One membership per user per project | FR-1.5.1 | PK `(project_id, user_id)` |
| No link points into another project | ADR-3 | Composite foreign keys on `(project_id, id)` |
| Docs sit only under their allowed parent type | FR-2.2.2 | Trigger `docs_guard` on insert and on update of `parent_id` or `type`, checking the table in FR-2.2 |
| Fixed sub-docs are one of each per cycle | FR-2.2.3 | Partial unique index `(parent_id, subdoc_kind)` where kind is not `daily`; unique `(parent_id, number)` for dailies |
| Plan, cycle and story numbers are never reused | FR-2.2.6, FR-3.1.11 | Taken from `projects.*_seq` with `update … returning` in the same transaction; unique `(project_id, number)` |
| One sprint per cycle doc | FR-2.6.2 | `sprints.cycle_doc_id` unique and not null; created in the same transaction as the cycle doc |
| A story is in at most one sprint | FR-3.4.4 | A single `sprint_id` column |
| One pending approval per story | FR-3.2.13 | Partial unique index on `approvals(story_id)` where `state = 'pending'` |
| The first of two moves wins | FR-3.4.15 | `update stories … where id = ? and version = ?`; zero rows updated means 409 |
| Status steps one at a time | FR-3.2.2 | Check in the service layer; the activity log records every step |
| Attachments of any size | FR-2.7.5 | No size check; storage's single upload ceiling applies (card #221) |
| Imports write all or nothing | FR-2.9.6, FR-3.8.4 | One transaction per commit |
| A token's access never exceeds its creator's | FR-1.7.3 | Not stored: computed per request from the creator's current membership |
| A block's parent belongs to the same doc or story | ADR-1 | Composite foreign key (owner\_type, owner\_id, parent\_block\_id) to the same columns of the parent block |
| Two people editing one block's text both keep their edits | FR-2.4.1 | Yjs merge per block; block\_updates is append-only |
| A stale block move or delete never overwrites a newer one | ADR-1 | update blocks … where id = ? and version = ?; zero rows means 409 and the client re-syncs |

## Retention and background jobs

Twelve scheduled jobs keep the FR time windows. They run in the app with a database lock (ShedLock) so only one instance runs each job. Each job takes an injectable clock, which lets the AC scenarios move time forward.

| Job | Schedule | Does | FR |
| --- | --- | --- | --- |
| Block compaction | After 30 s idle per block, or 500 updates | Folds `block_updates` into `blocks.ytext`, refreshes `plain_text`, deletes folded updates | ADR-1 |
| Daily snapshot | 00:05 project time | One `doc_snapshots` row per doc changed that day | FR-2.5.6 |
| Burndown day | 00:00 project time | Writes `sprint_days` for every active sprint | FR-3.5.1 |
| Trash purge | Hourly | Hard-deletes docs and stories 7 days after `deleted_at`, with their versions, snapshots and links | FR-2.5.10, FR-3.1.10 |
| Project purge | Hourly | Deletes projects 7 days after `deletion_requested_at`, sets their keys' `reserved_until` | FR-1.6.6 |
| Purge warning | Hourly | Notifies Owners 1 day before a project purge | FR-1.6.8 |
| Snapshot expiry | Daily | Deletes snapshots older than 30 days | FR-2.5.6 |
| Orphan files | Daily | Erases attachments 30 days after `orphaned_at`, from storage and table; removes objects no row names after an hour | FR-2.7.10 |
| Upload expiry | Every 5 minutes | Drops upload slots not completed within 15 minutes, with any object that arrived (card #221) | FR-2.7.5 |
| Key release | Daily | Deletes `project_keys` rows past `reserved_until` | FR-1.4.6 |
| Invite expiry and token warnings | Daily | Marks invites expired after 14 days; notifies tokens 7 days before expiry | FR-1.2.8, FR-1.7.10 |
| Log trimming | Daily | Deletes `events` older than 24 hours and `audit_log` older than 1 year | FR-1 non-functional |
| Search reindex | Weekly (Sunday 04:00), and when the indexer falls 24 hours behind | Rebuilds the index from Postgres into `<index>_next`, swaps it in, and replays the events since the rebuild began | ADR-6 |

Backups run outside the app (ADR-8): nightly `pg_dump` and continuous WAL archiving to MinIO, the MinIO bucket mirrored off-cluster, and a restore drill every month.

## Open questions

None open; the review answers are recorded as ADR-1 and ADR-6 to ADR-8.

The main risk is ADR-1. Yjs merges text inside a block, but the structure sync (inserting, moving, splitting and joining blocks while others type) has to be built and tested by us. Build it first, behind AC-2.4.1 and AC-2.N.2.
