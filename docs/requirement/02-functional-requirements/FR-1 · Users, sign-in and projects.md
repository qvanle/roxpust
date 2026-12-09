# FR-1 · Users, sign-in and projects

Dec 6, 2026 · @My

## Purpose and scope

FR-1 defines who can use rox workspace and how their work is grouped. Users sign in through any OIDC provider. Their work sits in projects, and one user can belong to many projects with a different role in each. The same build runs at a domain root or under a subpath.

FR-1 covers:

- Sign-in with SSO, accounts and profiles
- A break-glass site admin set from the environment
- Projects: keys, URLs, the project switcher, private by default
- Membership and roles, and owner rules
- Project lifecycle: archive, then delete
- Personal API tokens for roxctl and agents
- Hosting at the root or under a subpath

Wiki (FR-2), Task (FR-3), cycle docs, the roxctl contract and the Outline and Vikunja migration have their own docs. Agent and Plugin show "In development" in the first release.

Each requirement has an ID (FR-1.x.y), a priority (**Must** or **Should**) and one testable sentence. Acceptance criteria follow where the sentence alone is not enough to test. Items marked *(proposed)* came from the author, not from the interview, and need sign-off.

## Decisions

Eighteen product decisions shape FR-1. They came from two interview rounds and are settled unless reopened.

| # | Question | Decision |
| --- | --- | --- |
| D1 | Which SSO? | Any OIDC provider, configured by issuer URL, not tied to one vendor |
| D2 | How do accounts appear? | Created on first successful sign-in |
| D3 | Which project roles? | Owner, Admin, Member, Guest |
| D4 | What can a Guest do? | Read the whole project and comment; no edits |
| D5 | Who can create a project? | Any signed-in user |
| D6 | How many owners? | One or more; never zero |
| D7 | Can anyone browse projects they are not in? | No. Projects are private; only members and site admins see them |
| D8 | What identifies a project in URLs? | A short key, renamable; old URLs redirect |
| D9 | How do scripts and agents call the API? | Personal API tokens only |
| D10 | How does a project end? | Archive first, then delete |
| D11 | Who is the first site admin? | A local emergency login set in `.env` (username plus password hash), limited to site-admin actions |
| D12 | How is a subpath set? | Fixed at build time |
| D13 | What can a project Admin do? | Everything an Owner can, except delete the project or manage Owners |
| D14 | Can people be added before they ever sign in? | Yes, by email invite, valid 14 days |
| D15 | Can site admins read projects they are not in? | Yes, read-only, and each visit is audit-logged |
| D16 | Which token expiries? | 30, 90 or 365 days, or no expiry; default 90 |
| D17 | How long before a deleted project is purged? | 7 days |
| D18 | Where is it hosted? | At the deployment's `/pma` address; the old wiki is retired |

## Roles and permissions

Each membership has exactly one role per project. Site admin is a separate, site-wide flag and is not a project role.

| Action | Owner | Admin | Member | Guest | Site admin |
| --- | --- | --- | --- | --- | --- |
| See the project and read wiki and tasks | ✓ | ✓ | ✓ | ✓ | ✓ read-only, audit-logged |
| Comment | ✓ | ✓ | ✓ | ✓ | — |
| Create and edit wiki docs and tasks | ✓ | ✓ | ✓ | — | — |
| Add and remove Members and Guests | ✓ | ✓ | — | — | — |
| Add, remove or change Admins | ✓ | ✓ | — | — | — |
| Add, remove or change Owners | ✓ | — | — | — | — |
| Rename the project or change its key | ✓ | ✓ | — | — | — |
| Archive or restore the project | ✓ | ✓ | — | — | ✓ |
| Delete the project | ✓ | — | — | — | ✓ |
| List every project on the site | — | — | — | — | ✓ |
| Make a user site admin, or disable a user | — | — | — | — | ✓ |

Site admins can open any project read-only without joining it. Each visit is written to the audit log, and Owners can see those entries in **Settings → Audit**. To edit, a site admin must be added as a member like anyone else.

## FR-1.1 Sign-in with OIDC

