# FR-2 · Wiki

Dec 6, 2026 · @My

## Purpose and scope

The wiki is each project's written source of truth and replaces Outline. People and agents co-edit docs live. The docs follow a fixed chain from pillar to cycle, and a cycle doc drives its sprint on the Task page.

FR-2 covers:

- The doc tree, the chain doc types and the free area
- Templates and the structure guard
- The editor, live co-editing and comments
- Named versions, archive and delete
- How cycle docs drive sprints and show task status
- Search, attachments, export and cross-project links
- The API that `roxctl workspace wiki` uses
- Markdown import and paste, for the manual move from Outline

FR-1 sets the rules for sign-in, projects, roles and tokens; this doc builds on them. FR-3 covers the Task page, and this doc covers only the cycle-to-sprint link.

Each requirement has an ID (FR-2.x.y), a priority (**Must** or **Should**) and one testable sentence. Items marked *(proposed)* came from the author, not the interview, and need sign-off.

## Decisions

Eighteen product decisions shape FR-2. They came from two interview rounds and are settled unless reopened.

| # | Question | Decision |
| --- | --- | --- |
| W1 | Two people edit one doc at once? | Live co-editing with presence cursors |
| W2 | How strict is the structure guard? | The chain is enforced; a separate free area takes any doc |
| W3 | Cycle sub-docs? | A fixed set, created from templates when a cycle starts; Daily NN added per day |
| W4 | How are docs read and written by tools? | Stored as rich blocks; the API reads and writes Markdown without loss |
| W5 | How does a cycle doc relate to its sprint? | The cycle doc drives the sprint; task status shows back in the doc as live blocks |
| W6 | Import from Outline? | Manual migration; the wiki offers Markdown import and paste |
| W7 | Sharing beyond members? | Export to Markdown and PDF, and links and embeds across projects the reader is in. No public links |
| W8 | Search reach? | Full text in the current project |
| W9 | Versions? | Named versions only, saved by a person |
| W10 | Attachment limits? | Any type; no size limit set by the app, the storage's single upload ceiling (about 5 GB) applies (card #221) |
| W11 | Who changes templates? | Owners and Admins, per project |
| W12 | Who can edit docs? | Owner, Admin and Member edit; Guests read and comment (FR-1) |
| W13 | Safety net beyond named versions? | A hidden daily snapshot of each changed doc, kept 30 days, restorable by Owners and Admins |
| W14 | Do chain docs have a status? | Draft or Ratified. The Gate 0 owner ratifies pillars, strategies, tactics and plans; the Gate 1 owner ratifies cycles |
| W15 | Can a ratified doc be edited? | Yes; any edit returns it to Draft until it is ratified again |
| W16 | How long does Trash keep deleted docs? | 7 days |
| W17 | Where do notifications go? | In the app only; no email |
| W18 | Links between the chain and the free area? | Both ways, as links and embeds |

## Doc model

A project's wiki has two areas. The chain runs pillar → strategy → tactic → plan → cycle: a plan has many cycles, and each cycle is one sprint. The free area takes any doc at any depth.

&#91;embedded content: wiki doc model · chain, free area, sprint link\]

The guard enforces every arrow inside the chain. The free area is not checked.

## FR-2.1 Tree and navigation

The sidebar shows two roots: **Chain** (pillars down to cycles) and **Free area**. A doc's place in the tree is its parent, and its URL is `<base>/<key>/wiki/<doc-slug>`.

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-2.1.1 | Must | The sidebar shows the project's tree under two roots, Chain and Free area, with expand and collapse per node. |
| FR-2.1.2 | Must | Each doc has a slug made from its title, unique in the project; renaming keeps the old slug as a redirect. |
| FR-2.1.3 | Must | Each doc shows a breadcrumb of its ancestors, each one a link. |
| FR-2.1.4 | Must | A title filter at the top of the sidebar narrows the tree as the user types and keeps matching docs' ancestors visible. |
| FR-2.1.5 | Must | Members can reorder siblings and move docs by drag or a **Move to…** menu; a move the guard forbids is refused with the reason. |
| FR-2.1.6 | Must | A child's order is kept per parent and is the same for every reader. |
| FR-2.1.7 | Should | The sidebar remembers each user's expanded nodes per project. |
| FR-2.1.8 | Should | A **Recent** list shows the 10 docs the user opened last in this project. |
| FR-2.1.9 | Should | Doc pages show the type, status, owner and last editor in a properties bar under the title *(proposed)*. |

