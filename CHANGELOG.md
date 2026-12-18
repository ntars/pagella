# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Version rules for this repository:

- Released versions are pure `major.minor.patch` (no `v` prefix, no build
  metadata). Git tags use the same pure numeric string.
- Pre-release versions (`1.0.0-alpha.N`, `-beta.N`, `-rc.N`) are not listed as
  sections here; their release notes are taken from `[Unreleased]` at tag time.
- The `1.0.0` section describes the feature set, not bug fixes.
- Only released changes are recorded. Unfinished work lives in the project
  checklist, not here.

## [Unreleased]

### Added

- M0 workspace skeleton: 11 crates (`pagella-ir`, `pagella-pdf`,
  `pagella-ofd`, `pagella-docx`, `pagella-epub`, `pagella-typeset`,
  `pagella-understand`, `pagella-write`, `pagella-render`, `pagella-bench`,
  `pagella-cli`).
- `pagella` CLI skeleton with `--version`, `--help`, per-command help, and the
  exit-code contract (0 success / 1 runtime / 2 usage / 3 validation).
- `pagella bench --suite smoke --json` benchmark harness with machine info,
  metrics, and case results (`pagella.bench/v1` schema).
- `pagella-corpus` manifest tooling (`verify`, `add`, `scan`, `stats`) and the
  corpus manifest v0.
- CI workflows for fmt, clippy, test, cross-platform build, wasm32 check,
  cargo-deny, coverage, bench artifact, nightly fuzzing, and tagged releases.
- Repository documents: README, CONTRIBUTING, SECURITY, CODE_OF_CONDUCT,
  architecture notes, ADRs, `deny.toml`, and license allowlist.
- `cargo-fuzz` target skeletons: `pdf_lexer`, `pdf_page_tree`, `ir`.
- M1 preview: PDF lexer/parser (objects, streams, object streams, filters),
  content-stream interpreter, font metrics (Type1, CFF, TrueType, ToUnicode,
  encodings, glyph outlines) and image decoding in `pagella-pdf`.
- M1 preview: `pagella render` with a scanline canvas, fill/stroke operators,
  image compositing and PNG output in `pagella-render`; M1 pixel-diff, corpus
  and fuzz gates are still open.
- Repository documentation completed against the sopbook standard: 20-section
  bilingual README, THIRD-PARTY.md, docs/api.md, docs/naming.md,
  docs/release.md, GitHub issue/PR templates, and bilingual repo metadata.
