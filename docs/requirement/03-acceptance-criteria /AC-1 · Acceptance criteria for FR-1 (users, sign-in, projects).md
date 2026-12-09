# AC-1 · Acceptance criteria for FR-1 (users, sign-in, projects)

Dec 6, 2026 · @My

## How to read and run

FR-1 is accepted when every scenario for a **Must** requirement passes on a local `/pma` build. Each scenario names the FR-1 requirement it proves, and every requirement has at least one scenario.

- **Format:** Given (starting state), When (one action), Then (what must be true). Fixtures are named in the next section.
- **AC IDs:** `AC-1.x.n`, grouped like FR-1. The Covers column names the requirement IDs.
- **Level:** **E2E** runs in a browser against the deployed app. **API** calls the HTTP API with a token or session. **Ops** needs a config change or restart.
- **Pass rule:** every Then line holds and nothing else changes. A failing scenario for a Must requirement blocks release; one for a Should requirement is logged as a known issue with an owner.
- **Environments:** no staging. Every run uses a local stack (app, Postgres, object storage and a test OIDC server) built with `ROX_BASE_PATH=/pma`, on the CI runner or a developer machine, reseeded per run; all scenarios run in CI on each merge to main. AC-1.8 also runs against a root build.
- **Evidence:** each run stores the test report and, for E2E, a screenshot of the final Then.

## Test fixtures

Every scenario starts from this seed unless its Given says otherwise. The seed is reloaded before each run. All accounts live in a test OIDC realm, and none are real people.

| Fixture | Kind | Role in `alpha` | Role in `beta` | Notes |
| --- | --- | --- | --- | --- |
| `owner1` | OIDC user | Owner | — | The only Owner of `alpha` |
| `admin1` | OIDC user | Admin | Owner |  |
| `member1` | OIDC user | Member | — |  |
| `guest1` | OIDC user | Guest | — |  |
| `outsider` | OIDC user | — | — | Signed in before, no projects |
| `siteadmin` | OIDC user | — | — | Site admin flag set |
| `newcomer` | OIDC user | — | — | Has never signed in |
| `root` | Bootstrap admin | — | — | From `.env`; password hash only |
| `alpha` | Project |  |  | Key `alpha`, active, has wiki docs and stories |
| `beta` | Project |  |  | Key `beta`, active, Owner `admin1` |
| `gamma` | Project |  |  | Key `gamma`, archived, Owner `owner1` |

## AC-1.1 Sign-in with OIDC

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-1.1.1 | FR-1.1.1 | The app is configured with only an issuer URL, client ID, secret and scopes | It starts | It reads the endpoints from the issuer's discovery document, and sign-in works | Ops |
| AC-1.1.2 | FR-1.1.1 | A running app on the test realm | The issuer is switched to a second OIDC provider in config and the app restarts | `member1` from the second provider signs in; no code or image changed | Ops |
| AC-1.1.3 | FR-1.1.2 | `member1` is signed out | They sign in | The flow uses authorization code with PKCE, and no access or ID token is readable from page JavaScript or local storage | E2E |
| AC-1.1.4 | FR-1.1.3 | Config maps display name to the claim `preferred_username` | `member1` signs in | Their profile name equals that claim, not `name` | E2E |
| AC-1.1.5 | FR-1.1.4 | `member1` exists | Their email changes at the provider and they sign in | They land in the same account, with the same projects and roles | E2E |
| AC-1.1.6 | FR-1.1.4 | `member1` exists | A different subject with `member1`'s email signs in | A new, separate account is created; it has no projects | E2E |
| AC-1.1.7 | FR-1.1.5 | `member1` is signed out | They open `/pma/alpha/wiki/<doc>` | After sign-in they land on that doc | E2E |
| AC-1.1.8 | FR-1.1.6 | `member1` is signed in | They sign out | The app session ends, the provider's end-session endpoint is called, and the back button shows the sign-in page | E2E |
| AC-1.1.9 | FR-1.1.7 | An allow-list of `example.test` is set | A user with `@other.test` signs in | Sign-in is refused with a page saying their domain is not allowed | E2E |
| AC-1.1.10 | FR-1.1.8 | The provider is unreachable | `member1` tries to sign in | An error page with a retry link shows; no stack trace | E2E |