Acceptance:

- Renaming "Q1 strategy" to "2027 strategy" changes its slug, and the old URL returns 301 to the new one.
- Dragging a cycle doc under a pillar is refused with "A cycle must sit under a plan".

## FR-2.2 Doc types, templates and the guard

Every doc has a type, and the type sets where the doc may sit and which template it starts from. The guard checks every create, move and rename, in the UI and the API alike.

| Type | Allowed parent | Children | Title rule |
| --- | --- | --- | --- |
| Pillar | Chain root | Strategies | Free text |
| Strategy | Pillar | Tactics | Free text |
| Tactic | Strategy | Plans | Free text |
| Plan | Tactic | Cycles | `Plan N` with an optional name |
| Cycle | Plan | The fixed sub-docs only | `Cycle N: YYMMDD-slug`, for example `Cycle 14: 261130-ke-hoach` |
| Cycle sub-doc | Cycle | None | Brief, Scope, Team, Risks, Kickoff, Daily NN, Review |
| Free doc | Free area root or another free doc | Free docs | Free text |

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-2.2.1 | Must | Creating a doc asks for its type when the parent allows more than one; the doc starts from that type's template. |
| FR-2.2.2 | Must | The guard refuses a create, move or rename that breaks the table above, with a message naming the rule; the API answers 422 with the same message. |
| FR-2.2.3 | Must | Creating a cycle creates its Brief, Scope, Team, Risks, Kickoff and Review sub-docs from their templates. |
| FR-2.2.4 | Must | **New daily** under a cycle adds `Daily NN`, numbered from 01 within that cycle. |
| FR-2.2.5 | Must | Fixed sub-docs cannot be renamed, moved or deleted on their own; they go with their cycle. |
| FR-2.2.6 | Must | Plan and cycle numbers are assigned by the server, rise by one per project, and are never reused. |
| FR-2.2.7 | Must | Owners and Admins can edit the project's copy of each template in **Settings → Templates**; edits apply to new docs only. |
| FR-2.2.8 | Must | **Reset to built-in** restores a template to the shipped version. |
| FR-2.2.9 | Must | Pillars, strategies, tactics, plans and cycles carry a status of Draft or Ratified; new docs start as Draft. |
| FR-2.2.10 | Must | Only the Gate 0 owner can ratify a pillar, strategy, tactic or plan, and only the Gate 1 owner can ratify a cycle. |
| FR-2.2.11 | Must | Any edit to a ratified doc, by a person or the API, returns it to Draft and shows a banner naming who changed it. |
| FR-2.2.12 | Should | Changing the type of an existing doc is allowed only where the guard still holds at its current place *(proposed)*. |

Acceptance:

- Creating a doc named "Notes" under a plan is refused; the same doc is accepted under Free area.
- Creating Cycle 15 under Plan 4 also creates six sub-docs, with each one's template content.
- A Member who is not the Gate 0 owner sees no **Ratify** button on a strategy.
- Fixing a typo in a ratified tactic turns it back to Draft.

## FR-2.3 Editor

