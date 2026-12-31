# Pagella Release Process

> Updated: 2026-12-27

> What this file solves: Defines the version numbers, tag format, changelog rules, pre-release checks, release workflow, and rollback procedure for Pagella.

## 1. Version Rules

- The single source of truth is `workspace.package.version` in `Cargo.toml`.
- Released versions are pure `major.minor.patch`; pre-release versions use `-alpha.N`, `-beta.N`, or `-rc.N` (`N` starts at 1).
- Git tags use the same string with no `v` prefix and must be annotated.
- Pre-release versions are not listed as CHANGELOG sections; their notes come from `[Unreleased]` at tag time. A validated pre-release is released under its final numeric version.
- Semantic versioning: breaking change → major, feature → minor, fix → patch (see [ADR 0009](./adr/0009-versioning.md)).

## 2. Changelog

- `CHANGELOG.md` follows Keep a Changelog and lists only released user-facing changes.
- Unfinished work stays in the project checklist; every user-visible change adds an entry under `## [Unreleased]`.
- Breaking changes use `feat!:` or `BREAKING CHANGE:` in the commit and include migration steps in the changelog entry.

## 3. Pre-Release Checklist

Before tagging, all of the following must hold:

1. `git status` is clean; no secrets, large files, or sync-client temp files are tracked.
2. `make ci` passes locally: `fmt`, `clippy -D warnings`, `test`, `bench`, `deny`.
3. CI is green on the release commit across the test and build matrices.
4. The milestone benchmark gate passes and its score is recorded in `bench/README.md`.
5. `CHANGELOG.md` and both READMEs describe the version and status consistently.
6. `THIRD-PARTY.md` matches `Cargo.lock` when dependencies changed (`cargo deny check licenses`).

## 4. Tag and Release

```bash
git tag -a 1.0.0 -m "prerelease: 1.0.0"
git push origin 1.0.0
```

- Tags matching `[0-9]*.[0-9]*.[0-9]*` trigger `.github/workflows/release.yml`, which extracts release notes with `scripts/release-notes.sh` and builds release artifacts.
- Pre-release tags are marked as pre-releases on GitHub.
- Release notes must match the changelog; do not invent numbers not backed by recorded gates.

## 4.1 Release Gate Script

`scripts/release_check.sh <version> [--dry-run]` validates, before tagging:

- version has no `v` prefix and is valid semantic version;
- version equals `Cargo.toml` workspace version and `pagella --version`;
- `CHANGELOG.md` has the matching section (or non-empty `[Unreleased]` for pre-release);
- `scripts/release-notes.sh <version>` produces non-empty notes;
- git tag exists, is annotated (`git cat-file -t` = `tag`), and its commit is
  reachable from `origin/main` (skipped with `--dry-run`).

Local dry-run: `make release-check VERSION=1.0.0`. `scripts/install.sh --verify` downloads the archive and checks SHA-256 without installing; `bash scripts/test_install.sh` runs the install-flow assertions on a file:// mock release.

## 5. Post-Release Verification

- Confirm the release workflow succeeds and artifacts are attached.
- Verify badges, links, and version metadata (`pagella --version`, README, CHANGELOG) agree.
- Confirm the GitHub About description and topics match `docs/naming.md`.

## 6. Rollback and Incident Handling

- For a bad release, publish a fix version; do not rewrite published tags or force-push `main`.
- If a secret is committed: rotate it immediately, clean history with `git filter-repo`, and announce the incident; a deletion-only commit is not sufficient.
- Security incidents follow `SECURITY.md`; vulnerability reports are handled privately through GitHub Security Advisories.