## AC-1.2 Accounts, profile and invites

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-1.2.1 | FR-1.2.1 | `newcomer` has never signed in | They sign in | An account exists with name, email and avatar from the claims, and they see the empty state with **New project** | E2E |
| AC-1.2.2 | FR-1.2.2 | `member1` signed in before | Their name changes at the provider and they sign in again | The new name shows in the top bar and member lists | E2E |
| AC-1.2.3 | FR-1.2.3 | An account with handle `sam` exists | `newcomer` with email `sam@…` signs in | `newcomer` gets the handle `sam2` | API |
| AC-1.2.4 | FR-1.2.4 | `member1` is signed in | They change handle, theme and time zone in **Profile** | All three save; name and email fields are read-only | E2E |
| AC-1.2.5 | FR-1.2.5 | `member1` has a valid token and an open session | `siteadmin` disables `member1` | Their next browser request and next token call both get 401 | API |
| AC-1.2.6 | FR-1.2.6 | `member1` wrote docs and comments in `alpha` | `siteadmin` disables them | Their content stays, shown under their name with "deactivated" | E2E |
| AC-1.2.7 | FR-1.2.7 | `admin1` is in `alpha` | They add `outsider` by handle as Member | `outsider` sees `alpha` in their switcher | E2E |
| AC-1.2.8 | FR-1.2.8 | `admin1` invites `newcomer@example.test` to `alpha` as Member | `newcomer` signs in for the first time within 14 days | `newcomer` is a Member of `alpha` | E2E |
| AC-1.2.9 | FR-1.2.8 | An invite to `alpha` is 15 days old | Its email signs in | No membership is created, and the invite shows as "Expired" in **Settings → Members** | API |

## AC-1.3 Bootstrap site admin

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-1.3.1 | FR-1.3.1 | `.env` sets `ROX_BOOTSTRAP_ADMIN_USER` and a bcrypt `ROX_BOOTSTRAP_ADMIN_PASSWORD_HASH` | The app starts | It starts, and `root` can sign in | Ops |
| AC-1.3.2 | FR-1.3.1 | `.env` holds a plain-text password variable instead of a hash | The app starts | Startup fails with a message naming the variable | Ops |
| AC-1.3.3 | FR-1.3.2 | The OIDC provider is down | `root` signs in at `/pma/admin/login` | Sign-in succeeds with username and password | E2E |
| AC-1.3.4 | FR-1.3.2, FR-1.3.3 | A fresh install with no users | `root` signs in and makes `siteadmin` a site admin | `siteadmin` has the flag at their next sign-in | E2E |
| AC-1.3.5 | FR-1.3.3 | `root` is signed in | They try to create a project or join `alpha` | Both are refused, and `root` appears in no member list | API |
| AC-1.3.6 | FR-1.3.4 | `root` can sign in | The variables are removed and the app restarts | `/pma/admin/login` returns 404 | Ops |
| AC-1.3.7 | FR-1.3.5 | `root` is signed in | They disable `member1` | The audit log has the sign-in and the action, each with source IP | API |
| AC-1.3.8 | FR-1.3.6 | No lockout active | 5 wrong passwords for `root` within 15 minutes | The 6th attempt, even with the right password, is refused for 15 minutes | API |