The editor is block-based, opens in edit mode for anyone who can edit, and every block has a Markdown form. That form is what the API reads and writes (FR-2.8).

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-2.3.1 | Must | Supported blocks: headings 1–3, paragraph, bullet, numbered and check lists, quote, code with language, table, divider, image, file, callout and toggle. |
| FR-2.3.2 | Must | Inline marks: bold, italic, strike, inline code, link and highlight. |
| FR-2.3.3 | Must | Typing `/` opens a block menu filtered as the user types; Enter inserts, Esc closes. |
| FR-2.3.4 | Must | Typing `@` opens a picker of project members, docs and tasks; the choice becomes a live chip that follows renames. |
| FR-2.3.5 | Must | Markdown shortcuts work as typed: `#`, `-`, `1.`, `[]`, `>`, three backticks and `---`. |
| FR-2.3.6 | Must | Pasting Markdown or HTML converts it to blocks; images in the paste become attachments. |
| FR-2.3.7 | Must | A **Doc link** block embeds a card for another doc, from this project or another project the reader is in. |
| FR-2.3.8 | Must | A **Task list** block shows live tasks from a saved filter, read-only in the doc (FR-2.6). |
| FR-2.3.9 | Must | Undo and redo cover the user's own changes in the current session. |
| FR-2.3.10 | Must | Every block and inline mark round-trips through Markdown without loss; blocks with no Markdown form use a fenced directive *(proposed)*. |
| FR-2.3.11 | Should | A table of contents built from headings shows beside docs longer than three headings *(proposed)*. |
| FR-2.3.12 | Should | Editing works with keyboard only, and every menu has an accessible name. |

Acceptance:

- Exporting a doc that uses every block to Markdown and importing it back gives the same doc.
- After a member's display name changes, every `@` chip for them shows the new name.

## FR-2.4 Collaboration

Everyone who can edit a doc edits it live together. Changes save as they are typed, with no Save button, and Guests join through comments.

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-2.4.1 | Must | Two or more editors can type in one doc at once; each sees the others' changes within 1 second on a normal connection *(proposed)*. |
| FR-2.4.2 | Must | Each editor's cursor and selection show in their colour with their name; avatars of people in the doc show in the header. |
| FR-2.4.3 | Must | Changes save continuously; closing the tab loses nothing that showed as saved. |
| FR-2.4.4 | Must | A lost connection keeps local edits, shows "Offline", and merges them on reconnect without overwriting others' work. |
| FR-2.4.5 | Must | A write through the API while people are editing merges into the live doc, and they see it appear. |
| FR-2.4.6 | Must | Anyone with comment rights can comment on selected text or a whole doc, reply in a thread and resolve it. |
| FR-2.4.7 | Must | An `@` mention in a comment or doc notifies that member in the app. |
| FR-2.4.8 | Must | A comment keeps its anchor when the text around it is edited; if the anchored text is deleted, the thread stays listed as "detached". |
| FR-2.4.9 | Should | Resolved threads hide from the margin and stay in a **Resolved** list. |
| FR-2.4.10 | Should | Notifications appear only in the app, under a bell in the top bar, with unread counts; the wiki sends no email. |

Acceptance:

- Two browsers edit the same paragraph at once, and both end with the same text, containing both edits.
- `roxctl workspace wiki update` on an open doc shows in the open editor without a reload.

## FR-2.5 Versions, archive and delete

People see only the versions they save by name. Behind them, a hidden daily snapshot lets Owners and Admins recover from a bad paste or a wrong agent write. Archived docs leave the tree but stay readable, and deleted docs wait 7 days in Trash.

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-2.5.1 | Must | Any editor can **Save version** with a name and optional note; the version stores the full doc, its title and its author. |
| FR-2.5.2 | Must | The **Versions** panel lists a doc's versions newest first and shows any one read-only. |
| FR-2.5.3 | Must | Any two versions, or a version and the live doc, can be compared as a diff of added and removed text. |
| FR-2.5.4 | Must | Owners, Admins and Members can restore a version; restoring changes the live doc for everyone at once and saves the old state as a version named "Before restore". |
| FR-2.5.5 | Must | Ratifying a chain doc saves a version named "Ratified" with the ratifier and date. |
| FR-2.5.6 | Must | Once a day, the server snapshots every doc that changed that day; snapshots are kept 30 days and are not listed in Versions. |
| FR-2.5.7 | Must | Owners and Admins can open **Snapshots** on a doc, preview any snapshot and restore it; restoring saves the old state as "Before restore". |
| FR-2.5.8 | Must | An editor can archive a doc and its children; archived docs are read-only, hidden from the tree, and listed in **Archive**. |
| FR-2.5.9 | Must | An editor can delete a doc and its children to **Trash**; Owners and Admins restore from Trash or empty it. |
| FR-2.5.10 | Must | Trash erases docs, their versions and their snapshots 7 days after deletion. |
| FR-2.5.11 | Must | Links and `@` chips to an archived or deleted doc show it as archived or deleted rather than breaking. |

