# Contributing to Roxpust

Thanks for helping. Roxpust is small on purpose, and changes that keep it that way are the easiest to merge.

## Before you start

- For a bug, open an issue with the version, how you installed it, and the steps to see it.
- For a feature, open an issue first so we can agree on the shape before you write code.
- Security problems go to [SECURITY.md](SECURITY.md), not to issues.

## Set up

```bash
make up      # the development stack (needs Docker)
make seed    # its test data
```

Rust is pinned in `rust-toolchain.toml`, and Node 22 is needed for the frontend and the browser tests.

## Before you open a pull request

```bash
make lint    # rustfmt and clippy; warnings are errors
make test    # unit tests
make it      # database and integration tests against the stack
npm --workspace frontend run lint test build
make e2e     # browser tests, when you touch the interface or the API
```

Add a test for any behaviour you change. A new setting goes in [docs/configuration.md](docs/configuration.md), and an
API change goes in `api/openapi.yaml` first: the Rust and TypeScript types are generated from it.

## Commits and pull requests

- Write commit messages in the imperative, with a type when it fits: `fix:`, `feat:`, `docs:`, `ci:`, `chore:`.
- Keep a pull request to one change. Describe what changed and why, and link the issue.
- Update `CHANGELOG.md` under `Unreleased` for anything a user would notice.

## Code of conduct

Everyone who takes part agrees to the [Code of Conduct](CODE_OF_CONDUCT.md).