## AC-1.4 Projects, keys and URLs

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-1.4.1 | FR-1.4.1 | `outsider` is signed in | They create project "Delta" with key `delta` | `delta` exists, and `outsider` is its only Owner | E2E |
| AC-1.4.2 | FR-1.4.2 | `member1` is creating a project | They try keys `a`, `1abc`, `Abc`, `a_b`, a 33-character key, and `alpha` | Each is refused with the rule it breaks; `ab-1` is accepted | API |
| AC-1.4.3 | FR-1.4.3 | `member1` is creating a project | They try `admin`, `api`, `login`, `assets` and `_` | Each is refused as a reserved key | API |
| AC-1.4.4 | FR-1.4.4 | `member1` last used the Task tab in `alpha` | They open `/pma/alpha` | The Task tab opens; for a first visit, Wiki opens | E2E |
| AC-1.4.5 | FR-1.4.5 | `alpha` has a doc at `/pma/alpha/wiki/x` | `owner1` renames the key to `core` | `/pma/alpha/wiki/x` returns 301 to `/pma/core/wiki/x` | API |
| AC-1.4.6 | FR-1.4.6 | `alpha` was renamed to `core` today | `outsider` creates a project with key `alpha` | It is refused as a recently used key | API |
| AC-1.4.7 | FR-1.4.7 | `outsider` is not in `alpha` | They open `/pma/alpha/wiki` and `/pma/nosuchkey/wiki` | Both return the same 404 page | E2E |
| AC-1.4.8 | FR-1.4.7 | `siteadmin` is not in `alpha` | They open `/pma/alpha/wiki` | The wiki shows read-only, and the visit is in the audit log | E2E |
| AC-1.4.9 | FR-1.4.8 | `admin1` visited `beta`, then `alpha` | They open the project switcher | It lists `alpha` then `beta`, each with key and role, and no other projects | E2E |
| AC-1.4.10 | FR-1.4.9 | `member1` last visited `alpha` | They open `/pma/` | `alpha` opens; for `outsider`, the empty project list opens | E2E |
| AC-1.4.11 | FR-1.4.10 | `owner1` is in `alpha` and the archived `gamma` | They type "gam" in the switcher | Only `gamma` shows, inside the collapsed Archived group | E2E |
| AC-1.4.12 | FR-1.4.11 | `member1` is in `alpha` | They open the Agent tab; the tab bar has no Plugin tab | Agent shows "In development" and no actions; no Plugin tab | E2E |

## AC-1.5 Membership and roles

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-1.5.1 | FR-1.5.1 | `member1` is a Member of `alpha` | `admin1` adds `member1` to `alpha` again as Guest | It is refused; `member1` keeps one membership, as Member | API |
| AC-1.5.2 | FR-1.5.3 | `owner1` is the only Owner of `alpha` | `owner1` demotes themselves to Admin | It is refused with "A project needs at least one Owner" | API |
| AC-1.5.3 | FR-1.5.3 | `owner1` is the only Owner | `siteadmin` removes `owner1` from `alpha` | It is refused with the same message | API |
| AC-1.5.4 | FR-1.5.4 | `member1` is in `alpha` | They leave from **Settings → Members** | `alpha` leaves their switcher; their content stays | E2E |
| AC-1.5.5 | FR-1.5.4 | `owner1` made `admin1` an Owner too | `owner1` leaves `alpha` | It succeeds, and `admin1` is the only Owner | E2E |
| AC-1.5.6 | FR-1.5.5 | `member1` has a read-write token for `alpha` | `admin1` demotes `member1` to Guest | Their next edit, by browser or token, gets 403 | API |
| AC-1.5.7 | FR-1.5.6 | `member1` has a token and content in `alpha` | `admin1` removes `member1` | Their content stays; their token gets 404 on `alpha` | API |
| AC-1.5.8 | FR-1.5.7 | `alpha` has 4 members | `guest1` opens **Settings → Members** | Each row shows name, handle, role, date added and who added them | E2E |
| AC-1.5.9 | FR-1.5.8 | — | `admin1` adds, re-roles and removes `outsider` in `alpha` | The audit log holds three entries with actor, target, old and new role | API |

### Role matrix checks

Each row runs the action once as every fixture. Allowed fixtures succeed; every other fixture gets 403, or 404 if they are not a member.

