# P0 spike: Java and Rust side by side (pma #179)

> **Superseded in part (8 Dec 2026).** roxpust will not run beside Java. Only the findings on UTC sessions and one owner per job still apply. See `docs/decisions/261208-rust-only.md`.

8 Dec 2026. axum 0.8 and sqlx 0.8 beside roxpro's local stack, behind Traefik 3.3. Run: `./run.sh` (needs Docker;
resets the local test data). `./run.sh down` removes the stack.

## Answer

**Yes, they can run side by side on one Postgres**, with sign-in staying on Java until #182. Three things need
action before Rust takes over more than reads (see "To act on").

**Accepted by the user, 8 Dec 2026**, with two gaps carried forward: the #182 spec must test Rust-to-Java sign-in and
the 7-day limit (rest of R1), and the #184 spec must give each job one owner, with a per-job switch in Java (R3).

## Results

| Requirement | Result |
| --- | --- |
| R1 one session, one CSRF token | Pass, Java to Rust. Same `/me` body, including null fields. The token works on both. Sign-out, disabled user and the idle limit act on both |
| R2 Traefik routes by path | Pass. `/pma/api/v1/me` goes to Rust, everything else to Java |
| R3 jobs and offsets | Pass for locks and offset rows, with a limit (below) |
| R4 one migrator | Pass. Java's Flyway only; Rust refuses to start on any other schema version |

**Not shown:** "the other way" in R1. Rust creates no sessions, so a Rust sign-in cannot be tested until #182.
The 7-day cap is implemented from the same stored value as Java's but was not exercised.

## How the session is shared

- Cookie `ROXSESSION` is the base64 of `spring_session.session_id`. `principal_name` is the user id.
- CSRF is `base64url(SHA-256("roxpro-csrf-v1:" + sessionId))`.
- **One change from the plan:** the plan said Rust would not read Java's serialized attributes. It reads two,
  `rox.started` and `rox.lastSeen`, and writes `rox.lastSeen`. Each is a serialized `java.lang.Long`: a fixed header
  and eight bytes. Without this, a user whose requests all reach Rust for 12 hours is signed out by Java.
  #182 should replace these attributes with plain columns once Java no longer signs people in.

## To act on

1. **A shared lock does not stop a job running twice.** It only stops two runs at the same time; roxpro's locks are
   released when the job ends. If Java and Rust both schedule a job, it runs on each. Give every job one owner.
   Java has only an all-or-nothing switch (`roxpro.jobs.enabled`), so it needs a per-job switch before Rust takes
   over its first job.
2. **Database sessions must be in UTC.** roxpro's lock SQL writes `timezone('utc', now())` into a `timestamptz`.
   From a +07 session, a 5-minute lock reads as expired 6h55m ago. The local stack is UTC; check production.
3. **Java does not hear about Rust writes.** It caches account state for 3 seconds (`AccountCache`). That is
   harmless for the theme, but check it, and the `events`, `pg_notify` and audit writes, for each route moved.

Also: every new roxpro migration now stops Rust from starting until Rust's schema number is raised. Deploy Rust's
change first or together, or relax the check to a range.

## Not covered

API tokens (Argon2) and the bootstrap admin; routes other than `/me`; Java's error format (Rust answers only
`{"code": ...}`); load and performance; production proxy settings (`ROX_TRUSTED_PROXIES`, TLS).