Acceptance:

- Saving "Before review", editing, then restoring it brings the doc back, with "Before restore" listed above it.
- A deleted cycle restored from Trash returns with all its sub-docs in place.

## FR-2.6 Cycle docs and the Task page

A cycle doc is the source of truth for one sprint. Its fields create and update the sprint, and its sub-docs are the sprint's reports. Task status flows back into the doc as live blocks; doc text never edits tasks.

| Cycle doc part | Feeds on the Task page |
| --- | --- |
| Cycle number, title, start and end date, goal | The sprint's name, dates and goal |
| Brief | Sprint overview: purpose and objectives |
| Scope (Task list block) | Shows the sprint's tasks live; the list itself lives on the Task page |
| Team | Sprint members and capacity |
| Kickoff, Daily NN, Review | The Report tab's begin, daily and end reports |

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-2.6.1 | Must | Creating a cycle doc creates its sprint on the Task page; **New sprint** on the Task page creates the cycle doc under a chosen plan. |
| FR-2.6.2 | Must | No sprint exists without a cycle doc, and no cycle doc without a sprint. |
| FR-2.6.3 | Must | Editing the cycle's dates or goal in the doc updates the sprint within 2 seconds *(proposed)*. |
| FR-2.6.4 | Must | The sprint's dates and goal are read-only on the Task page and link to the cycle doc. |
| FR-2.6.5 | Must | The Scope sub-doc holds a Task list block filtered to the sprint, showing each task's ID, title, assignee and status live. |
| FR-2.6.6 | Must | The Report tab lists the cycle's Kickoff, Daily NN and Review docs as a table: type, date, author and link. |
| FR-2.6.7 | Must | A task shows every doc that mentions it, in a **Docs** list on the task. |
| FR-2.6.8 | Must | A cycle doc cannot be archived or deleted while its sprint is active. |
| FR-2.6.9 | Must | A sprint can start only when its cycle doc is Ratified; the Start button names the Gate 1 owner while it is Draft. |
| FR-2.6.10 | Must | Editing a running sprint's cycle doc returns it to Draft but does not stop the sprint; the sprint header shows "Cycle doc changed since ratified". |
| FR-2.6.11 | Should | Closing a sprint fills the Review doc's summary table from sprint data: done, carried over, velocity *(proposed)*. |

Acceptance:

- Moving Cycle 14's end date in the doc moves the sprint's end on the Task page without a reload.
- Moving a task to Done on the board updates its status in the Scope doc while the doc is open.

## FR-2.7 Search, attachments and export