| AC | Action in `alpha` | Allowed | Refused | Level |
| --- | --- | --- | --- | --- |
| AC-1.5.10 | Read wiki and tasks | `owner1`, `admin1`, `member1`, `guest1`, `siteadmin` (read-only) | `outsider` | API |
| AC-1.5.11 | Comment | `owner1`, `admin1`, `member1`, `guest1` | `siteadmin`, `outsider` | API |
| AC-1.5.12 | Create or edit a doc or story | `owner1`, `admin1`, `member1` | `guest1`, `siteadmin`, `outsider` | API |
| AC-1.5.13 | Add or remove a Member or Guest | `owner1`, `admin1` | `member1`, `guest1`, `siteadmin`, `outsider` | API |
| AC-1.5.14 | Add, remove or re-role an Admin | `owner1`, `admin1` | `member1`, `guest1`, `siteadmin`, `outsider` | API |
| AC-1.5.15 | Add, remove or re-role an Owner | `owner1` | `admin1`, `member1`, `guest1`, `siteadmin`, `outsider` | API |
| AC-1.5.16 | Rename the project or change its key | `owner1`, `admin1` | `member1`, `guest1`, `siteadmin`, `outsider` | API |
| AC-1.5.17 | Archive or restore | `owner1`, `admin1`, `siteadmin` | `member1`, `guest1`, `outsider` | API |
| AC-1.5.18 | Delete (when archived) | `owner1`, `siteadmin` | `admin1`, `member1`, `guest1`, `outsider` | API |
| AC-1.5.19 | List every project on the site | `siteadmin` | everyone else | API |
| AC-1.5.20 | Make a site admin or disable a user | `siteadmin`, `root` | everyone else | API |

## AC-1.6 Project lifecycle

Scenarios that wait 7 days run with the test clock moved forward.

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-1.6.1 | FR-1.6.1 | `alpha` is active | `admin1` archives it | Every role can read but not edit; a token write gets 409 | API |
| AC-1.6.2 | FR-1.6.2 | `gamma` is archived | `owner1` restores it | It is active with all content, members and keys unchanged | E2E |
| AC-1.6.3 | FR-1.6.3 | `alpha` is active | `owner1` tries to delete it | It is refused with "Archive the project first" | API |
| AC-1.6.4 | FR-1.6.3 | `gamma` is archived | `owner1` deletes it and types `gama` | Nothing changes; `gamma` stays archived | E2E |
| AC-1.6.5 | FR-1.6.3, FR-1.6.4 | `gamma` is archived | `owner1` deletes it and types `gamma` | It is pending deletion, gone from members' switchers, and returns 404 to all but Owners and site admins | E2E |
| AC-1.6.6 | FR-1.6.5 | `gamma` has been pending deletion for 6 days | `siteadmin` cancels the deletion | `gamma` is archived again with everything intact | API |
| AC-1.6.7 | FR-1.6.6 | `gamma` has been pending deletion for 7 days | The purge job runs | Its docs, stories, attachments and memberships are gone; tokens get 404; the audit entry remains | Ops |
| AC-1.6.8 | FR-1.6.7 | `gamma` was purged 30 days ago | `outsider` creates a project with key `gamma` | It is refused until 90 days after the purge | API |
| AC-1.6.9 | FR-1.6.8 | `gamma` has `owner1` and `admin1` as Owners | It is archived, set for deletion, and reaches day 6 | Both Owners get an in-app notice each time | E2E |

## AC-1.7 Personal API tokens

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-1.7.1 | FR-1.7.1, FR-1.7.4 | `member1` is signed in | They create token "ci" in **Profile → API tokens** | The full token shows once; after closing, only the `rox_` prefix is visible, and the database holds only a hash | E2E |
| AC-1.7.2 | FR-1.7.2 | `admin1` makes a read-only token scoped to `beta` | They read and write `alpha` and `beta` with it | Reading `beta` works; writing `beta` gets 403; anything on `alpha` gets 404 | API |
| AC-1.7.3 | FR-1.7.3 | `member1` has a read-write token for `alpha` | `admin1` demotes `member1` to Guest | The token's next write gets 403 | API |
| AC-1.7.4 | FR-1.7.5 | `member1` creates a token | They open the expiry choice | Options are 30, 90, 365 days and none; 90 is preselected | E2E |
| AC-1.7.5 | FR-1.7.5 | `member1` has a token with no expiry | They open the token list | That token is flagged as having no expiry | E2E |
| AC-1.7.6 | FR-1.7.5 | A 30-day token was created 31 days ago | It calls the API | 401 with "token expired" | API |
| AC-1.7.7 | FR-1.7.6 | `member1` has token "ci" | They revoke it | Its next call gets 401 | API |
| AC-1.7.8 | FR-1.7.7 | `member1` used token "ci" once | They open the token list | It shows name, prefix, scope, created, expires and last used | E2E |
| AC-1.7.9 | FR-1.7.8 | `member1` has token "ci" | They edit a doc in `alpha` with it | The doc's history shows `member1` "via token ci" | API |
| AC-1.7.10 | FR-1.7.9 | `owner1` has a read-write token | It tries to create a token, change a role, or disable a user | All three get 403 | API |
| AC-1.7.11 | FR-1.7.10 | `member1`'s token expires in 6 days | They open **Profile** | A warning names the token and its expiry date | E2E |

