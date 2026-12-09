# Security policy

## Reporting a vulnerability

Please report security problems privately through GitHub's
[private vulnerability reporting](https://github.com/qvanle/roxpust/security/advisories/new), not in a public issue.

Include what you found, how to reproduce it, the version, and the impact as you see it. We will reply within a week,
agree a fix and a disclosure date with you, and credit you in the advisory unless you ask us not to.

## Supported versions

Security fixes go to the latest release. Before 1.0, that means the most recent `0.x` minor version.

## Hardening notes for operators

- Keep the management port (`ROX_MANAGEMENT_PORT`, 9090) off the public internet: it has no sign-in.
- Set `ROX_DB_PASSWORD` and `MEILI_MASTER_KEY`; the defaults in development files are public.
- Keep `ROX_E2E` unset. It lets any signed-in person move the clock and run jobs.
- Keep `ROX_COOKIE_SECURE=true` and serve Roxpust over HTTPS.
