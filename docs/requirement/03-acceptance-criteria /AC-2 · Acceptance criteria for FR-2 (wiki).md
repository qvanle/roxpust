# AC-2 · Acceptance criteria for FR-2 (wiki)

Dec 6, 2026 · @My

## How to read and run

FR-2 is accepted when every scenario for a **Must** requirement passes on a local `/pma` build. Each scenario names the FR-2 requirement it proves, and every requirement has at least one scenario.

- **Format:** Given (starting state), When (one action), Then (what must be true).
- **AC IDs:** `AC-2.x.n`, grouped like FR-2; the Covers column names the requirement IDs.
- **Level:** **E2E** runs in a browser (Playwright), **API** runs as an integration test, **Ops** needs a clock change, a job run or a restart and is scripted where possible.
- **Pass rule:** a failing scenario for a Must requirement blocks release. A failing scenario for a Should requirement, or a non-blocking check, is logged as a known issue with an owner.
- **Where:** no staging. Every run uses a local stack (app, Postgres, object storage and a test OIDC server) built with `ROX_BASE_PATH=/pma`, on the CI runner or a developer machine, reseeded per run.
- **Automation:** all scenarios run in CI on each merge to main; a release needs a green run.
- **Two browsers:** co-editing scenarios (AC-2.4) run two browser sessions side by side as different users.
- **Clock:** snapshot, trash and orphan-file scenarios move the test clock forward.
- **Depends on AC-1:** sign-in, roles and tokens are assumed to pass.

## Test fixtures

The users and projects are the ones in AC-1 (`owner1`, `admin1`, `member1`, `guest1`, `outsider`, `siteadmin`; projects `alpha` and `beta`). On top of them, `alpha` holds this wiki, reloaded before each run.

| Fixture | Type | Parent | State |
| --- | --- | --- | --- |
| Reliability | Pillar | Chain root | Ratified |
| Self-serve ops | Strategy | Reliability | Ratified |
| Runbooks | Tactic | Self-serve ops | Ratified |
| Plan 4 | Plan | Runbooks | Ratified |
| Cycle 14: 261130-runbooks | Cycle | Plan 4 | Ratified; sprint Active; Daily 01 and 02 exist |
| Cycle 15: 261214-runbooks | Cycle | Plan 4 | Draft; sprint Planned |
| Notes | Free doc | Free area root | Has child "Meeting 1" and an image attachment |
| Brand guide | Free doc | Free area root in `beta` | Readable by `admin1` only among `alpha` members |

| Setting | Value |
| --- | --- |
| Gate 0 owner in `alpha` | `owner1` |
| Gate 1 owner in `alpha` | `admin1` |
| Saved filter | "Ready, unassigned" |
| Import files | `outline-export.zip` (3 folders, 12 docs, 4 images, internal links); `bad-guard.zip` (one doc that breaks the guard) |
| Large files | `99mb.bin`, `101mb.bin` |

## AC-2.1 Tree and navigation

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-2.1.1 | FR-2.1.1 | `member1` opens the `alpha` wiki | The sidebar loads | It shows two roots, Chain and Free area, and each node expands and collapses | E2E |
| AC-2.1.2 | FR-2.1.2 | "Notes" is at `/pma/alpha/wiki/notes` | `member1` renames it "Team notes" | Its URL becomes `/team-notes`, and `/notes` returns 301 to it | API |
| AC-2.1.3 | FR-2.1.2 | A doc titled "Notes" exists | `member1` creates another free doc titled "Notes" | It gets a different, unique slug | API |
| AC-2.1.4 | FR-2.1.3 | `member1` opens Cycle 14's Scope doc | The page loads | The breadcrumb reads Reliability › Self-serve ops › Runbooks › Plan 4 › Cycle 14 › Scope, each a link | E2E |
| AC-2.1.5 | FR-2.1.4 | The tree is collapsed | `member1` types "scope" in the filter | Only Scope docs show, with their ancestors open | E2E |
| AC-2.1.6 | FR-2.1.5 | "Meeting 1" is under "Notes" | `member1` drags it to the Free area root | It moves, and the move is in the doc's activity | E2E |
| AC-2.1.7 | FR-2.1.5 | Cycle 14 is under Plan 4 | `member1` uses **Move to…** to put it under Reliability | It is refused with "A cycle must sit under a plan" | E2E |
| AC-2.1.8 | FR-2.1.6 | `member1` reorders two free docs | `guest1` opens the tree | `guest1` sees the new order | E2E |
| AC-2.1.9 | FR-2.1.7 | `member1` expanded Plan 4 | They reload | Plan 4 is still expanded for them, and collapsed for `admin1` | E2E |
| AC-2.1.10 | FR-2.1.8 | `member1` opened 12 docs | They open **Recent** | It lists the last 10, newest first | E2E |
| AC-2.1.11 | FR-2.1.9 | `member1` opens Runbooks | The page loads | The properties bar shows type Tactic, status Ratified, owner and last editor | E2E |