People sign in only through one OpenID Connect provider, set in configuration. The first deployment uses Keycloak, but nothing in the product depends on Keycloak.

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-1.1.1 | Must | The provider is set by issuer URL, client ID, client secret and scopes; endpoints come from the issuer's discovery document. |
| FR-1.1.2 | Must | Sign-in uses the authorization code flow with PKCE; tokens never reach browser JavaScript. |
| FR-1.1.3 | Must | The claims for subject, email, display name and avatar can be remapped in configuration; defaults are `sub`, `email`, `name`, `picture`. |
| FR-1.1.4 | Must | A user is matched by issuer plus subject, never by email alone. |
| FR-1.1.5 | Must | Any page reached while signed out sends the user to sign in, then back to the page they asked for. |
| FR-1.1.6 | Must | Signing out ends the app session and calls the provider's end-session endpoint when it has one. |
| FR-1.1.7 | Should | An optional allow-list of email domains or a required group claim can block sign-in; a blocked user sees why. |
| FR-1.1.8 | Should | A provider outage shows an error page with a retry link, not a stack trace. |

Acceptance:

- Switching the issuer from Keycloak to another OIDC provider needs configuration changes only, no code or build.
- A user whose email changes at the provider keeps the same account and memberships.
- Opening `/<key>/wiki/some-doc` while signed out lands on that doc after sign-in.

## FR-1.2 User accounts and profile

An account is created the first time someone signs in successfully. A new account belongs to no projects. It sees an empty state with **New project** and a note to ask an owner for an invite.

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-1.2.1 | Must | The first successful sign-in creates an account from the mapped claims; no admin step is needed. |
| FR-1.2.2 | Must | Display name, email and avatar refresh from the claims at every sign-in. |
| FR-1.2.3 | Must | Each account has a unique handle used for `@` mentions, made from the email's local part and given a number suffix if it is taken. |
| FR-1.2.4 | Should | A user can change their handle, theme (light or dark) and time zone in **Profile**; name and email stay read-only there. |
| FR-1.2.5 | Must | A site admin can disable an account; a disabled user cannot sign in and their API tokens stop working at once. |
| FR-1.2.6 | Must | A disabled user's content and history stay, shown under their name with a "deactivated" mark. |
| FR-1.2.7 | Must | An owner or admin can add an existing account to a project by handle or email. |
| FR-1.2.8 | Should | Adding an email with no account yet creates a pending invite; it becomes a membership when that email first signs in, and lapses after 14 days. |

Acceptance:

- A brand-new user signs in and sees the empty state, with no projects listed.
- After a site admin disables a user, that user's next request, by browser or token, gets 401.

## FR-1.3 Site admin bootstrap

The first site admin comes from credentials in the server's `.env` file. That admin can sign in even when the OIDC provider is down, and can make OIDC users site admins.

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-1.3.1 | Must | `ROX_BOOTSTRAP_ADMIN_USER` and `ROX_BOOTSTRAP_ADMIN_PASSWORD_HASH` (bcrypt or argon2) set a local admin; a plain-text password variable is refused at startup. |
| FR-1.3.2 | Must | The bootstrap admin signs in at `<base>/admin/login` with username and password, not through OIDC. |
| FR-1.3.3 | Must | The bootstrap admin can only do site-admin actions; they cannot own projects or appear in member lists. |
| FR-1.3.4 | Must | Removing the variables and restarting disables the bootstrap admin login. |
| FR-1.3.5 | Must | Every bootstrap admin sign-in and action is written to the audit log with source IP. |
| FR-1.3.6 | Should | Five failed bootstrap logins in 15 minutes lock that login for 15 minutes *(proposed)*. |

Acceptance:

- On a fresh install with OIDC configured but no users, the bootstrap admin signs in and makes the first OIDC user a site admin.
- With the variables removed, `/admin/login` returns 404.

## FR-1.4 Projects

