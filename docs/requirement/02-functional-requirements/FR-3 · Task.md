# FR-3 · Task

Dec 6, 2026 · @My

## Purpose and scope

The Task page is where each project's stories move from idea to done, and it replaces the old task tool. Stories sit in one ranked project backlog, run in sprints driven by wiki cycle docs, and pass a gate approval at every forward step.

FR-3 covers:

- Stories, sub-tasks, fields and links
- The fixed status flow and gate approvals
- The project backlog and ranking
- Sprints: calendar, board and list views
- Burndown, velocity and the sprint reports table
- The story drawer, comments and activity
- The Task API (roxctl has its own doc)
- CSV import for the manual move off Vikunja

FR-1 sets the rules for sign-in, projects, roles and tokens. FR-2 owns the cycle doc that creates and drives each sprint (FR-2.6); this doc covers the sprint once it exists.

Each requirement has an ID (FR-3.x.y), a priority (**Must** or **Should**) and one testable sentence. Items marked *(proposed)* came from the author, not the interview, and need sign-off.

## Decisions

Seventeen product decisions shape FR-3. They came from two interview rounds and are settled unless reopened.

| # | Question | Decision |
| --- | --- | --- |
| T1 | Who approves gates 2–6? | One project member per gate, set by Owners and Admins; an agent can take a gate later |
| T2 | Is the status flow configurable? | No. Seven fixed statuses and gates for every project |
| T3 | Levels of work item? | Stories, each with simple sub-tasks |
| T4 | How is work estimated? | Not estimated. Burndown and velocity count stories |
| T5 | Where do stories wait before a sprint? | One ranked project backlog; the tactic is a field |
| T6 | Open stories when a sprint closes? | Chosen per story at close: next sprint or back to the backlog |
| T7 | How many sprints can be active? | Any number, across plans or within one |
| T8 | Moving off Vikunja? | Manual, helped by CSV import |
| T9 | Story fields beyond the basics? | Priority, labels, due date and tactic link |
| T10 | Assignees per story? | One; sub-tasks have their own |
| T11 | Who moves stories? | Owners, Admins and Members drag; a gate move waits for the gate owner's approval |
| T12 | Board extras in the first release? | Swimlanes by assignee and saved filters |
| T13 | Story ID format? | `<KEY>-<n>`, for example `AOS-142`, numbered per project |
| T14 | Moving a story back? | Free for editors, with a required comment |
| T15 | Can a gate owner approve their own move? | Yes, logged as self-approved |
| T16 | Deleting a story? | Owners and Admins only, into a 7-day Trash |
| T17 | roxctl pma? | Out of this doc; roxctl gets its own FR doc |

## Status flow

A story moves through seven fixed statuses. Each forward step crosses a gate, and that gate's owner approves the move.

&#91;embedded content: story status flow · 7 statuses, gates 2–6\]

Gate 5 covers two steps: starting the build and handing it to review.

## FR-3.1 Stories and sub-tasks

The story is the only item that moves through the flow. Sub-tasks are checklist items inside a story.

| Field | Type | Rule |
| --- | --- | --- |
| ID | `<KEY>-<n>`, for example `AOS-142` | Assigned by the server, numbered per project, never reused, follows key renames |
| Title | Text | Required, up to 200 characters |
| Description | Rich text, Markdown in the API | Same editor as the wiki (FR-2.3) |
| Status | One of the seven statuses | Starts at Idea |
| Assignee | One project member | Optional |
| Sprint | One sprint or none | None means the story is in the backlog |
| Priority | Urgent, High, Medium, Low | Default Medium |
| Labels | Any number of project labels | Each label has a name and colour |
| Due date | Date | Optional; overdue shows in red with the word "Overdue" |
| Tactic | A wiki tactic in this project | Optional |
| Reporter, created, updated | Set by the server | Read-only |

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-3.1.1 | Must | Owners, Admins and Members create stories from the backlog, a board column, a sprint, or the API. |
| FR-3.1.2 | Must | A story has the fields in the table above and no others in this release. |
| FR-3.1.3 | Must | A sub-task has a title, an optional assignee and a done flag; sub-tasks reorder by drag. |
| FR-3.1.4 | Must | A story shows its sub-task progress as "done of total" on cards and in lists. |
| FR-3.1.5 | Must | Owners and Admins manage the project's labels: create, rename, recolour, delete. |
| FR-3.1.6 | Must | A story can link to another story as blocks, blocked by, or relates to; each link shows on both stories. |
| FR-3.1.7 | Must | A story whose blocker is not Done shows a "Blocked" mark on its card. |
| FR-3.1.8 | Must | The tactic field picks from the project's wiki tactics and links to the doc; archiving the tactic keeps the link with an "archived" mark. |
| FR-3.1.9 | Must | Stories and sub-tasks accept attachments with the wiki's limits (FR-2.7). |
| FR-3.1.10 | Must | Only Owners and Admins delete stories; a deleted story goes to the project Trash, can be restored for 7 days, then is erased. |
| FR-3.1.11 | Must | A deleted story's ID is never reused, and links to it show "deleted". |