## AC-2.2 Doc types, templates, guard and ratify

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-2.2.1 | FR-2.2.1 | `member1` is on the Free area root | They create a doc | No type is asked; it is a Free doc from the free template | E2E |
| AC-2.2.2 | FR-2.2.1 | `member1` is on Self-serve ops | They create a child | It is a Tactic, filled from the tactic template | E2E |
| AC-2.2.3 | FR-2.2.2 | — | Through the API, `member1` creates a Plan under a Pillar, a Cycle under a Tactic, and a Strategy in the Free area | Each gets 422 with the rule named | API |
| AC-2.2.4 | FR-2.2.2 | — | `member1` creates a doc "Notes" under Plan 4, then under Free area | The first is refused; the second is accepted | API |
| AC-2.2.5 | FR-2.2.3, FR-2.2.6 | Plan 4's last cycle is 15 | `member1` creates a cycle under Plan 4 | It is numbered Cycle 16 and has Brief, Scope, Team, Risks, Kickoff and Review, each with its template content | E2E |
| AC-2.2.6 | FR-2.2.4 | Cycle 14 has Daily 01 and 02 | `member1` clicks **New daily** | Daily 03 is created under Cycle 14 | E2E |
| AC-2.2.7 | FR-2.2.5 | — | `member1` tries to rename, move and delete Cycle 14's Scope | All three are refused | API |
| AC-2.2.8 | FR-2.2.6 | Cycle 16 was created and deleted | `member1` creates another cycle | It is Cycle 17; 16 is not reused | API |
| AC-2.2.9 | FR-2.2.7 | `admin1` edits the Brief template | A new cycle is created | Its Brief has the new text; Cycle 14's Brief is unchanged | E2E |
| AC-2.2.10 | FR-2.2.7 | — | `member1` opens **Settings → Templates** | Editing is refused | E2E |
| AC-2.2.11 | FR-2.2.8 | The Brief template is edited | `admin1` clicks **Reset to built-in** | It matches the shipped template | E2E |
| AC-2.2.12 | FR-2.2.9 | — | `member1` creates a strategy | It starts as Draft | API |
| AC-2.2.13 | FR-2.2.10 | Cycle 15 is Draft | `owner1` (Gate 0 owner) and `member1` try to ratify it | Both are refused; `admin1` (Gate 1 owner) ratifies it | API |
| AC-2.2.14 | FR-2.2.10 | A new strategy is Draft | `admin1` and `owner1` try to ratify it | `admin1` is refused; `owner1` ratifies it | API |
| AC-2.2.15 | FR-2.2.11 | Runbooks is Ratified | `member1` fixes a typo in it through the API | It is Draft, with a banner naming `member1` | API |
| AC-2.2.16 | FR-2.2.12 | A free doc exists | `member1` changes its type to Tactic in place | It is refused because its parent is not a Strategy | API |