A project holds one wiki, one task board and its members. Each project is reached at `<base>/<key>/<tab>`, for example `/pma/aos/wiki`. Any signed-in user can create one.

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-1.4.1 | Must | Any signed-in user can create a project with a name and a key; the creator becomes its only Owner. |
| FR-1.4.2 | Must | A key is 2–32 characters of lowercase letters, digits and hyphens, starting with a letter, unique on the site. |
| FR-1.4.3 | Must | Keys that clash with app routes are refused: `admin`, `api`, `auth`, `login`, `logout`, `assets`, `static`, `health`, `settings`, `new`, `_`. |
| FR-1.4.4 | Must | URLs follow `<base>/<key>/{wiki,task,agent,plugin,settings}/…`; `<base>/<key>` opens the user's last tab in that project, or Wiki. |
| FR-1.4.5 | Must | Renaming a key keeps every old key; requests to an old key get a 301 to the same path under the new key. |
| FR-1.4.6 | Must | An old key cannot be taken by another project for 90 days *(proposed)*. |
| FR-1.4.7 | Must | A project is visible only to its members and to site admins; to anyone else its URLs return 404, not 403, so its existence does not leak. |
| FR-1.4.8 | Must | The project switcher lists only the user's projects, with name, key and role, sorted by last visited. |
| FR-1.4.9 | Must | `<base>/` opens the last project the user visited, or the project list when there is none. |
| FR-1.4.10 | Should | The switcher has a type-to-filter box and shows archived projects in a separate, collapsed group. |
| FR-1.4.11 | Must | The Agent tab shows "In development" with no actions in this release. There is no Plugin tab. |

Acceptance:

- Rename `aos` to `core`: `/aos/wiki/x` returns 301 to `/core/wiki/x`.
- A non-member opening `/core/wiki` gets the same 404 page as for a key that never existed.

## FR-1.5 Membership and owner rules

A user can belong to any number of projects, with one role in each. Every project always has at least one Owner.

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-1.5.1 | Must | A user has at most one membership per project, with one role: Owner, Admin, Member or Guest. |
| FR-1.5.2 | Must | Owners and Admins add and remove members and change roles, within the matrix in Roles and permissions. |
| FR-1.5.3 | Must | Any change that would leave a project with zero Owners is refused with a message naming the rule. |
| FR-1.5.4 | Must | Any member can leave a project from **Settings → Members**; the last Owner must first make someone else Owner. |
| FR-1.5.5 | Must | Role changes take effect on the user's next request, including requests made with API tokens. |
| FR-1.5.6 | Must | Removing a member keeps their content and history; their API tokens lose access to that project. |
| FR-1.5.7 | Must | **Settings → Members** lists each member's name, handle, role, date added and who added them. |
| FR-1.5.8 | Must | Adding, removing and role changes are written to the project's audit log. |

Acceptance:

- In a project with one Owner, demoting or removing that Owner fails, and the Owner stays.
- A Member demoted to Guest gets 403 on the next edit, from the browser and from roxctl.

## FR-1.6 Project lifecycle

A project must be archived before it can be deleted, and deletion waits 7 days before data is erased. Owners, Admins and site admins archive and restore; only Owners and site admins delete.

&#91;embedded content: project lifecycle · 4 states\]

Only the last step cannot be undone; every earlier state can step back.

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-1.6.1 | Must | An Owner or Admin can archive an active project; an archived project is read-only for every role, and roxctl writes get 409. |
| FR-1.6.2 | Must | An Owner or Admin can restore an archived project to active with all content, members and keys intact. |
| FR-1.6.3 | Must | Only an archived project can be deleted; the Owner must type the project key to confirm. |
| FR-1.6.4 | Must | A project pending deletion is hidden from members and the switcher, and its URLs return 404 to everyone except Owners and site admins. |
| FR-1.6.5 | Must | An Owner or site admin can cancel deletion within 7 days; the project returns to archived. |
| FR-1.6.6 | Must | After 7 days a job erases the project's docs, tasks, attachments, memberships and tokens' access to it; the audit entry stays. |
| FR-1.6.7 | Must | The project's keys stay reserved for 90 days after the purge *(proposed)*. |
| FR-1.6.8 | Should | All Owners get an in-app notice when a project is archived, set for deletion, or 1 day before it is purged. |

Acceptance:

- Trying to delete an active project fails with "Archive the project first".
- Typing the wrong key leaves the project archived.

## FR-1.7 Personal API tokens

