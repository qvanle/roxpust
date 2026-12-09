# AC-3 · Acceptance criteria for FR-3 (task)

Dec 6, 2026 · @My

## How to read and run

FR-3 is accepted when every scenario for a **Must** requirement passes on a local `/pma` build. Each scenario names the FR-3 requirement it proves, and every requirement has at least one scenario.

- **Format:** Given (starting state), When (one action), Then (what must be true).
- **AC IDs:** `AC-3.x.n`, grouped like FR-3; the Covers column names the requirement IDs.
- **Level:** **E2E** runs in a browser (Playwright), **API** runs as an integration test, **Ops** needs a clock change or a job run and is scripted where possible.
- **Pass rule:** a failing scenario for a Must requirement blocks release. A failing Should scenario, or a non-blocking check, is logged as a known issue with an owner.
- **Where:** no staging. Every run uses the local stack from AC-1 (app, Postgres, object storage, test OIDC server) built with `ROX_BASE_PATH=/pma`, reseeded per run, in CI on each merge to main.
- **Two browsers:** live-update scenarios run two sessions side by side as different users.
- **Depends on AC-1 and AC-2:** sign-in, roles, tokens and cycle docs are assumed to pass.

## Test fixtures

Users and projects come from AC-1, and the wiki chain from AC-2. On top of them, `alpha` holds these gates, stories and sprints, reloaded before each run.

| Gate | Owner in `alpha` |
| --- | --- |
| Gate 0, Gate 3, Gate 6 | `owner1` |
| Gate 1, Gate 2, Gate 4 | `admin1` |
| Gate 5 | `member1` |

| Fixture | State |
| --- | --- |
| `ALPHA-1` | Idea, backlog, rank 1, no assignee |
| `ALPHA-2` | Review, in Cycle 14's sprint, assignee `member1` |
| `ALPHA-3` | Ready, in Cycle 14's sprint, blocked by `ALPHA-4` |
| `ALPHA-4` | Implementing, in Cycle 14's sprint, 2 of 3 sub-tasks done |
| `ALPHA-5` … `ALPHA-12` | Done, in Cycle 14's sprint |
| `ALPHA-13` … `ALPHA-40` | Backlog, mixed status, priority, labels and tactic Runbooks |
| Cycle 14 sprint | Plan 4, Active, ends in 5 days |
| Cycle 15 sprint | Plan 4, Planned, cycle doc Draft |
| Cycle 20 sprint | Plan 5 (a second plan under Runbooks), Active |
| Plan 4 history | 6 closed sprints with 7, 9, 8, 10, 6 and 9 stories done |
| Labels | `infra` (blue), `docs` (green) |
| Saved filter | "Ready, unassigned" |
| CSV files | `stories-ok.csv` (5 rows; one in Review, one with a new label `ops`); `stories-200.csv` (200 rows, row 87 has an unknown assignee) |