## AC-2.3 Editor

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-2.3.1 | FR-2.3.1, FR-2.3.2 | `member1` is in an empty free doc | They insert one of each block in FR-2.3.1 and apply each inline mark | Every block and mark shows and survives a reload | E2E |
| AC-2.3.2 | FR-2.3.3 | `member1` is in a doc | They type `/tab` and press Enter | A table is inserted; Esc on an open menu closes it with no change | E2E |
| AC-2.3.3 | FR-2.3.4 | `member1` is in a doc | They type `@` and pick `admin1`, then Runbooks, then a story | Three chips appear, each a link | E2E |
| AC-2.3.4 | FR-2.3.4 | A doc has a chip for Runbooks | Runbooks is renamed "Runbook library" | The chip shows the new title | E2E |
| AC-2.3.5 | FR-2.3.5 | `member1` is on a blank line | They type ` #  `, ` -  `, ` 1.  `, ` []  `, ` >  `, three backticks and `---` | Each becomes its block: heading, bullet, numbered, check, quote, code, divider | E2E |
| AC-2.3.6 | FR-2.3.6 | The clipboard holds Markdown with a heading, list, table and an image | `member1` pastes it | It becomes matching blocks, and the image becomes an attachment | E2E |
| AC-2.3.7 | FR-2.3.7 | `admin1` is in an `alpha` doc | They insert a Doc link to `beta`'s Brand guide | A card shows its title; `member1` sees "Restricted doc" in the same place | E2E |
| AC-2.3.8 | FR-2.3.8 | A doc has a Task list block on "Ready, unassigned" | `member1` tries to edit a row in it | The block is read-only; rows link to the stories | E2E |
| AC-2.3.9 | FR-2.3.9 | `member1` and `admin1` both typed in a doc | `member1` presses undo | Only `member1`'s last change is undone | E2E |
| AC-2.3.10 | FR-2.3.10 | A doc uses every block and mark | It is read as Markdown through the API and written back | The doc is unchanged, block for block | API |
| AC-2.3.11 | FR-2.3.11 | A doc has 4 headings | `member1` opens it | A table of contents shows beside it; a doc with 3 headings has none | E2E |
| AC-2.3.12 | FR-2.3.12 | `member1` uses only the keyboard | They insert a block, add a mention and add a link | All three work, and every menu has an accessible name | E2E |

## AC-2.4 Collaboration and comments

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-2.4.1 | FR-2.4.1 | `member1` and `admin1` have "Notes" open | Both type in the same paragraph at once | Both see the other's text within 1 second, and end with the same paragraph holding both edits | E2E |
| AC-2.4.2 | FR-2.4.2 | Both are in "Notes" | `admin1` selects a word | `member1` sees `admin1`'s named cursor and selection, and both avatars in the header | E2E |
| AC-2.4.3 | FR-2.4.3 | `member1` typed until the doc showed "Saved" | They close the tab and reopen | Every word is there | E2E |
| AC-2.4.4 | FR-2.4.4 | `member1` is editing | The network drops, they type, and it comes back | "Offline" shows while down; their edits merge and `admin1`'s edits from the same time stay | E2E |
| AC-2.4.5 | FR-2.4.5 | `member1` has "Notes" open | A token writes a paragraph to it through the API | The paragraph appears in `member1`'s editor without a reload | E2E |
| AC-2.4.6 | FR-2.4.6 | `guest1` reads "Notes" | They comment on a sentence, `member1` replies, and `guest1` resolves it | The thread shows both comments and moves to resolved | E2E |
| AC-2.4.7 | FR-2.4.7 | — | `member1` writes `@admin1` in a comment | `admin1` gets an in-app notice linking to it | E2E |
| AC-2.4.8 | FR-2.4.8 | A comment hangs on "weekly sync" | `member1` edits words around it, then deletes "weekly sync" | The comment stays on the words through the edits, then shows as "detached" | E2E |
| AC-2.4.9 | FR-2.4.9 | A doc has a resolved thread | `member1` opens the doc | The thread is hidden from the margin and listed under **Resolved** | E2E |
| AC-2.4.10 | FR-2.4.10 | — | `admin1` is mentioned, replied to and assigned | All three appear under the bell, with unread counts; no email is sent | E2E |