Search covers the full text of the current project. Attachments take any file, sent straight to private storage. Any reader can export a doc as Markdown or PDF.

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-2.7.1 | Must | Search matches titles and body text in the current project, ranks title hits first, and shows a highlighted snippet per result. |
| FR-2.7.2 | Must | Results filter by doc type, author, status and archived or not. |
| FR-2.7.3 | Must | A saved edit is searchable within 10 seconds *(proposed)*. |
| FR-2.7.4 | Must | Search returns results in under 500 ms for a project with 10,000 docs *(proposed)*. |
| FR-2.7.5 | Must | Files of any type and size attach by drag, paste or the `/` menu; the browser sends the bytes straight to private object storage through a signed URL valid 15 minutes (card #221); images show inline, other files as cards with name, size and a download link. |
| FR-2.7.6 | Must | Attachments are served only to people who can read the doc: the app checks access, then redirects to a signed storage URL valid 5 minutes; the bucket is never public (card #221). |
| FR-2.7.7 | Must | ~~An upload over 100 MB is refused before it starts.~~ Withdrawn by card #221: the app sets no limit; an upload storage refuses shows storage's reason. |
| FR-2.7.8 | Must | Any reader can export a doc as Markdown (with attachments in a .zip) or as PDF. |
| FR-2.7.9 | Should | Exporting a doc with its children gives a .zip that mirrors the tree. |
| FR-2.7.10 | Should | Attachments no doc or version uses are erased after 30 days *(proposed)*. |

Acceptance:

- A word typed in a doc is found by search on the next try, with the doc as the top result for a title match.
- A non-member opening an attachment's URL gets 404.

## FR-2.8 API and roxctl

Everything a person can do in the wiki, a personal token can do through the API, in Markdown. `roxctl workspace wiki` keeps its commands and flags; only its backend changes from Outline to this API.

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-2.8.1 | Must | The API reads, searches, creates, updates, moves, archives, restores and deletes docs, with the same guard and role checks as the UI. |
| FR-2.8.2 | Must | Doc bodies go in and out as Markdown (FR-2.3.10); the response also carries ID, slug, type, parent, status, version and update time. |
| FR-2.8.3 | Must | An update carries the version it was based on; the server merges it into the live doc rather than replacing it. |
| FR-2.8.4 | Must | Every `roxctl workspace wiki` command in the aos spec (`docs/specs/roxctl-workspace.md`) works unchanged against the new API. |
| FR-2.8.5 | Must | A doc can be addressed by ID, by slug, or by its path of titles from the root. |
| FR-2.8.6 | Must | API changes are recorded as the token's user, marked "via token", and show in live editors as that user (FR-1.7.8). |
| FR-2.8.7 | Must | The API is described in an OpenAPI file served at `<base>/api/openapi.json`. |
| FR-2.8.8 | Should | Change events (doc created, updated, moved, deleted) stream to subscribers over Server-Sent Events *(proposed)*. |

Acceptance:

- The roxctl wiki test suite that passes against Outline today passes against the new API.
- An API update from a stale version merges with live edits and loses neither.

## FR-2.9 Markdown import

Docs move from Outline by hand, so the wiki takes Markdown in two ways: paste into the editor (FR-2.3.6), or import a file or a .zip. There is no direct Outline connector.

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-2.9.1 | Must | Editors can import one `.md` file, or a `.zip` of folders and `.md` files, under a chosen parent. |
| FR-2.9.2 | Must | In a .zip, folders become parent docs and files become child docs; a folder with a same-named `.md` file uses that file as its body. |
| FR-2.9.3 | Must | Images and files the Markdown links to with relative paths inside the .zip become attachments. |
| FR-2.9.4 | Must | Imported docs get the Free doc type unless the import targets a chain parent, where the guard applies to each doc. |
| FR-2.9.5 | Must | Before anything is written, a preview lists every doc to create and every guard refusal; the user confirms or cancels. |
| FR-2.9.6 | Must | An import writes all docs or none. |
| FR-2.9.7 | Must | Links between imported files are rewritten to the new docs; links that cannot be resolved are listed in the result. |
| FR-2.9.8 | Should | A doc's front matter (`title`, `type`) sets its title and type when present *(proposed)*. |

Acceptance:

- An Outline collection exported as Markdown imports into Free area with the same tree, images inline, and internal links working.
- An import with one guard refusal writes nothing and names the refused file.

## Out of scope

- A direct Outline importer, and moving Outline history or comments
- Public links and sharing a doc with people outside the project
- Per-doc permissions; access follows the project role (FR-1)
- Search across projects
- Automatic versions shown to readers; the daily snapshot is for recovery only
- Email notifications
- Editing tasks from doc text; tasks change only on the Task page or through its API
- Agent and Plugin integrations beyond the API

## Non-functional notes

- **Scale:** 10,000 docs per project, 20 people in one doc at once, docs up to 1 MB of text *(proposed)*.
- **Durability:** a change that shows as saved survives a server restart.
- **Cross-project links:** a reader who is not a member of the linked project sees "Restricted doc", with no title or content.
- **Audit:** create, move, archive, delete, restore, version restore, template edits and imports go to the project audit log (FR-1).
- **Accessibility:** WCAG 2.1 AA for the tree, the editor menus and comments *(proposed)*.

## Open questions

None. All review questions were answered on 6 Dec 2026 and are recorded as W13–W18 in Decisions.