## AC-1.8 Subpath hosting

Run every E2E scenario in this doc twice: once on the `/pma` build behind the ingress, and once on a root build at `localhost:8080`. The rows below add the checks that only hosting can break.

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-1.8.1 | FR-1.8.1 | An image built with `ROX_BASE_PATH=/pma` | Its HTML is loaded | Every script, style and asset URL starts with `/pma/` | E2E |
| AC-1.8.2 | FR-1.8.2 | The `/pma` build is running | `/pma/`, `/pma/api/health` and `/pma/assets/<file>` are requested | UI, API and asset each answer 200 | API |
| AC-1.8.3 | FR-1.8.3 | An image built for `/pma` | It starts with the server set to `/` | Startup fails with a message naming both paths | Ops |
| AC-1.8.4 | FR-1.8.4 | The `/pma` build | `member1` signs in | The redirect URI sent to the provider is `https://<host>/pma/…`, and sign-out returns to `/pma/` | E2E |
| AC-1.8.5 | FR-1.8.5 | `member1` is signed in on `/pma` | The browser's cookies are read | The session cookie has `Path=/pma`, `HttpOnly`, `Secure` and `SameSite=Lax`, and is not sent to `/` | E2E |
| AC-1.8.6 | FR-1.8.6 | The `/pma` build | Key rename redirect, sign-in redirect and an API response with links are captured | Every `Location` header and returned URL includes `/pma` | API |
| AC-1.8.7 | FR-1.8.7 | The app trusts only the ingress | A request from outside sets `X-Forwarded-Host: evil.test` | Returned URLs keep the real host | API |
| AC-1.8.8 | FR-1.8.8 | The `/pma` build | `/api/health` and `/` (no prefix) are requested | The app does not answer them | API |
| AC-1.8.9 | FR-1.8.9 | `member1` is on `/pma/alpha/wiki/x` | They reload the page | The doc shows, not a 404 | E2E |

## Non-functional checks

| AC | Covers | Given | When | Then | Level |
| --- | --- | --- | --- | --- | --- |
| AC-1.N.1 | Sessions | `member1` is signed in | They are idle for 12 hours, or 7 days pass while active | Their next request goes to sign-in | E2E |
| AC-1.N.2 | CSRF | `member1` has a browser session | A form on another origin posts to `/pma/api/…` | 403; with a Bearer token instead, no CSRF token is needed | API |
| AC-1.N.3 | Audit | A full run of AC-1.2 to AC-1.7 | The audit log is read | Every action FR-1 names (sign-in, sign-out, failed sign-in, role changes, key renames, lifecycle, tokens) is there | API |
| AC-1.N.4 | Secrets | The deployed manifests and repo | They are searched for the OIDC secret and bootstrap hash | Neither appears in plain text; both come from a SealedSecret | Ops |
| AC-1.N.5 | Performance | A user in 200 projects | They open the switcher 20 times | 95th percentile load is under 2 seconds, the same rule as every request | E2E |

AC-1.N.1 tests session timeouts that FR-1 still marks *(proposed)*; confirm them in FR-1 before they block release. AC-1.N.5 follows the release-wide rule: any request with a 95th percentile over 2 seconds blocks release.

## Coverage

Every FR-1 requirement has at least one scenario.

| FR group | Requirements | Scenarios |
| --- | --- | --- |
| FR-1.1 Sign-in with OIDC | 8 | 10 |
| FR-1.2 Accounts and profile | 8 | 9 |
| FR-1.3 Bootstrap site admin | 6 | 8 |
| FR-1.4 Projects | 11 | 12 |
| FR-1.5 Membership and roles | 8 | 20 |
| FR-1.6 Project lifecycle | 8 | 9 |
| FR-1.7 Personal API tokens | 10 | 11 |
| FR-1.8 Subpath hosting | 9 | 9 |
| Non-functional | — | 5 |
| **Total** | **68** | **93** |
