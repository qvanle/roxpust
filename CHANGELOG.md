# Changelog

All notable changes to Roxpust are recorded here. The format follows [Keep a Changelog](https://keepachangelog.com/),
and the project follows [semantic versioning](https://semver.org/).

## [Unreleased]

## [0.1.0] - 2026-12-09

First public release.

### Added

- Wiki: a tree of docs with templates, version history, comments, mentions, trash and archive.
- Files on docs and stories, sent straight to S3-compatible storage through signed links, with no size limit set by the app.
- Full-text search over docs and stories, typo tolerant, with access checked on every hit.
- Backlog, sprint board and list, calendar, reports and burndown.
- Markdown and CSV import with a preview; Markdown, PDF and CSV export.
- Email and password accounts with invites and password resets, open or invite-only sign-up, and single sign-on
  through any OpenID Connect provider.
- A documented REST API with personal access tokens.
- Docker Compose and Helm installs. Images for amd64 and arm64, signed and with provenance.

### Changed

- The base path is a run-time setting. One image serves any path, and the default is `/`.

### Security

- Passwords are hashed with Argon2id. Session cookies are `Secure` by default.