Acceptance:

- After the project key changes from `aos` to `core`, `AOS-142` opens `CORE-142`.
- A story blocked by an open story shows "Blocked"; when the blocker reaches Done, the mark goes away.

## FR-3.2 Status flow and gate approvals

Every forward step crosses a gate, and the gate's owner approves it. Gate 0 and Gate 1 ratify wiki docs (FR-2.2); gates 2–6 cover stories.

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-3.2.1 | Must | Every project uses the same seven statuses in this order: Idea, Refining, Ready, Specifying, Implementing, Review, Done. |
| FR-3.2.2 | Must | A story moves forward one status at a time; skipping a status is refused. |
| FR-3.2.3 | Must | Owners and Admins assign one project member as owner of each gate (0–6) in **Settings → Gates**. |
| FR-3.2.4 | Must | A forward move by anyone but that gate's owner becomes a pending approval; the story keeps its status and its card shows "Waiting for \<owner>". |
| FR-3.2.5 | Must | The gate owner approves or rejects with an optional note; approval moves the story, rejection leaves it and posts the note as a comment. |
| FR-3.2.6 | Must | A forward move by the gate's own owner passes at once and is logged as self-approved. |
| FR-3.2.7 | Must | Owners, Admins and Members can move a story back to any earlier status without approval, but must enter a comment saying why. |
| FR-3.2.8 | Must | While a gate has no owner, Owners and Admins can approve it, and **Settings → Gates** shows a warning. |
| FR-3.2.9 | Must | A **Waiting** list shows every pending approval in the project: gate, story, move, who asked, the owner and how long it has waited. |
| FR-3.2.10 | Must | Changing a gate's owner hands that gate's pending approvals to the new owner. |
| FR-3.2.11 | Must | Every request, approval, rejection and backward move is kept in the story's activity. |
| FR-3.2.12 | Should | A gate's owner can later be an agent instead of a member, once Agent ships *(proposed)*. |

Acceptance:

- A Member drags a Review story to Done: it stays in Review, shows "Waiting for" the Gate 6 owner, and reaches Done when they approve.
- Dragging Ready straight to Implementing is refused with "Move one step at a time".

## FR-3.3 Backlog

Each project has one backlog: every story not in a sprint, in a single rank order. Tactic, labels and priority narrow the view; they do not split the backlog.

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-3.3.1 | Must | The backlog lists every story with no sprint, in rank order, showing ID, title, status, priority, assignee, tactic, labels and due date. |
| FR-3.3.2 | Must | Owners, Admins and Members reorder the backlog by drag or **Move to top / bottom**; the order is the same for everyone. |
| FR-3.3.3 | Must | The backlog filters by status, tactic, label, assignee, priority and text; filters never change the rank. |
| FR-3.3.4 | Must | A story is planned into a sprint by drag onto the sprint or **Move to sprint…**, and leaves the backlog. |
| FR-3.3.5 | Must | Named filters can be saved per project and are shared with all members; the wiki's Task list block uses them (FR-2.3.8). |
| FR-3.3.6 | Should | Group the backlog by tactic, with a count per group *(proposed)*. |
| FR-3.3.7 | Should | Inserting a story ranks it at the bottom unless created from a position in the list *(proposed)*. |

