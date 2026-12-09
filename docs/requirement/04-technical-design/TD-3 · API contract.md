# TD-3 · API contract

Dec 6, 2026 · @qvanle

## Summary and conventions

One REST API at `/pma/api/v1` serves the React app, roxctl and agents alike: the browser uses no private endpoints. About 100 operations cover FR-1 to FR-3. Two live channels sit beside them: SSE for updates and a WebSocket for block sync. The source of truth is `api/openapi.yaml` (TD-2), from which the Spring interfaces and the TypeScript client are generated.

| Convention | Rule |
| --- | --- |
| Base path | `/pma/api/v1`; a breaking change ships as `/v2` alongside `/v1` for one release |
| Project scope | Project routes start `/projects/{key}`; an old key resolves as if the new key were used, with a `Deprecation` header and a `Link` header naming the new key; browsers get a 301 to the new URL (FR-1.4.5) |
| Bodies | JSON, `camelCase` fields, UTF-8; doc and story text also accepts `text/markdown` |
| IDs | UUIDs in bodies; stories also addressable by number (`/stories/142`) and shown as `AOS-142` |
| Time | ISO 8601 in UTC (`2026-12-06T09:30:00Z`); plain dates as `2026-12-06` |
| Lists | Cursor paging: `?limit=50&cursor=…`, response `{ items, nextCursor }`; `limit` up to 200 |
| Filters | Query parameters named after fields: `?status=ready&assignee=me&label=infra` |
| Concurrency | Changeable rows carry `version`; a write sends it as `If-Match: "<version>"` and gets `409` with the current row if it is stale (FR-3.4.15) |
| Partial updates | `PATCH` with JSON Merge Patch; only fields sent change |
| Actions | State changes that are not field edits are `POST` on a verb: `/archive`, `/move`, `/ratify`, `/approve` |
| Async results | A gated move returns `202 Accepted` with the pending approval (FR-3.7.2) |
| Rate limit | 300 calls a minute per token; above it, 429 with Retry-After. Browser sessions are not limited. |

## Auth and errors

A call is authenticated by the session cookie (browser) or `Authorization: Bearer rox_…` (tokens). Cookie calls that change data also send `X-CSRF-Token`, read from `GET /me`; token calls never need it.

Every error is `application/problem+json` (RFC 9457) with a stable `code` that clients switch on, never the message:

```json
{
  "type": "https://roxpust.example.com/pma/errors/flow.skip_step",
  "title": "Move one step at a time",
  "status": 422,
  "code": "flow.skip_step",
  "detail": "AOS-3 is Ready; the next status is Specifying.",
  "errors": [{ "field": "toStatus", "code": "flow.skip_step" }]
}
```

| Status | When | Example codes |
| --- | --- | --- |
| 400 | The request is malformed or a field fails validation | `validation.required`, `validation.too_long` |
| 401 | No session or token, expired or revoked token, disabled user | `auth.required`, `token.expired`, `user.disabled` |
| 403 | A member lacks the role, or a token lacks the scope or tries a forbidden action (FR-1.7.9) | `role.forbidden`, `token.scope` |
| 404 | The thing does not exist, or the caller is not a member, so private projects never leak (FR-1.4.7) | `not_found` |
| 409 | The state forbids it now: stale version, archived project, approval already pending, cycle with an active sprint | `version.conflict`, `project.archived`, `approval.pending`, `sprint.active` |
| 413 | An import file is over 100 MB | `file.too_large` |
| 422 | A business rule refuses it | `guard.parent_type`, `flow.skip_step`, `owner.last`, `key.reserved`, `key.invalid`, `ratify.not_gate_owner`, `comment.required` |
| 429 | Too many tries: the bootstrap admin lockout (FR-1.3.6), or a token over 300 calls a minute | `auth.locked`, `rate.limited` |
| 503 | A dependency is down (TD-2 Runtime) | `search.unavailable`, `storage.unavailable` |

Success codes: `200` read or update, `201` created (with `Location`), `202` move waiting for approval, `204` no body. Old keys and slugs resolve without a redirect in the API.