## AC-3.1 Stories and sub-tasks

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-3.1.1 | FR-3.1.1 | — | `member1` creates a story from the backlog, a board column, a sprint and the API | Four stories exist, numbered `ALPHA-41` to `ALPHA-44`, each starting in Idea | API |
| AC-3.1.2 | FR-3.1.1 | — | `guest1` tries to create a story | It is refused | API |
| AC-3.1.3 | FR-3.1.2 | — | `member1` creates a story with every field set, then sends an unknown field | All fields save; the unknown field is refused | API |
| AC-3.1.4 | FR-3.1.2 | — | `member1` creates a story with a 201-character title | It is refused with the 200-character limit | API |
| AC-3.1.5 | FR-3.1.3 | `ALPHA-4` has 3 sub-tasks | `member1` adds one, assigns it, ticks one and drags the last to the top | All four changes save, in that order | E2E |
| AC-3.1.6 | FR-3.1.4 | `ALPHA-4` has 2 of 3 sub-tasks done | The board and backlog list load | Its card and row show "2 of 3" | E2E |
| AC-3.1.7 | FR-3.1.5 | — | `admin1` creates, renames, recolours and deletes a label; `member1` tries the same | `admin1` succeeds each time; `member1` is refused | API |
| AC-3.1.8 | FR-3.1.6 | — | `member1` links `ALPHA-1` as "blocks" `ALPHA-13` | `ALPHA-1` shows "blocks ALPHA-13" and `ALPHA-13` shows "blocked by ALPHA-1" | E2E |
| AC-3.1.9 | FR-3.1.7 | `ALPHA-3` is blocked by `ALPHA-4` | `ALPHA-4` reaches Done | `ALPHA-3`'s "Blocked" mark goes away | E2E |
| AC-3.1.10 | FR-3.1.8 | `ALPHA-13` links to tactic Runbooks | Runbooks is archived in the wiki | The tactic field still links to it, marked "archived" | E2E |
| AC-3.1.11 | FR-3.1.9 | — | `member1` attaches a 101 MB file to `ALPHA-1` | It goes straight to storage and is listed with name, size and download (card #221) | E2E |
| AC-3.1.12 | FR-3.1.10 | — | `member1` tries to delete `ALPHA-1`; `admin1` deletes it, then restores it from Trash | `member1` is refused; `ALPHA-1` returns with all fields | E2E |
| AC-3.1.13 | FR-3.1.10 | `ALPHA-1` was deleted 7 days ago | The trash job runs | `ALPHA-1` is erased | Ops |
| AC-3.1.14 | FR-3.1.11 | `ALPHA-41` was deleted and erased | `member1` creates a story; another story links to `ALPHA-41` | The new story is not `ALPHA-41`; the link shows "deleted" | API |
| AC-3.1.15 | FR-3.1.2 | The project key changes from `alpha` to `core` | `/pma/core/task/ALPHA-2` and `CORE-2` are opened | Both open the same story, shown as `CORE-2` | E2E |
| AC-3.1.16 | FR-3.1.12 | The key changed from alpha to core | ALPHA-2 is opened from an old link, read through the API, and searched; then the clock moves 91 days ahead and it is opened again | All three first reach CORE-2; after 91 days ALPHA-2 returns 404 | API |

## AC-3.2 Status flow and gate approvals

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-3.2.1 | FR-3.2.1 | — | The status list is read in `alpha` and `beta` | Both list Idea, Refining, Ready, Specifying, Implementing, Review, Done, in that order; no status can be added | API |
| AC-3.2.2 | FR-3.2.2 | `ALPHA-3` is Ready | `admin1` moves it straight to Implementing | It is refused with "Move one step at a time" | API |
| AC-3.2.3 | FR-3.2.3 | — | `admin1` sets Gate 5's owner to `owner1`; `member1` tries the same | `admin1` succeeds; `member1` is refused | API |
| AC-3.2.4 | FR-3.2.4 | `ALPHA-2` is Review | `member1` drags it to Done | It stays in Review, and its card shows "Waiting for owner1" | E2E |
| AC-3.2.5 | FR-3.2.5 | `ALPHA-2` waits at Gate 6 | `owner1` approves | `ALPHA-2` is Done | E2E |
| AC-3.2.6 | FR-3.2.5 | `ALPHA-2` waits at Gate 6 | `owner1` rejects with note "Missing tests" | `ALPHA-2` stays in Review, and "Missing tests" is posted as `owner1`'s comment | E2E |
| AC-3.2.7 | FR-3.2.6 | `ALPHA-1` is Idea | `admin1` (Gate 2 owner) moves it to Refining | It moves at once; activity says "self-approved" | API |
| AC-3.2.8 | FR-3.2.7 | `ALPHA-2` is Review | `member1` moves it back to Implementing without a comment, then with one | The first is refused; the second moves it, with no approval | E2E |
| AC-3.2.9 | FR-3.2.7 | `ALPHA-2` is Review | `guest1` tries to move it back | It is refused | API |
| AC-3.2.10 | FR-3.2.8 | Gate 4 has no owner | `member1` moves `ALPHA-3` to Specifying, then `admin1` approves | The move waits, `admin1` can approve it, and **Settings → Gates** shows a warning for Gate 4 | E2E |
| AC-3.2.11 | FR-3.2.9 | Two moves wait at Gates 5 and 6 | `guest1` opens **Waiting** | Both show with gate, story, move, who asked, owner and time waited | E2E |
| AC-3.2.12 | FR-3.2.10 | `ALPHA-2` waits at Gate 6 | `admin1` makes `member1` the Gate 6 owner | The approval now names `member1`, who can approve it; `owner1` no longer can | API |
| AC-3.2.13 | FR-3.2.11 | AC-3.2.4 to AC-3.2.8 have run | `ALPHA-2`'s activity is read | Each request, approval, rejection and backward move is listed with who and when | API |
| AC-3.2.14 | FR-3.2.12 | Agent has not shipped | `admin1` opens the Gate owner picker | Only members are offered | E2E |
| AC-3.2.15 | FR-3.2.13 | ALPHA-2 waits at Gate 6 | admin1 asks to move it to Done too | It is refused with "Already waiting for approval"; one pending approval remains | API |
| AC-3.2.16 | FR-3.2.14 | ALPHA-2 waits at Gate 6 | member1 moves it back to Implementing with a comment | The approval is cancelled, gone from Waiting, and the cancel is in the activity | E2E |
| AC-3.2.17 | FR-3.2.15 | ALPHA-3 is Ready and blocked by ALPHA-4 | member1 moves it to Specifying | The request is accepted; admin1's approval shows the Blocked mark and ALPHA-4 | E2E |

## AC-3.3 Backlog

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-3.3.1 | FR-3.3.1 | — | `guest1` opens the backlog | It lists `ALPHA-1` and `ALPHA-13` to `ALPHA-40` in rank order, with ID, title, status, priority, assignee, tactic, labels and due date; no sprint stories | E2E |
| AC-3.3.2 | FR-3.3.2 | — | `member1` drags `ALPHA-20` above `ALPHA-13`, then uses **Move to bottom** on `ALPHA-1` | `admin1` sees the same new order | E2E |
| AC-3.3.3 | FR-3.3.2 | — | `guest1` tries to re-rank | It is refused | API |
| AC-3.3.4 | FR-3.3.3 | — | `member1` filters by status, tactic, label, assignee, priority and text, one at a time | Each narrows the list correctly; clearing it shows the same order as before | E2E |
| AC-3.3.5 | FR-3.3.3 | A filter shows only label `infra` | `member1` drags one `infra` story above another | In the unfiltered list it sits directly above that story | E2E |
| AC-3.3.6 | FR-3.3.4 | — | `member1` drags `ALPHA-13` onto Cycle 15's sprint | It leaves the backlog and shows in that sprint | E2E |
| AC-3.3.7 | FR-3.3.5 | — | `member1` saves a filter "Urgent infra" | `guest1` sees it, and a wiki Task list block can pick it | E2E |
| AC-3.3.8 | FR-3.3.6 | — | `member1` groups the backlog by tactic | Stories group under Runbooks and "No tactic", each with a count | E2E |
| AC-3.3.9 | FR-3.3.7 | — | `member1` creates a story from the backlog header, then one from the row under `ALPHA-15` | The first lands at the bottom; the second lands right under `ALPHA-15` | E2E |

## AC-3.4 Sprints

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-3.4.1 | FR-3.4.1 | — | `member1` tries to rename Cycle 14's sprint or change its dates on the Task page | All fields are read-only and link to the cycle doc | E2E |
| AC-3.4.2 | FR-3.4.2 | Cycle 15's doc is Draft | `admin1` clicks **Start** on its sprint | It is refused; after ratifying the doc, Start makes the sprint Active | E2E |
| AC-3.4.3 | FR-3.4.3 | Cycle 14 (Plan 4) and Cycle 20 (Plan 5) are Active | `admin1` starts Cycle 15 (Plan 4) | Three sprints are Active at once, each with its own board | E2E |
| AC-3.4.4 | FR-3.4.4 | `ALPHA-2` is in Cycle 14's sprint | `member1` adds it to Cycle 20's sprint | It moves to Cycle 20 and leaves Cycle 14; it is never in both | API |
| AC-3.4.5 | FR-3.4.5 | — | `member1` opens the calendar in month, then quarter view | Each sprint is a bar coloured by plan, with Planned, Active or Closed shown by word and shape | E2E |
| AC-3.4.6 | FR-3.4.6 | — | `member1` opens Cycle 14's sprint | The header shows name, dates, "5 days left", goal, "8 of 11 done" and a link to the cycle doc | E2E |
| AC-3.4.7 | FR-3.4.7 | — | `member1` opens Cycle 14's board | There is one column per status, in order; a card drag follows AC-3.2 | E2E |
| AC-3.4.8 | FR-3.4.8 | — | `member1` turns on swimlanes by assignee and reloads | Rows per assignee plus "Unassigned"; still on after reload, off for `admin1` | E2E |
| AC-3.4.9 | FR-3.4.9 | — | `member1` opens the list view and drags `ALPHA-4` to the top | The list shows the sprint in rank order, with `ALPHA-4` first for everyone | E2E |
| AC-3.4.10 | FR-3.4.10 | — | `member1`, by keyboard only, moves a story to another status, sprint and rank | All three work through **Move to…** | E2E |
| AC-3.4.11 | FR-3.4.11 | Cycle 14 has 3 open stories; Cycle 15 is Planned | `admin1` closes Cycle 14, sending one story back to the backlog | Two go to Cycle 15 (the default) and one to the backlog | E2E |
| AC-3.4.12 | FR-3.4.11 | Plan 5 has no Planned sprint | `admin1` closes Cycle 20 | The dialog defaults every open story to the backlog | E2E |
| AC-3.4.13 | FR-3.4.12 | Cycle 14 is Closed | `member1` tries to move a story in it | It is refused; its stories, counts and reports still show | E2E |
| AC-3.4.14 | FR-3.4.13 | `member1` and `admin1` have Cycle 14's board open | `admin1` moves `ALPHA-4` | `member1` sees it move without a reload | E2E |
| AC-3.4.15 | FR-3.4.14 | ALPHA-2 waits at Gate 6 in Cycle 14 | admin1 closes Cycle 14, carrying ALPHA-2 to Cycle 15; then owner1 approves | The approval is still waiting in Cycle 15; after approval ALPHA-2 is Done there | E2E |
| AC-3.4.16 | FR-3.4.15 | member1 and admin1 have the same board open | Both move ALPHA-4 to different places in parallel requests | Exactly one move applies, the first to arrive; the other gets 409, and that user sees a notice and ALPHA-4's real place | E2E |

## AC-3.5 Reports

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-3.5.1 | FR-3.5.1 | A test sprint of 10 days starts with 10 stories | One story is done per day | The burndown falls from 10 to 0 along the ideal line, one point per day | E2E |
| AC-3.5.2 | FR-3.5.2 | The same sprint | 2 stories are added on day 3, and all 12 are finished | The line rises by 2 on day 3, marked "+2 added", and ends at 0 | E2E |
| AC-3.5.3 | FR-3.5.3 | Plan 4 has 6 closed sprints with 7, 9, 8, 10, 6 and 9 done | `member1` opens velocity | Six bars in date order with those values, and an average of 8.2 | E2E |
| AC-3.5.4 | FR-3.5.4 | Cycle 14 has Kickoff, Daily 01, Daily 02 and Review | `member1` opens the Report tab | The reports table lists all four with type, date, author and link | E2E |
| AC-3.5.5 | FR-3.5.5 | Cycle 14 is closed | A story from it is reopened in the next sprint | Cycle 14's burndown is unchanged | API |
| AC-3.5.6 | FR-3.5.6 | — | `member1` hovers a burndown point, then switches to table view | Hover shows the date and open count; the table lists the same values per day | E2E |
| AC-3.5.7 | FR-3.5.7 | Cycle 14 closed with 8 done, 2 carried over and 1 returned | `member1` opens its Report tab | The summary row shows done 8, carried 2, returned 1, and the average days from Ready to Done | E2E |
| AC-3.5.8 | FR-3.5.8 | A new project's time zone is Asia/Ho\_Chi\_Minh | One story reaches Done at 23:30 local time and another at 00:30; then admin1 sets the zone to UTC | The burndown counts them on two days; in UTC (16:30 and 17:30) both fall on one day | API |

## AC-3.6 Story detail

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-3.6.1 | FR-3.6.1 | `ALPHA-4` has sub-tasks, a link, an attachment, a doc mention, comments and history | `guest1` opens it | The drawer shows all seven parts | E2E |
| AC-3.6.2 | FR-3.6.2 | `admin1` has the backlog open | `member1` changes `ALPHA-13`'s priority in the drawer | It saves without a button, and `admin1`'s row updates without a reload | E2E |
| AC-3.6.3 | FR-3.6.3 | — | `member1` opens `/pma/alpha/task/ALPHA-2` directly | Cycle 14's sprint shows with `ALPHA-2`'s drawer open | E2E |
| AC-3.6.4 | FR-3.6.4 | — | `guest1` comments with `@member1`, `member1` replies, and `guest1` edits then deletes their own comment | All work; `guest1` cannot edit `member1`'s reply | E2E |
| AC-3.6.5 | FR-3.6.5 | `ALPHA-2` was moved and edited | Anyone opens its activity, then tries to change an entry through the API | Each change is listed with who and when; the change attempt is refused | API |
| AC-3.6.6 | FR-3.6.6 | — | `admin1` assigns `ALPHA-1` to `member1`, mentions them, and a move waits at Gate 5 | `member1` gets three in-app notices; no email is sent | E2E |
| AC-3.6.7 | FR-3.6.7 | `member1` opened `ALPHA-4` from its card | They press Esc | The drawer closes and focus is on `ALPHA-4`'s card | E2E |
| AC-3.6.8 | FR-3.6.8 | `ALPHA-5` is open from the Done column | `member1` clicks next, then previous | The drawer shows `ALPHA-6`, then `ALPHA-5` again | E2E |
| AC-3.6.9 | FR-3.6.9 | member1 commented on ALPHA-2 | admin1 tries to edit it, then deletes it; guest1 tries to delete another of member1's comments | The edit is refused, the delete works, and guest1 is refused | API |

## AC-3.7 API

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-3.7.1 | FR-3.7.1 | `member1` has a read-write token | They create, read, list, update, rank, move and delete a story, and do the same for a sub-task, link, label and comment | Each works where the role allows, and matches the UI | API |
| AC-3.7.2 | FR-3.7.1 | `guest1` has a token | They try to create a story or move one back | 403 | API |
| AC-3.7.3 | FR-3.7.2 | `ALPHA-2` is Review | `member1`'s token moves it to Done | 202 with the pending approval; `ALPHA-2` appears in **Waiting** | API |
| AC-3.7.4 | FR-3.7.2 | `ALPHA-1` is Idea | `admin1`'s token (Gate 2 owner) moves it to Refining | 200; it moves at once | API |
| AC-3.7.5 | FR-3.7.3 | `ALPHA-2` waits at Gate 6 | The API lists pending approvals; `owner1`'s token approves; `member1`'s token tries to reject | The list includes it; the approval moves it to Done; `member1` gets 403 | API |
| AC-3.7.6 | FR-3.7.4 | — | A story is created with a Markdown description and comment, then read back | Both come back as the same Markdown | API |
| AC-3.7.7 | FR-3.7.5 | The backlog has 28 stories | The list is paged 10 at a time with the cursor, then filtered by label `infra` | Three pages cover all 28 with no repeats; the filter returns only `infra` stories | API |
| AC-3.7.8 | FR-3.7.6 | — | `/pma/api/openapi.json` is fetched | It is valid OpenAPI and includes every Task endpoint used above, alongside the wiki's | API |
| AC-3.7.9 | FR-3.7.7 | A client subscribes to story events | `member1` creates, moves and deletes a story | The client receives three events in order | API |

## AC-3.8 CSV import

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-3.8.1 | FR-3.8.1 | — | `admin1` imports `stories-ok.csv`; `member1` tries to import | `admin1` reaches the mapping step; `member1` is refused | E2E |
| AC-3.8.2 | FR-3.8.2 | `stories-ok.csv` uses column names that differ from the fields | `admin1` maps each column and confirms | Title, description, status, assignee (by email and by handle), priority, labels, due date and tactic land in the right fields | E2E |
| AC-3.8.3 | FR-3.8.3 | — | `admin1` uploads `stories-200.csv` | The preview lists 199 stories to create and row 87 as failing with "unknown assignee"; nothing is written yet | E2E |
| AC-3.8.4 | FR-3.8.4 | The preview shows row 87 failing | `admin1` confirms | Nothing is written | API |
| AC-3.8.5 | FR-3.8.5 | `stories-ok.csv` has a row in Review | It is imported | That story is in Review with no pending approval, and its activity says "Imported" | E2E |
| AC-3.8.6 | FR-3.8.6 | `stories-ok.csv` uses label `ops`, which does not exist | It is imported | Label `ops` is created; a row with an unknown tactic would fail instead | E2E |
| AC-3.8.7 | FR-3.8.7 | A CSV has a `vikunja_id` column | It is imported | Each story keeps the old ID, and searching it finds the story | E2E |
| AC-3.8.8 | FR-3.8.8 | — | `admin1` exports the backlog to CSV and imports it back into `alpha` | The file uses the same columns, and the import succeeds | E2E |
| AC-3.8.9 | FR-3.8.9 | stories-ok.csv was imported once | admin1 imports it again and unticks 3 of the 5 rows | The preview warns on all 5 matching titles; only 2 stories are created | E2E |

## Non-functional checks

| AC | Covers | Given | When | Then | Level | Blocks release |
| --- | --- | --- | --- | --- | --- | --- |
| AC-3.N.1 | All endpoints | The local stack seeded with 20,000 stories and a 300-story sprint | The full CI run completes | 95th percentile time is under 2 seconds for every API endpoint and page load, the board included | API | Yes |
| AC-3.N.2 | Concurrency | `member1` and `admin1` have the same board open | Both drag `ALPHA-4` to different columns at the same moment | The first move to arrive applies; the other user gets a notice, not an error page, and both see the same result | E2E | Yes |
| AC-3.N.3 | Audit | A full run of AC-3.1 to AC-3.8 | The audit log is read | Every gate owner change, approval, rejection, delete and import is there | API | Yes |
| AC-3.N.4 | Live updates | Two users have the same board open | One moves 20 cards | Each move shows on the other board within 2 seconds | E2E | No |
| AC-3.N.5 | Accessibility | Board, list and drawer | An automated WCAG 2.1 AA check and a keyboard-only pass run | No serious issues; every status shows as word and shape as well as colour | E2E | No |

AC-3.N.4 and AC-3.N.5 are run and reported but do not block, matching AC-2.

## Coverage

Every FR-3 requirement has at least one scenario.

| FR group | Requirements | Scenarios |
| --- | --- | --- |
| FR-3.1 Stories and sub-tasks | 12 | 16 |
| FR-3.2 Status flow and gate approvals | 15 | 17 |
| FR-3.3 Backlog | 7 | 9 |
| FR-3.4 Sprints | 15 | 16 |
| FR-3.5 Reports | 8 | 8 |
| FR-3.6 Story detail | 9 | 9 |
| FR-3.7 API | 7 | 9 |
| FR-3.8 Moving off Vikunja | 9 | 9 |
| Non-functional | — | 5 |
| **Total** | **82** | **98** |