## AC-2.5 Versions, snapshots, archive and trash

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-2.5.1 | FR-2.5.1 | `member1` is in "Notes" | They save version "Before review" with a note | It stores the full doc, title, author and note | API |
| AC-2.5.2 | FR-2.5.2 | "Notes" has 3 versions | `guest1` opens **Versions** | They are listed newest first, and each opens read-only | E2E |
| AC-2.5.3 | FR-2.5.3 | "Notes" has 2 versions and later edits | `member1` compares version 1 with the live doc | Added and removed text are marked | E2E |
| AC-2.5.4 | FR-2.5.4 | `admin1` has "Notes" open | `member1` restores "Before review" | `admin1`'s editor shows the restored text at once, and "Before restore" is the newest version | E2E |
| AC-2.5.5 | FR-2.5.4 | — | `guest1` tries to restore a version | It is refused | API |
| AC-2.5.6 | FR-2.5.5 | Cycle 15 is Draft | `admin1` ratifies it | A version "Ratified" exists with `admin1` and the date | API |
| AC-2.5.7 | FR-2.5.6 | "Notes" changed today; "Meeting 1" did not | The daily snapshot job runs | "Notes" gets one snapshot and "Meeting 1" none; **Versions** does not list it | Ops |
| AC-2.5.8 | FR-2.5.6 | A snapshot is 31 days old | The job runs | That snapshot is erased | Ops |
| AC-2.5.9 | FR-2.5.7 | A bad paste wiped "Notes" yesterday | `admin1` opens **Snapshots**, previews and restores the day before | The doc is back, and "Before restore" is saved; `member1` sees no **Snapshots** option | E2E |
| AC-2.5.10 | FR-2.5.8 | — | `member1` archives "Notes" | It and "Meeting 1" leave the tree, are read-only, and are listed in **Archive** | E2E |
| AC-2.5.11 | FR-2.5.9 | — | `member1` deletes "Notes"; `admin1` restores it from **Trash** | "Notes" and "Meeting 1" return to their place | E2E |
| AC-2.5.12 | FR-2.5.9 | A doc is in Trash | `member1` tries to restore or empty Trash | Both are refused | API |
| AC-2.5.13 | FR-2.5.10 | "Notes" was deleted 7 days ago | The trash job runs | The doc, its versions and snapshots are erased | Ops |
| AC-2.5.14 | FR-2.5.11 | A doc links to and mentions "Notes" | "Notes" is archived, then deleted | The link and chip show "archived", then "deleted", and never break | E2E |

## AC-2.6 Cycle docs and the Task page

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-2.6.1 | FR-2.6.1 | — | `member1` creates a cycle under Plan 4 in the wiki | A Planned sprint with the same number, dates and goal appears on the Task page | E2E |
| AC-2.6.2 | FR-2.6.1 | — | `member1` clicks **New sprint** on the Task page and picks Plan 4 | A cycle doc and its sub-docs appear under Plan 4 | E2E |
| AC-2.6.3 | FR-2.6.2 | — | Through the API, `member1` creates a sprint with no cycle doc | It is refused | API |
| AC-2.6.4 | FR-2.6.3 | The Task page shows Cycle 14's sprint | `member1` moves Cycle 14's end date in the doc | The sprint's end date changes within 2 seconds, without a reload | E2E |
| AC-2.6.5 | FR-2.6.4 | — | `member1` tries to edit the sprint's dates or goal on the Task page | The fields are read-only and link to Cycle 14 | E2E |
| AC-2.6.6 | FR-2.6.5 | Cycle 14's Scope doc is open | A story in the sprint moves to Done on the board | Its row in the Scope block shows Done, with ID, title and assignee, without a reload | E2E |
| AC-2.6.7 | FR-2.6.6 | Cycle 14 has Kickoff, Daily 01, Daily 02 and Review | `member1` opens the sprint's **Report** tab | A table lists the four docs with type, date, author and link | E2E |
| AC-2.6.8 | FR-2.6.7 | Two docs mention a story | `member1` opens that story | Its **Docs** list shows both | E2E |
| AC-2.6.9 | FR-2.6.8 | Cycle 14's sprint is Active | `admin1` tries to archive or delete Cycle 14 | Both are refused | API |
| AC-2.6.10 | FR-2.6.9 | Cycle 15 is Draft | `admin1` clicks **Start** on its sprint | It is refused, naming `admin1` as Gate 1 owner; after ratifying, Start works | E2E |
| AC-2.6.11 | FR-2.6.10 | Cycle 14 is Ratified and its sprint is Active | `member1` edits Cycle 14 | It returns to Draft; the sprint stays Active with "Cycle doc changed since ratified" | E2E |
| AC-2.6.12 | FR-2.6.11 | Cycle 14's sprint has 8 Done stories and 2 open | `admin1` closes the sprint, carrying 2 over | The Review doc's summary shows done 8, carried over 2, and velocity | E2E |

