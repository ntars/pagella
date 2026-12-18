# Contributing to Pagella

Thanks for considering a contribution. Pagella is MIT-licensed and aims to
stay small, fast, local-only, and free of copyleft dependencies.

## Ground rules

1. **License compatibility.** Every new dependency must be MIT, Apache-2.0,
   BSD-2/3-Clause, ISC, Unicode, or Zlib compatible. `cargo deny check` must
   pass. Never link AGPL/GPL code (including MuPDF, Ghostscript, Poppler);
   they may only be used as external test references.
2. **No Python runtime.** The product must run as one binary or library with
   no Python, no system service, and no cloud calls. Build and test scripts
   may use whatever the CI runner provides.
3. **Benchmark first.** A capability without an executable benchmark does
   not ship. Add or extend a suite under `pagella-bench` and record the score
   in `bench/README.md`.
4. **No panics on untrusted input.** Parsers and decoders must degrade with
   errors or warnings. Fuzz targets must keep passing.
5. **Respect the milestone gates.** `doc-ir` freezes at M3. Before the
   freeze, keep the IR minimal; after the freeze, only optional fields may be
   added, and no code may bypass the IR.

## Development workflow

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p pagella-cli -- bench --suite smoke --json
cargo deny check
```

`make ci` runs the same gates.

## Versioning and changelog

- The true version source is `workspace.package.version` in `Cargo.toml`.
- Release versions are pure `major.minor.patch` (no `v` prefix, no build
  metadata). Git tags are the same pure numeric string.
- Pre-release builds use `-alpha.N`, `-beta.N`, `-rc.N`; they are not listed
  as CHANGELOG sections. When the matching final version is released, the
  `CHANGELOG.md` section for that version becomes the release notes.
- Every user-visible change adds a line under `## [Unreleased]` in
  `CHANGELOG.md`.

## Pull requests

- Keep changes focused; include tests and, when applicable, benchmark
  results.
- Run the full gate locally before opening the PR.
- By contributing you agree that your contribution is licensed under the MIT
  License.