Acceptance:

- Filtering by one tactic and dragging a story up places it above its neighbour in the full, unfiltered order.
- A saved filter "Ready, unassigned" shows the same stories on the Task page and in a wiki Task list block.

## FR-3.4 Sprints

A sprint comes from a cycle doc and belongs to that cycle's plan. It runs Planned → Active → Closed, and any number can be active at once. Each sprint has a board view and a list view; a calendar shows all sprints over time.

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-3.4.1 | Must | Sprints are created only with their cycle doc (FR-2.6.1); name, dates and goal come from the doc and are read-only here. |
| FR-3.4.2 | Must | A sprint is Planned, Active or Closed; **Start** needs a ratified cycle doc (FR-2.6.9). |
| FR-3.4.3 | Must | Any number of sprints can be Active at once, in the same plan or different plans. |
| FR-3.4.4 | Must | A story is in at most one sprint at a time. |
| FR-3.4.5 | Must | The calendar shows every sprint as a bar by month or quarter, coloured by plan, with Planned, Active and Closed marked by word and shape. |
| FR-3.4.6 | Must | The sprint header shows name, dates, days left, goal, "done of total" stories and a link to the cycle doc. |
| FR-3.4.7 | Must | The board has one column per status; dragging a card across columns follows the gate rules (FR-3.2). |
| FR-3.4.8 | Must | The board can be split into swimlanes by assignee, with an "Unassigned" lane; the choice is kept per user. |
| FR-3.4.9 | Must | The list view shows the sprint's stories in rank order and allows drag to re-rank. |
| FR-3.4.10 | Must | Every drag has a keyboard and menu alternative: **Move to…** status, sprint or rank. |
| FR-3.4.11 | Must | **Close** opens a dialog listing open stories; each goes to a chosen sprint or back to the backlog, defaulting to the plan's next Planned sprint, else the backlog. |
| FR-3.4.12 | Must | A closed sprint is read-only; its stories, counts and reports stay viewable. |
| FR-3.4.13 | Must | Board and list update live when others move stories, without a reload. |

Acceptance:

- Two sprints from different plans run Active at the same time, each with its own board.
- Closing a sprint with 3 open stories moves each one where the dialog said, and the sprint becomes read-only.

## FR-3.5 Reports

Each sprint has a **Report** tab with a burndown, velocity and the table of reports from its cycle doc. Work is not estimated, so every chart counts stories.

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-3.5.1 | Must | The burndown plots open stories per day from start to end date, against a straight ideal line. |
| FR-3.5.2 | Must | Stories added after start show as a rise in the line, and the chart notes how many were added. |
| FR-3.5.3 | Must | Velocity shows stories reaching Done in each of the plan's last 6 closed sprints, plus the average. |
| FR-3.5.4 | Must | The reports table lists the cycle doc's Kickoff, Daily NN and Review docs: type, date, author and link (FR-2.6.6). |
| FR-3.5.5 | Must | A closed sprint keeps its burndown as it stood at close. |
| FR-3.5.6 | Must | Charts show values on hover and have a table view for screen readers. |
| FR-3.5.7 | Should | A summary row shows done, carried over, returned to backlog, and the average days from Ready to Done *(proposed)*. |

Acceptance:

- A sprint that starts with 10 stories, adds 2 on day 3 and finishes 12 ends its burndown at 0, with "+2 added" marked on day 3.
- A plan's velocity chart shows its last 6 closed sprints in date order.

## FR-3.6 Story detail

Clicking a story opens a drawer over the current view. It has its own URL, `<base>/<key>/task/<ID>`, so it can be shared.

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-3.6.1 | Must | The drawer shows every field, sub-tasks, links, attachments, docs that mention the story (FR-2.6.7), comments and activity. |
| FR-3.6.2 | Must | Editors change fields in place; each change saves at once and shows in other open views live. |
| FR-3.6.3 | Must | Opening `<base>/<key>/task/<ID>` directly shows the story's sprint or backlog with the drawer open. |
| FR-3.6.4 | Must | Anyone with comment rights, Guests included (FR-1), can comment with `@` mentions, reply in threads and edit or delete their own comments. |
| FR-3.6.5 | Must | Activity lists every field change, move, gate request and decision, with who did it and when; it cannot be edited. |
| FR-3.6.6 | Must | Being assigned, mentioned, or asked to approve a gate notifies that member in the app only (FR-2 W17). |
| FR-3.6.7 | Must | Esc closes the drawer and returns focus to the card that opened it. |
| FR-3.6.8 | Should | Next and previous buttons step through the current list or column without closing the drawer *(proposed)*. |

