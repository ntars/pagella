# Pagella

[![CI](https://github.com/ntars/pagella/actions/workflows/ci.yml/badge.svg)](https://github.com/ntars/pagella/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/pagella.svg)](https://crates.io/crates/pagella)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![MSRV](https://img.shields.io/badge/MSRV-1.85-blue.svg)](#requirements)

**One binary, no Python, no cloud: a document engine that reads, understands,
typesets, and writes documents — CJK-first.**

```sh
pagella render in.pdf -o out/ --dpi 150
pagella convert in.docx -o out.pdf
pagella bench --suite smoke --json
```

## Status

**M0 skeleton (`1.0.0-alpha.1`).** The workspace, CLI contract, benchmark
harness, and CI gates exist; the document engines are stubs. The first
user-facing capability (`pagella render`) lands in M1.

The version in `Cargo.toml` (`workspace.package.version`) is the single
source of truth for the project version. Pre-release identifiers
(`-alpha.N`, `-beta.N`, `-rc.N`) are used only on the pre-release channel;
released artifacts carry pure `major.minor.patch` versions.

## What Pagella will be

| Layer | Capability | Milestone |
|---|---|---|
| Read | PDF, OFD, DOCX, EPUB, scanned documents | M1 / M3 |
| Understand | OCR, layout, tables, formulas | M5 |
| Typeset | clreq Chinese typesetting, math typesetting | M4 |
| Write | PDF/OFD editing, forms, signing, PDF/UA | M2 / M6+ |
| Output | rasterization, RIP | M1 / M6+ |

Three differentiators:

1. **Chinese typesetting** — clreq line-breaking prohibitions, punctuation
   compression, CJK/Latin mixed spacing, CJK font metrics and subsetting.
2. **Math** — OMML ⇄ LaTeX typesetting with inline breaking and multi-line
   alignment.
3. **PDF writing and accessibility** — PDF editing, forms, signing,
   PDF/UA tagging, plus OFD read/write and signing.

Hard boundaries: no editor UI, no SaaS, no xlsx calculation, no general OCR
framework, no browser engine. No AGPL/GPL linking — MuPDF, Ghostscript and
Poppler are test-only references. Everything is local: documents never leave
the machine.

## Workspace

| Crate | Responsibility | Milestone |
|---|---|---|
| `pagella-ir` | document IR (pre-freeze until M3) | M3 freeze |
| `pagella-pdf` | PDF parse / interpret / write | M1 / M2 |
| `pagella-ofd` | OFD read / write | M3 read, M6+ write |
| `pagella-docx` | DOCX reader | M3 |
| `pagella-epub` | EPUB reader | M3 |
| `pagella-typeset` | clreq, math, line breaking | M4 |
| `pagella-understand` | layout / OCR / tables / formulas | M5 |
| `pagella-write` | PDF/OFD edit, forms, signing, PDF/A, PDF/UA | M2 / M6+ |
| `pagella-render` | rasterization, RIP, print raster | M1 / M6+ |
| `pagella-bench` | benchmark harness, corpus manifest tooling | M0 onward |
| `pagella-cli` | the `pagella` binary | M0 onward |

## Build

```sh
cargo build --workspace
cargo test --workspace
cargo run -p pagella-cli -- --version
```

### Requirements

- Rust **1.85** MSRV; `rust-toolchain.toml` pins the current stable toolchain
  (1.100.1 at the time of writing).
- No Python runtime, no system PDF libraries, no network services.

### Repository gates

```sh
make ci            # fmt + clippy -D warnings + test + bench smoke + cargo-deny
make bench         # pagella bench --suite smoke --json
make verify-corpus # verify corpus manifest hashes
make check-wasm    # compile the workspace for wasm32-unknown-unknown
```

## Benchmarks

Every layer ships with an executable benchmark. Scores are recorded in
[`bench/README.md`](bench/README.md) with suite, metric, score, machine and
date. The M0 gate is the `smoke` suite:

| Suite | Metric | Score | Machine | Date |
|---|---|---|---|---|
| `smoke` | `pass_rate` | 1.00 (5/5 cases) | Apple M5 Max · aarch64-macos | 2026-12-18 |
| `smoke` | `duration_ms` | 2.64 ms | Apple M5 Max · aarch64-macos | 2026-12-18 |

Full score history: [`bench/README.md`](bench/README.md).

## Documentation

- [`docs/architecture.md`](docs/architecture.md) — goals, boundaries, crate map
- [`docs/adr/`](docs/adr/) — architecture decision records
- [`corpus/README.md`](corpus/README.md) — corpus manifest and licensing rules
- [`bench/README.md`](bench/README.md) — benchmark scores and how to run

## License

MIT — see [`LICENSE`](LICENSE). Dependencies are restricted to
MIT / Apache-2.0 / BSD / ISC / Unicode / Zlib compatible licenses by
[`deny.toml`](deny.toml); copyleft dependencies are denied.

## Contributing

See [`CONTRIBUTING.md`](CONTRIBUTING.md) and [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md).
Security reports: see [`SECURITY.md`](SECURITY.md).
