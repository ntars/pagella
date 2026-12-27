# ADR 0009: Versioning and release cadence

- Status: Accepted
- Date: 2026-12-18
- Deciders: Pagella maintainers

## Context

All projects in this workspace follow one release convention so that
artifacts, tags, changelogs, and package metadata stay consistent and
machine-checkable.

## Decision

1. The first version is `1.0.0`, never `0.x`.
2. Released versions are pure three-part numbers `major.minor.patch`; no `v`
   prefix, no build metadata, no date-based version bodies.
3. Pre-release channels use `-alpha.N`, `-beta.N`, `-rc.N` with `N` starting
   at 1. They are not written into the long-lived CHANGELOG main sequence and
   never appear in final artifacts. A validated `1.4.0-rc.3` is released as
   `1.4.0`.
4. Git tags are the same pure numeric string (`1.0.0`, `1.1.0-beta.1`).
5. Semantic versioning: breaking change bumps major, feature bumps minor, fix
   bumps patch.
6. Single source of truth: `workspace.package.version` in `Cargo.toml`.
   README badges, CHANGELOG, tags, and package metadata must match it.
7. Every release writes release notes equal to the matching CHANGELOG
   section. The `1.0.0` section describes the feature set. Only released
   changes are recorded there; unfinished work stays in the checklist.
8. Cadence: a runnable artifact every ≤4 weeks; a failed milestone gate blocks
   the release.

## Consequences

- The first public preview is published on the pre-release channel as `1.0.0-alpha.1`.
- `scripts/release-notes.sh` extracts the matching section (or `[Unreleased]`
  for pre-releases) for GitHub Releases.
- Version bumps are mechanical and reviewed in one place.