## Identity, projects and members (FR-1)

Paths are relative to `/pma/api/v1`. **Who** is the lowest role allowed; site admin rights are listed separately. Sign-in itself is browser redirects outside the API: `/pma/auth/login`, `/pma/auth/callback`, `/pma/auth/logout` and `/pma/admin/login` for the bootstrap admin.

### Me and tokens

| Method | Path | Does | FR |
| --- | --- | --- | --- |
| GET | `/me` | Current user, site admin flag, CSRF token, preferences | FR-1.2 |
| PATCH | `/me` | Change handle, theme, time zone | FR-1.2.4 |
| GET | `/me/tokens` | List tokens: name, prefix, scope, created, expires, last used | FR-1.7.7 |
| POST | `/me/tokens` | Create a token; the only response that contains the secret | FR-1.7.1 |
| DELETE | `/me/tokens/{id}` | Revoke | FR-1.7.6 |
| GET | `/me/notifications` | Bell list, `?unread=true` | FR-2.4.10 |
| POST | `/me/notifications/read` | Mark some or all read | FR-2.4.10 |

### Projects

| Method | Path | Does | Who | FR |
| --- | --- | --- | --- | --- |
| GET | `/projects` | My projects with role, sorted by last visit; `?archived=true` | Any user | FR-1.4.8 |
| POST | `/projects` | Create with name and key; caller becomes Owner | Any user | FR-1.4.1 |
| GET | `/projects/{key}` | Project, my role, time zone, state | Guest | FR-1.4 |
| PATCH | `/projects/{key}` | Rename, change key, set time zone | Admin | FR-1.4.5, FR-3.5.8 |
| POST | `/projects/{key}/archive` | Archive | Admin | FR-1.6.1 |
| POST | `/projects/{key}/restore` | Restore from archived | Admin | FR-1.6.2 |
| POST | `/projects/{key}/delete` | Start deletion; body `{ confirmKey }` | Owner | FR-1.6.3 |
| POST | `/projects/{key}/cancel-deletion` | Back to archived within 7 days | Owner | FR-1.6.5 |
| GET | `/projects/{key}/audit` | Audit entries, cursor paged | Admin | FR-1.5.8 |

### Members, invites and gates

| Method | Path | Does | Who | FR |
| --- | --- | --- | --- | --- |
| GET | `/projects/{key}/members` | Members with role, added by, added at | Guest | FR-1.5.7 |
| POST | `/projects/{key}/members` | Add by handle; an unknown email becomes an invite | Admin | FR-1.2.7, FR-1.2.8 |
| PATCH | `/projects/{key}/members/{userId}` | Change role | Admin; Owner for Owner changes | FR-1.5.2 |
| DELETE | `/projects/{key}/members/{userId}` | Remove, or leave when it is me | Admin, or self | FR-1.5.4 |
| GET | `/projects/{key}/invites` | Open and expired invites | Admin | FR-1.2.8 |
| DELETE | `/projects/{key}/invites/{id}` | Cancel an invite | Admin | FR-1.2.8 |
| GET | `/projects/{key}/gates` | Owner of each gate 0–6 | Guest | FR-3.2.3 |
| PUT | `/projects/{key}/gates/{n}` | Set or clear a gate owner | Admin | FR-3.2.3 |

### Site admin

| Method | Path | Does | FR |
| --- | --- | --- | --- |
| GET | `/admin/projects` | Every project on the site | FR-1.4 |
| GET | `/admin/users` | Every user | FR-1.2.5 |
| PATCH | `/admin/users/{id}` | Set or clear site admin; disable or enable | FR-1.2.5, FR-1.3.4 |

Site admins may also call `archive`, `restore`, `delete` and `cancel-deletion` on any project, and every `GET` in any project read-only; each such read is audit-logged (FR-1.4.7).

## Wiki (FR-2)