Scripts, roxctl and agents call the API with a personal token that acts as the user who made it. There are no service accounts or project-level tokens.

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-1.7.1 | Must | A user creates tokens in **Profile → API tokens** with a name, an expiry and a scope. |
| FR-1.7.2 | Must | Scope is all of the user's projects or a chosen list, plus read-only or read-write. |
| FR-1.7.3 | Must | A token never has more access than its creator has now; when the creator loses a role, the token loses it too. |
| FR-1.7.4 | Must | The token is shown once at creation; only a hash is stored, plus a visible prefix such as `rox_ab12…`. |
| FR-1.7.5 | Must | Expiry is 30, 90 or 365 days, or none; the default is 90, and tokens with no expiry are flagged in the token list. |
| FR-1.7.6 | Must | The user can revoke a token at any time; it fails on the next request. |
| FR-1.7.7 | Must | The token list shows name, prefix, scope, created, expires and last used. |
| FR-1.7.8 | Must | Requests use `Authorization: Bearer <token>`; actions are recorded as the user, marked "via token \<name>". |
| FR-1.7.9 | Must | Tokens cannot create tokens, change membership roles or perform site-admin actions *(proposed)*. |
| FR-1.7.10 | Should | A token that is 7 days from expiry shows a warning in the profile. |

Acceptance:

- `roxctl workspace wiki list` with a read-only token on `aos` works, and a write to `aos` with that token gets 403.
- After the creator is removed from `aos`, the same token gets 404 on `aos`.

## FR-1.8 Hosting at the root or under a subpath

One codebase serves either at a domain root or under a path prefix. The prefix, called `<base>`, is fixed when the image is built, and the server checks at startup that its configuration matches.

| Deployment | Public URL | `<base>` |
| --- | --- | --- |
| Production | the deployment's `/pma` address | `/pma` |
| Local development | http://localhost:8080 | `/` |

The old wiki is retired. Redirects from old Outline links belong to the migration doc.

| ID | Priority | Requirement |
| --- | --- | --- |
| FR-1.8.1 | Must | `ROX_BASE_PATH` is set at build time (Vite `base`) and baked into the frontend; changing it needs a new build. |
| FR-1.8.2 | Must | The backend serves the UI under `<base>/`, the API under `<base>/api/`, and assets under `<base>/assets/`. |
| FR-1.8.3 | Must | At startup the backend reads the base path the frontend was built with and refuses to start if its own setting differs. |
| FR-1.8.4 | Must | OIDC redirect and post-logout URIs are built from the public origin plus `<base>`. |
| FR-1.8.5 | Must | Session cookies have `Path=<base>`, so two deployments on one host never share sessions. |
| FR-1.8.6 | Must | Every link, redirect, `Location` header, email link and API URL the server returns includes `<base>`. |
| FR-1.8.7 | Must | The server honours `X-Forwarded-Proto` and `X-Forwarded-Host` from trusted proxies only. |
| FR-1.8.8 | Must | A request outside `<base>` is not answered by the app; the proxy owns those paths. |
| FR-1.8.9 | Should | Deep links and reloads on any client route under `<base>` return the app, not a 404. |

Acceptance:

- The same end-to-end suite passes against a root build and against a `/pma` build behind the ingress.
- The session cookie set under `/pma` is not sent to other paths on the same host.

## Out of scope

- More than one OIDC provider at once, and local passwords for anyone but the bootstrap admin
- Public or link-shared projects, and site-wide project discovery
- Teams or groups as members; roles come from project membership only
- Syncing roles from provider groups (SCIM, group claims to roles)
- Service accounts and project-level tokens
- Changing the base path without a rebuild
- Billing, quotas and per-project storage limits

## Non-functional notes

- **Sessions:** server-side, cookie `HttpOnly`, `Secure`, `SameSite=Lax`; 12-hour idle and 7-day absolute timeout *(proposed)*.
- **CSRF:** state-changing browser requests need a CSRF token; Bearer-token requests do not.
- **Audit log:** sign-in, sign-out, failed sign-in, membership and role changes, key renames, archive, restore, delete and token create or revoke. Kept 1 year *(proposed)*.
- **Secrets:** OIDC client secret and bootstrap hash come from environment or a SealedSecret, never from the repo.
- **Performance:** the project switcher loads in under 300 ms for a user with 200 projects *(proposed)*.

## Open questions

None. All review questions were answered on 6 Dec 2026 and are recorded as D11 and D13–D18 in Decisions.