## AC-2.7 Search, attachments and export

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-2.7.1 | FR-2.7.1 | "Runbooks" has "runbook" in its title; "Notes" has it in the body | `member1` searches "runbook" | Runbooks ranks first, both show a highlighted snippet, and nothing from `beta` appears | E2E |
| AC-2.7.2 | FR-2.7.2 | — | `member1` filters results by type Tactic, by author, by status Draft, then archived | Each filter narrows the list correctly | E2E |
| AC-2.7.3 | FR-2.7.3 | — | `member1` types "zebrafish" in "Notes" and waits 10 seconds | Searching "zebrafish" finds "Notes" | API |
| AC-2.7.4 | FR-2.7.5 | — | `member1` drops `101mb.bin` and an image into "Notes" | The image shows inline; the file shows as a card with name, size and download (card #221) | E2E |
| AC-2.7.5 | FR-2.7.5 | — | `member1` drops a file into "Notes" | The browser PUTs the bytes to storage with a signed URL; the app receives only the small slot and complete requests (card #221) | E2E |
| AC-2.7.6 | FR-2.7.6 | "Notes" has an image | `outsider` opens the image URL; the storage URL is tried unsigned, with a changed signature, and after its 5 minutes | The app answers 404; storage refuses all three (card #221) | API |
| AC-2.7.7 | FR-2.7.8 | "Notes" has an image | `guest1` exports it as Markdown, then PDF | The .zip holds the .md and the image; the PDF shows the image | E2E |
| AC-2.7.8 | FR-2.7.9 | "Notes" has a child | `member1` exports "Notes" with children | The .zip has a folder per doc matching the tree | E2E |
| AC-2.7.9 | FR-2.7.10 | An image was removed from every doc and version 30 days ago | The cleanup job runs | The file is erased | Ops |

## AC-2.8 API

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-2.8.1 | FR-2.8.1 | `member1` has a read-write token | They read, search, create, update, move, archive, restore and delete a free doc | Each works and matches what the UI shows | API |
| AC-2.8.2 | FR-2.8.1 | `guest1` has a token | They try to create a doc | 403 | API |
| AC-2.8.3 | FR-2.8.2 | — | `member1` reads Runbooks | The body is Markdown, with ID, slug, type, parent, status, version and update time | API |
| AC-2.8.4 | FR-2.8.3 | `admin1` is typing in "Notes" | A token updates "Notes" from an older version | Both changes are in the result; nothing is overwritten | API |
| AC-2.8.5 | FR-2.8.4 | The roxctl wiki suite is run against the new API | — | Pending: the roxctl FR doc defines this suite | API |
| AC-2.8.6 | FR-2.8.5 | — | `member1` reads Runbooks by ID, by slug, and by path Reliability/Self-serve ops/Runbooks | All three return the same doc | API |
| AC-2.8.7 | FR-2.8.6 | `admin1` has "Notes" open | A token named "ci" edits "Notes" | The editor shows the change as `member1`, and history shows "via token ci" | E2E |
| AC-2.8.8 | FR-2.8.7 | — | `/pma/api/openapi.json` is fetched | It is valid OpenAPI and lists every wiki endpoint used above | API |
| AC-2.8.9 | FR-2.8.8 | A client subscribes to wiki events | `member1` creates, edits, moves and deletes a doc | The client receives four events in order | API |

## AC-2.9 Markdown import

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-2.9.1 | FR-2.9.1 | — | `member1` imports a single `.md` file under "Notes" | One child doc is created with its content | E2E |
| AC-2.9.2 | FR-2.9.2, FR-2.9.3, FR-2.9.4 | — | `member1` imports `outline-export.zip` under Free area | 12 free docs in the same folder tree; the 4 images are attachments shown inline | E2E |
| AC-2.9.3 | FR-2.9.2 | The .zip has folder `Ops/` and file `Ops.md` | It is imported | `Ops.md` becomes the body of the `Ops` parent doc | E2E |
| AC-2.9.4 | FR-2.9.4 | A .zip of plain free docs | It is imported under Plan 4 | The guard refuses them, since only cycles may sit under a plan; under Free area the same .zip imports | E2E |
| AC-2.9.5 | FR-2.9.5 | — | `member1` uploads `outline-export.zip` | A preview lists 12 docs to create; nothing exists until they confirm | E2E |
| AC-2.9.6 | FR-2.9.5, FR-2.9.6 | — | `member1` imports `bad-guard.zip` and confirms | Nothing is written, and the refused file is named | E2E |
| AC-2.9.7 | FR-2.9.7 | `outline-export.zip` has internal links and one broken link | It is imported | Internal links open the new docs; the broken link is listed in the result | E2E |
| AC-2.9.8 | FR-2.9.8 | A file has front matter `title: Runbook A` and `type: free` | It is imported | The doc is titled "Runbook A", not its file name | E2E |
| AC-2.9.9 | FR-2.9.1 | — | `guest1` tries to import | It is refused | API |

## Non-functional checks

| AC | Covers | Given | When | Then | Level | Blocks release |
| --- | --- | --- | --- | --- | --- | --- |
| AC-2.N.1 | FR-2.7.4, all endpoints | The local stack seeded with 10,000 docs | The full CI run completes | 95th percentile time is under 2 seconds for every API endpoint and every page load | API | Yes |
| AC-2.N.2 | Scale | A 1 MB doc | 20 users edit it at once for 5 minutes | All 20 end with identical content, and each sees others' edits within 1 second | E2E | No |
| AC-2.N.3 | Durability | `member1` sees "Saved" on an edit | The server restarts | The edit is there after restart | Ops | Yes |
| AC-2.N.4 | Audit | A full run of AC-2.1 to AC-2.9 | The audit log is read | Every create, move, archive, delete, restore, version restore, template edit and import is there | API | Yes |
| AC-2.N.5 | Accessibility | The tree, editor menus and comments | An automated WCAG 2.1 AA check and a keyboard-only pass run | No serious issues; every action works by keyboard | E2E | No |

The 2-second rule replaces every narrower speed target: a request whose 95th percentile is over 2 seconds blocks release. AC-2.N.2 and AC-2.N.5 are run and reported but do not block. AC-2.8.5 stays pending until the roxctl FR doc defines its suite.

## Coverage

Every FR-2 requirement has at least one scenario.

| FR group | Requirements | Scenarios |
| --- | --- | --- |
| FR-2.1 Tree and navigation | 9 | 11 |
| FR-2.2 Doc types, templates and the guard | 12 | 16 |
| FR-2.3 Editor | 12 | 12 |
| FR-2.4 Collaboration | 10 | 10 |
| FR-2.5 Versions, archive and delete | 11 | 14 |
| FR-2.6 Cycle docs and the Task page | 11 | 12 |
| FR-2.7 Search, attachments and export | 10 | 10 |
| FR-2.8 API | 8 | 9 |
| FR-2.9 Markdown import | 8 | 9 |
| Non-functional | — | 4 |
| **Total** | **91** | **107** |