All paths start `/projects/{key}`. `{doc}` accepts a doc ID, a slug, or a URL-encoded title path such as `Reliability/Self-serve ops/Runbooks` (FR-2.8.5). Content goes out as blocks (JSON) or `text/markdown`, chosen by the `Accept` header.

### Docs and tree

| Method | Path | Does | Who | FR |
| --- | --- | --- | --- | --- |
| GET | `/docs/tree` | Whole tree in one call: ID, parent, type, title, slug, status, state, order; no content. The client caches it and applies SSE doc events | Guest | FR-2.1.1 |
| GET | `/docs/recent` | My last 10 docs | Guest | FR-2.1.8 |
| POST | `/docs` | Create: `parentId` or area root, `type`, `title`, optional Markdown; a cycle also gets its sub-docs and sprint | Member | FR-2.2.1, FR-2.2.3, FR-2.6.1 |
| GET | `/docs/{doc}` | Metadata plus content as blocks or Markdown | Guest | FR-2.8.2 |
| PUT | `/docs/{doc}/content` | Replace content with Markdown; `If-Match` names the base version; merged into the live doc | Member | FR-2.8.3, FR-2.4.5 |
| PATCH | `/docs/{doc}` | Title, and for cycles: start, end, goal | Member | FR-2.1.2, FR-2.6.3 |
| POST | `/docs/{doc}/move` | New parent and position; the guard checks it | Member | FR-2.1.5, FR-2.2.2 |
| POST | `/docs/{doc}/ratify` | Draft → Ratified; only the gate owner | Gate owner | FR-2.2.10 |
| POST | `/docs/{doc}/dailies` | Add the next Daily NN under a cycle | Member | FR-2.2.4 |
| POST | `/docs/{doc}/archive` | Archive with children | Member | FR-2.5.8 |
| POST | `/docs/{doc}/unarchive` | Back to the tree | Member | FR-2.5.8 |
| DELETE | `/docs/{doc}` | To Trash with children | Member | FR-2.5.9 |
| GET | `/trash` | Docs and stories in Trash | Admin | FR-2.5.9 |
| POST | `/trash/{id}/restore` | Restore a doc or story | Admin | FR-2.5.9, FR-3.1.10 |
| DELETE | `/trash` | Empty Trash now | Admin | FR-2.5.9 |
| GET | `/docs/{doc}/export` | `?format=md\|pdf&children=true`; a zip when there are attachments or children. The PDF is drawn in process by Typst with DejaVu built in; at most 200 docs (413 `export.too_large`), two PDFs at once per instance (429 `export.busy`) (card #225) | Guest | FR-2.7.8, FR-2.7.9 |

### Versions and snapshots

| Method | Path | Does | Who | FR |
| --- | --- | --- | --- | --- |
| GET | `/docs/{doc}/versions` | Versions newest first | Guest | FR-2.5.2 |
| POST | `/docs/{doc}/versions` | Save a named version with a note | Member | FR-2.5.1 |
| GET | `/docs/{doc}/versions/{id}` | One version's content | Guest | FR-2.5.2 |
| GET | `/docs/{doc}/diff?from=&to=` | Diff of two versions, or `to=live` | Guest | FR-2.5.3 |
| POST | `/docs/{doc}/versions/{id}/restore` | Restore; saves "Before restore" first | Member | FR-2.5.4 |
| GET | `/docs/{doc}/snapshots` | Daily snapshots, last 30 days | Admin | FR-2.5.7 |
| POST | `/docs/{doc}/snapshots/{id}/restore` | Restore a snapshot | Admin | FR-2.5.7 |

### Templates

| Method | Path | Does | Who | FR |
| --- | --- | --- | --- | --- |
| GET | `/templates` | Every template, marked built-in or edited | Guest | FR-2.2.7 |
| PUT | `/templates/{type}` or `/templates/subdoc/{kind}` | Save the project's copy as Markdown | Admin | FR-2.2.7 |
| DELETE | same | Reset to built-in | Admin | FR-2.2.8 |

## Task (FR-3)

All paths start `/projects/{key}`. `{n}` is a story number; `AOS-142` and an old key's `ALPHA-142` both resolve (FR-3.1.12). Every story write sends `If-Match` with the story's version, so the first of two concurrent moves wins (FR-3.4.15).

### Stories

| Method | Path | Does | Who | FR |
| --- | --- | --- | --- | --- |
| GET | `/stories` | List; filter by `status`, `sprint` (`none` = backlog), `tactic`, `label`, `assignee`, `priority`, `q`, `filter` (saved filter ID); rank order | Guest | FR-3.3.1, FR-3.7.5 |
| POST | `/stories` | Create; optional `sprintId` and position | Member | FR-3.1.1 |
| GET | `/stories/{n}` | Story with sub-tasks, links, labels, docs that mention it, pending approval | Guest | FR-3.6.1 |
| PATCH | `/stories/{n}` | Title, assignee, priority, labels, due date, tactic | Member | FR-3.6.2 |
| PUT | `/stories/{n}/description` | Replace the description with Markdown; merged like a doc | Member | FR-3.7.4 |
| POST | `/stories/{n}/move` | `{ toStatus, comment? }`: forward returns `200` (gate owner, self-approved) or `202` with the approval; back needs `comment` | Member | FR-3.2.2–FR-3.2.7 |
| POST | `/stories/{n}/rank` | `{ before \| after \| top \| bottom }` | Member | FR-3.3.2, FR-3.4.9 |
| POST | `/stories/{n}/plan` | `{ sprintId \| null }`: into a sprint or back to the backlog | Member | FR-3.3.4 |
| DELETE | `/stories/{n}` | To Trash | Admin | FR-3.1.10 |
| GET | `/stories/{n}/activity` | Append-only history | Guest | FR-3.6.5 |
| GET | `/stories/export.csv` | Backlog or filtered list as CSV | Guest | FR-3.8.8 |

### Sub-tasks, links and labels

| Method | Path | Does | Who | FR |
| --- | --- | --- | --- | --- |
| POST | `/stories/{n}/subtasks` | Add | Member | FR-3.1.3 |
| PATCH | `/subtasks/{id}` | Title, assignee, done, position | Member | FR-3.1.3 |
| DELETE | `/subtasks/{id}` | Remove | Member | FR-3.1.3 |
| POST | `/stories/{n}/links` | `{ kind: blocks \| relates, to }` | Member | FR-3.1.6 |
| DELETE | `/links/{id}` | Remove | Member | FR-3.1.6 |
| GET | `/labels` | List | Guest | FR-3.1.5 |
| POST, PATCH, DELETE | `/labels`, `/labels/{id}` | Manage labels | Admin | FR-3.1.5 |

### Approvals

| Method | Path | Does | Who | FR |
| --- | --- | --- | --- | --- |
| GET | `/approvals` | `?state=pending` gives the Waiting list | Guest | FR-3.2.9 |
| POST | `/approvals/{id}/approve` | Moves the story | Gate owner | FR-3.2.5 |
| POST | `/approvals/{id}/reject` | `{ note }`; posted as a comment | Gate owner | FR-3.2.5 |

### Sprints and reports

| Method | Path | Does | Who | FR |
| --- | --- | --- | --- | --- |
| GET | `/sprints` | `?state=&plan=`; for the calendar | Guest | FR-3.4.5 |
| POST | `/sprints` | `{ planId, title, start, end, goal }`; creates the cycle doc and its sub-docs in the same transaction | Member | FR-2.6.1 |
| GET | `/sprints/{id}` | Header data: dates, days left, goal, done of total, cycle doc link | Guest | FR-3.4.6 |
| POST | `/sprints/{id}/start` | Needs the cycle doc ratified | Admin | FR-3.4.2 |
| POST | `/sprints/{id}/close` | `{ placements: [{ story, sprintId \| null }] }`; pending approvals travel with each story | Admin | FR-3.4.11, FR-3.4.14 |
| GET | `/sprints/{id}/burndown` | One point per day in project time, with added counts | Guest | FR-3.5.1, FR-3.5.2 |
| GET | `/sprints/{id}/reports` | Kickoff, Daily NN and Review docs | Guest | FR-3.5.4 |
| GET | `/plans/{planId}/velocity` | Last 6 closed sprints and the average | Guest | FR-3.5.3 |
| GET, POST, PATCH, DELETE | `/filters`, `/filters/{id}` | Saved filters | Member | FR-3.3.5 |

## Search, files, imports and comments

All paths start `/projects/{key}`.

| Method | Path | Does | Who | FR |
| --- | --- | --- | --- | --- |
| GET | `/search?q=` | Docs ranked title-first, with highlighted snippets; filter `type`, `author`, `status`, `archived` | Guest | FR-2.7.1, FR-2.7.2 |
| POST | `/files` | Upload slot: JSON `ownerType`, `ownerId`, `name`, `mime`, `size`; returns a pending file and a signed PUT URL valid 15 minutes with the headers to send (card #221) | Member | FR-2.7.5 |
| POST | `/files/{id}/complete` | Checks storage has the object, records its size, and attaches it; 409 `file.not_uploaded` before the PUT | Member who started it | FR-2.7.5 |
| GET | `/files/{id}` | 302 to a signed storage URL valid 5 minutes after an access check; images and PDFs inline, others as downloads (card #221) | Guest | FR-2.7.6 |
| DELETE | `/files/{id}` | Detach; the orphan job erases it 30 days later | Member | FR-2.7.10 |
| POST | `/imports` | Multipart `.md`, `.zip` or `.csv` with `kind` and target; returns the preview without writing | Member (docs), Admin (CSV) | FR-2.9.5, FR-3.8.3 |
| GET | `/imports/{id}` | Preview: items to create, refusals, duplicate-title warnings | Same | FR-3.8.9 |
| POST | `/imports/{id}/commit` | `{ mapping?, skip: [rows] }`; all or nothing | Same | FR-2.9.6, FR-3.8.4 |
| GET | `/threads?target=doc:{id}` or `story:{n}` | Threads with comments; `?state=resolved` | Guest | FR-2.4.6, FR-2.4.9 |
| POST | `/threads` | New thread: target, optional anchor (block ID + position), first comment | Guest | FR-2.4.6 |
| POST | `/threads/{id}/comments` | Reply | Guest | FR-2.4.6 |
| POST | `/threads/{id}/resolve` | Resolve or reopen | Guest | FR-2.4.6 |
| PATCH | `/comments/{id}` | Edit own comment only | Author | FR-3.6.9 |
| DELETE | `/comments/{id}` | Own comment, or any comment as Admin | Author, Admin | FR-3.6.9 |

Guests comment (FR-1, D4), so all comment routes start at Guest.

## Live channels

REST changes things, and two live channels report them. Events are notices: they carry IDs and versions, and the client refetches what it shows. That keeps one source of truth, the REST read.

### SSE: `GET /projects/{key}/events`

`text/event-stream`. The SSE `id` is the `events` table ID, so a reconnect with `Last-Event-ID` replays up to 24 hours (TD-2). A comment line every 25 seconds keeps proxies open. Events a caller may not see are filtered out per role. A user's own stream `GET /me/events` carries notifications.

| Event | Data | Drives |
| --- | --- | --- |
| `doc.created`, `doc.updated`, `doc.moved`, `doc.archived`, `doc.deleted` | doc ID, parent, version | Sidebar tree, Recent |
| `doc.status` | doc ID, Draft or Ratified, by whom | Properties bar, cycle banner (FR-2.2.11) |
| `story.created`, `story.updated`, `story.moved`, `story.ranked`, `story.deleted` | number, version, changed fields | Board, list, backlog, Scope blocks (FR-3.4.13, FR-2.6.5) |
| `approval.requested`, `approval.decided` | approval ID, story, gate, state | Waiting list, card badges (FR-3.2.9) |
| `sprint.updated`, `sprint.started`, `sprint.closed` | sprint ID, version | Sprint header, calendar (FR-2.6.3) |
| `member.changed` | user ID, role | Permissions in open tabs (FR-1.5.5) |
| `notification` (on `/me/events`) | notification ID, kind | Bell count |

### WebSocket: `/pma/api/v1/sync`

One socket per open doc or story description: `?project={key}&doc={id}` or `&story={n}`. Auth is the session cookie, or a token in the first message. The full protocol is TD-4; the outline is:

| Direction | Message | Meaning |
| --- | --- | --- |
| Client → server | `hello` | Last event ID and the block versions it holds |
| Server → client | `snapshot` | Block tree with each block's Yjs state, or only what changed since `hello` |
| Both ways | `text` | A Yjs update for one block (binary frame, block ID header) |
| Client → server | `insert`, `move`, `delete`, `split`, `join`, `attrs` | Structure changes, each with the block versions it expects |
| Server → client | `ack` / `reject` | Accepted with new versions, or `version.conflict` with the current blocks |
| Server → others | the same structure messages | Applied changes from other editors |
| Both ways | `presence` | Cursor, selection, name, colour (FR-2.4.2) |

A Markdown `PUT` through REST is turned into the same structure and text messages, which is how API writes reach open editors (FR-2.4.5).

## OpenAPI file

The contract is OpenAPI 3.1, split by module so a change touches one small file. The build bundles it into one file, served at `/pma/api/openapi.json` (FR-2.8.7).

```
api/
  openapi.yaml            info, servers, security schemes, tags, $refs below
  paths/                  identity.yaml, projects.yaml, wiki.yaml, task.yaml, search.yaml, files.yaml
  components/
    schemas/              Project, Member, Doc, Block, Story, Approval, Sprint, Page, Problem, …
    parameters/           ProjectKey, DocRef, StoryNumber, Cursor, Limit, IfMatch
    responses/            NotFound, Conflict, Unprocessable, Forbidden (all Problem)
```

| Step | Tool | Fails the build when |
| --- | --- | --- |
| Lint | Spectral, with rules for camelCase, a `code` on every error and a tag on every operation | A rule breaks |
| Server | openapi-generator, `spring` with `interfaceOnly`; controllers implement the interfaces | A controller misses an operation |
| Client | openapi-typescript and openapi-fetch for the React app | Types drift from frontend code |
| Contract test | Schemathesis against the Compose stack | A response differs from its schema |
| Breaking change | oasdiff against `main` | A change breaks `/v1` |

A sample operation, the story move with its gate outcomes:

```yaml
/projects/{key}/stories/{n}/move:
  post:
    tags: [task]
    operationId: moveStory
    summary: Move a story one status forward, or back with a comment
    parameters:
      - $ref: '#/components/parameters/ProjectKey'
      - $ref: '#/components/parameters/StoryNumber'
      - $ref: '#/components/parameters/IfMatch'
    requestBody:
      required: true
      content:
        application/json:
          schema:
            type: object
            required: [toStatus]
            properties:
              toStatus: { $ref: '#/components/schemas/StoryStatus' }
              comment: { type: string, description: Required when moving back }
    responses:
      '200': { description: Moved now (gate owner or backward move), content: { application/json: { schema: { $ref: '#/components/schemas/Story' } } } }
      '202': { description: Waiting for the gate owner, content: { application/json: { schema: { $ref: '#/components/schemas/Approval' } } } }
      '409': { $ref: '#/components/responses/Conflict' }       # version.conflict, approval.pending
      '422': { $ref: '#/components/responses/Unprocessable' }  # flow.skip_step, comment.required
      '403': { $ref: '#/components/responses/Forbidden' }
      '404': { $ref: '#/components/responses/NotFound' }
```

## Open questions

None. Answered on 6 Dec 2026: `/v1` stays in the path; Owners and Admins start and close sprints; old keys resolve silently in the API; tokens are limited to 300 calls a minute; the doc tree loads in one call.

One change is not yet in the FRs: FR-3 names no role for starting and closing sprints. This contract uses Owner and Admin; FR-3.4 and AC-3 should be updated to match.