Acceptance:

- A shared link to `AOS-142` opens the right sprint with the drawer showing AOS-142.
- Assigning a story to a member puts a notice under their bell within 5 seconds *(proposed)*.

## FR-3.7 API and roxctl

Everything a member can do on the Task page, a personal token can do through the API. How `roxctl workspace pma` maps onto this API, including Vikunja's domain and tactic paths, is left to the roxctl FR doc.

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-3.7.1 | Must | The API creates, reads, lists, updates, ranks, moves and deletes stories, sub-tasks, links, labels and comments, with the same role and gate checks as the UI. |
| FR-3.7.2 | Must | A forward move through the API by someone other than the gate owner returns 202 with the pending approval, not 200. |
| FR-3.7.3 | Must | The API lists pending approvals and lets a gate owner's token approve or reject them. |
| FR-3.7.4 | Must | Story descriptions and comments go in and out as Markdown. |
| FR-3.7.5 | Must | Story lists page with a cursor and filter by every field in FR-3.3.3. |
| FR-3.7.6 | Must | The API is described in the same OpenAPI file as the wiki (FR-2.8.7). |
| FR-3.7.7 | Should | Story changes stream to subscribers over Server-Sent Events, the same way as wiki changes *(proposed)*. |

Acceptance:

- A token creates a story, moves it to Refining as the Gate 2 owner, and lists the sprint, all through the API.
- A token moving a story across a gate it does not own gets 202, and the story appears in the Waiting list.

## FR-3.8 Moving off Vikunja

Stories move from Vikunja by hand. CSV import loads many at once into the backlog, and there is no direct Vikunja connector.

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-3.8.1 | Must | Owners and Admins can import a CSV file of stories into the project backlog. |
| FR-3.8.2 | Must | Columns map to title, description, status, assignee (by email or handle), priority, labels, due date and tactic; the user confirms the mapping. |
| FR-3.8.3 | Must | A preview shows every story to create and every row that fails, with the reason, before anything is written. |
| FR-3.8.4 | Must | An import writes all rows or none. |
| FR-3.8.5 | Must | Imported stories keep the status given in the file without gate approvals, and their activity records "Imported". |
| FR-3.8.6 | Must | Unknown labels are created; unknown assignees or tactics fail the row. |
| FR-3.8.7 | Should | An optional column keeps the old Vikunja ID on the story, so it can be searched for *(proposed)*. |
| FR-3.8.8 | Should | The backlog exports to CSV with the same columns *(proposed)*. |

Acceptance:

- A CSV of 200 stories with one unknown assignee imports nothing and names the failing row.
- An imported story with status Review lands in Review, with no pending approval.

## Out of scope

- Custom statuses, custom gates and custom fields
- Epics or any level above the story
- Story points, hours and time tracking
- Separate domain or tactic backlogs
- WIP limits and bulk edit
- A direct Vikunja importer and Vikunja history
- Email notifications
- Gate approval by agents (until Agent ships)

## Non-functional notes

- **Scale:** 20,000 stories per project and 300 on one board, opening in under 1 second *(proposed)*.
- **Live updates:** a move by one user shows on others' boards within 2 seconds *(proposed)*.
- **Concurrency:** two people moving the same card at once both see one result; the loser gets a notice, not an error page.
- **Audit:** gate owner changes, approvals, rejections, deletes and imports go to the project audit log (FR-1).
- **Accessibility:** board, list and drawer work by keyboard alone, and status is shown by word and shape as well as colour.

## Open questions

None. All review questions were answered on 6 Dec 2026 and are recorded as T13–T17 in Decisions.
