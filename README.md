<div align="center">

  <h1>Pagella</h1>

  [![CI](https://github.com/ntars/pagella/actions/workflows/ci.yml/badge.svg)](https://github.com/ntars/pagella/actions/workflows/ci.yml)
  [![License: MIT](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](./LICENSE)
  [![MSRV](https://img.shields.io/badge/MSRV-1.85-blue?style=flat-square)](#compatibility)

  **Repository Description**: A CJK-first document engine in one binary: PDF/OFD/DOCX/EPUB read, typeset, write, rasterize | 单二进制中文优先文档引擎：PDF/OFD/DOCX/EPUB 读取、排版、写入与栅格化

  **Topics**: `cjk` · `cli` · `document-engine` · `docx` · `epub` · `mit-license` · `ocr` · `ofd` · `pdf` · `rust` · `typesetting`

  A single-binary, MIT-licensed Rust document engine for PDF, OFD, DOCX and EPUB — CJK-first typesetting, PDF writing, and local document understanding, with no Python and no cloud.

  **English** | [简体中文](./README.zh-CN.md)

  [Installation](#installation) · [Quick Start](#quick-start) · [Key Features](#key-features) · [Known Issues and Limitations](#known-issues-and-limitations) · [Future Roadmap](#future-roadmap) · [Contributing](#contributing)

</div>

## Project Introduction

Documents arrive as PDF, OFD, DOCX, EPUB and scanned images. Existing open tools cover one slice each, and most pull in a Python runtime, a GPU stack, or a copyleft license; CJK layout support in modern engines is still incomplete.

Pagella's approach is one Rust workspace, one document IR, one `pagella` binary and one embeddable library, all local-only and MIT-licensed:

read (PDF/OFD/DOCX/EPUB/scans) → understand (OCR/layout/tables/formulas) → typeset (clreq/math) → write (PDF/OFD edit/signing/PDF-UA) → output (raster/RIP)

**Applicable Scenarios**

- Building local, offline document conversion or rasterization pipelines
- CJK typesetting and font-metric work needing reproducible benchmarks, or embedding the engine as a library

**Inapplicable Scenarios**

- A WYSIWYG office editor, SaaS product, or browser-based document app
- Spreadsheet calculation, a general OCR platform, a browser engine, or untrusted production documents today

### Advantages and Limitations

**Advantages**

| Advantage | Description | Verification Method |
| --- | --- | --- |
| One binary, no Python | CLI and library are native Rust with no runtime service | `cargo run -p pagella-cli -- --version` |
| Permissive licensing | Project is MIT; dependencies are audited against an allowlist | `make deny` (`deny.toml`) |
| Benchmark-first delivery | Every layer is gated by an executable benchmark suite | `make bench` |
| Reproducible oracle reports | Format-equivalence reports use a frozen schema and deterministic metric ordering | `pagella oracle run --suite smoke --json` · `pagella oracle baseline --baseline corpus/oracle/baseline-smoke.json` |

**Limitations**

| Limitation | Scope of Impact | Temporary Workaround |
| --- | --- | --- |
| Some legacy/proprietary formats still incomplete | Full OFD 1.1 feature set, CAJ/KDH, CEB/CEBX/SEP and real scanned-page OCR are in progress | Use the supported formats listed in `docs/api.md` |
| Not published to package registries | No crates.io / Homebrew / apt / rpm publication yet; prebuilt 1.0.0 archives, `install.sh` and `pagella-up.sh` are available from GitHub Releases | Use GitHub Release archives or build from source (see Installation) |
| Scanned-page OCR is still heuristic | Text-layer PDFs work; pure image scans are in progress | Use text-layer PDFs where possible |

## Core Features

- **CLI contract**: `pagella --help` and per-command help print usage; exit codes are `0` success, `1` runtime, `2` usage, `3` validation.
- **Formats**: DOCX / XLSX / PPTX / XLS / DOC / PPT / EPUB / OFD / UOF / WPS / ET / DPS / CAJ / KDH / CEB / CEBX / SEP / TXT read; PDF, DOCX, XLSX, PPTX, EPUB, OFD, UOF, WPS write; PDF rasterization and diff (see `pagella convert --list`).
- **Chinese typesetting**: clreq kinsoku rules, punctuation compression, vertical columns, ruby annotation, GB/T 9704-2012 official-document layout (`typeset`).
- **Security**: SM2/SM3/SM4 (pure Rust), GM CMS, PDF GM signing, OFD SM2 signing/verification, RFC 3161 time-stamp structures.
- **Understanding**: layout analysis, OCR for text-layer PDFs, invoice / e-license field extraction.
- **Benchmark harness**: `pagella bench --suite smoke|pdf-render|typeset|ocr --json` emits `pagella.bench/v1` reports.

## Key Features

### One-binary CLI contract

- **Value**: script and CI authors get stable exit codes and help text without a Python runtime.
- **Implementation**: `pagella-cli` parses arguments and maps errors to exit codes in `crates/pagella-cli/src/error.rs`.
- **Differentiation**: the exit-code contract is tested as public behavior, not incidental shell output.
- **Evidence**: `crates/pagella-cli/tests/cli.rs`; run `cargo run -p pagella-cli -- --help`.

### Executable benchmark harness

- **Value**: every capability must produce a machine-readable score before it can ship.
- **Implementation**: `pagella-bench` defines the `pagella.bench/v1` schema, metrics, machine info and case results.
- **Differentiation**: scores record suite, metric, machine and date in `bench/README.md`, so regressions are reviewable.
- **Evidence**: `cargo run -p pagella-cli -- bench --suite smoke --json`; recorded result in [`bench/README.md`](./bench/README.md).

## Design Details and Engineering Trade-offs

### Rust with `forbid(unsafe_code)`

- **Scenario**: parsing untrusted binary documents and shipping one static binary plus library.
- **Approach**: Rust edition 2024, MSRV 1.85, `unsafe_code = "forbid"` workspace lint.
- **Reason**: memory safety and cross-platform single-binary output outweigh the cost of re-implementing C/C++ document libraries.

### Defer the IR freeze

- **Scenario**: five format layers must share one document model.
- **Approach**: `pagella-ir` stays pre-freeze until M3; no general kernel is designed before M1/M2 run end to end.
- **Reason**: an early general model overfits to guesses; after M3 only optional fields may be added.

### MIT-only dependency boundary

- **Scenario**: the engine is meant to be embedded in commercial and closed products.
- **Approach**: `deny.toml` allows MIT / Apache-2.0 / BSD / ISC / Unicode / Zlib style licenses and denies copyleft; MuPDF, Ghostscript and Poppler are test-only references, never linked.
- **Reason**: a single permissive license keeps downstream adoption unambiguous.

## Tech Stack and Dependency List

| Category | Technology or Component | Version Constraint | Purpose |
| --- | --- | --- | --- |
| Runtime | Rust (edition 2024) | MSRV 1.85 | CLI and library implementation |
| Build | Cargo, pinned `stable` toolchain | `rust-toolchain.toml` | Workspace build and release profiles |
| Test | `cargo test`, `cargo fmt`, `cargo clippy`, `cargo-deny`, `cargo-fuzz` | CI stable toolchain | Tests, lint, license gate, fuzzing |
| Runtime deps | `serde_json` | 1.0.157 | Benchmark and CLI JSON output |
| Runtime deps | `sha2` | 0.10.9 | Corpus file hashing |
| Runtime deps | `miniz_oxide` | 0.9.1 | Deflate decoding in PDF streams |
| Runtime deps | `ttf-parser` | 0.25.1 | TrueType/OpenType font parsing and metrics |
| Runtime deps | `rsa` | 0.9.10 | RSA/PSS PDF signatures |
| Runtime deps | `aes` / `cbc` | 0.8 | AES decryption for PDF encryption |
| Runtime deps | `zip` | 2.6.1 | OOXML/OFD/EPUB container reading |
| Runtime deps | `roxmltree` | 0.20 | XML parsing for OOXML/OFD/EPUB |
| Runtime deps | `encoding_rs` / `md5` | — | Encoding helpers |
| Runtime deps | `jpeg-decoder` / `justbig2` / `pure_jpeg2k` | — | Image decoding in PDF |

For full license texts, copyright notices and transitive dependencies, see [THIRD-PARTY.md](./THIRD-PARTY.md).

## Installation

Environment requirements: Rust 1.85 or newer (install via [rustup](https://rustup.rs)); macOS, Linux, or Windows. No Python, system PDF libraries, or network services are needed.

Build from source:

```bash
git clone https://github.com/ntars/pagella.git
cd pagella
cargo build --release -p pagella-cli
```

Verify installation:

```bash
./target/release/pagella --version
```

Output:

```text
pagella 1.0.0
```

Other install paths (see [docs/install.md](./docs/install.md) for the full guide):

- Prebuilt archive from the GitHub Release: `sh scripts/install.sh` (`--verify` checks SHA-256; `--verify-sig` verifies `SHA256SUMS.sig` with `PAGELLA_SIGNING_PUBKEY`).
- Offline tarball: `bash scripts/build_offline.sh` → `pagella-<version>-<target>-offline.tar.gz` (binary + LICENSE + docs + examples).
- Container: `Dockerfile` (`FROM scratch` + static musl binary) → `docker build -t pagella:test . && docker run --rm pagella:test --version`.
- Package metadata: `packaging/{homebrew,scoop,debian,rpm,aur}`; `bash scripts/lint_packaging.sh` validates them.
- Version manager: `sh scripts/pagella-up.sh list-remote | install <ver> | use <ver> | current`.
- 信创: musl static binary via `bash scripts/build_static.sh x86_64-unknown-linux-musl`.

Upgrade: `git pull && cargo build --release -p pagella-cli` or `pagella-up.sh use <version>`. Uninstall: `cargo clean` and remove the clone.

## Quick Start

Run the M0 smoke benchmark and inspect the JSON report:

```bash
cargo run -p pagella-cli -- bench --suite smoke --json
```

Expected output (one JSON line; fields abridged):

```text
{"cases":[{"duration_ms":0.02,"name":"ir.skeleton_roundtrip","passed":true}, ...],"machine":{"arch":"aarch64","cpu_model":"Apple M5 Max",...},"metrics":[{"name":"cases_total","unit":"cases","value":5.0}, ...],"schema":"pagella.bench/v1","suite":"smoke","tool":{"name":"pagella","version":"1.0.0"}}
```

## Configuration

No configuration file or environment variable is read in M0. Options are passed on the command line and parsed per subcommand.

| Key | Type | Default | Required | Value Range | Function | Example |
| --- | --- | --- | --- | --- | --- | --- |
| `--dpi` (`render`) | number | `150` | No | positive number | Output rasterization resolution | `--dpi 300` |
| `--page` (`render`) | integer | all pages | No | ≥ 1 | Render one 1-based page | `--page 2` |
| `--suite` (`bench`) | string | none | Yes | registered suite name | Select benchmark suite | `--suite smoke` |
| `--json` (`bench`) | flag | off | No | flag | Emit one-line JSON | `--json` |

Configuration precedence: command-line flags, then built-in defaults. Hot reload: not applicable (no configuration file).

## API

The public surface is the `pagella` CLI (`1.0.0`). Library APIs may still change; see [docs/api.md](./docs/api.md) for the command reference and crate responsibilities.

```text
pagella <command> [options]
```

| Command | Milestone | Status | Purpose |
| --- | --- | --- | --- |
| `render` | M1 | Working | Rasterize PDF pages to images |
| `info` / `text` / `diff` | M1 | Working | Inspect, extract text, diff renders |
| `convert` | M3 | Working | Convert formats to PDF/DOCX/PPTX/EPUB/OFD |
| `ocr` | M5 | Working (text layer) | Layout analysis and OCR |
| `edit` | M2 | Working | Apply structured edits to a PDF |
| `sign` | M2 | Working (RSA + `--gm`) | PAdES and GM PDF signatures |
| `tag` / `validate` | M2 | Working | PDF/UA tagging and profile validation |
| `merge` / `split` | M2 | Working | Merge or split PDFs |
| `math` / `typeset` | M4 | Working | Formula and GB/T 9704-2012 typesetting |
| `gm` / `ofd` | K-03 | Working | SM2/SM3/SM4 utilities, OFD signing/verification |
| `reverse` / `invoice` / `license` / `interop` | K/X/N | Working | Structure/encryption inspection, field extraction, exchange matrix |
| `models` | M5 | Working | Local OCR / layout model weights |
| `bench` | M0 | Working | Run a benchmark suite and print metrics |
| `oracle` / `sbom` | M0 | Working | Oracle reports and CycloneDX SBOM |
| `serve` | M6+ | Working | Optional localhost-only HTTP/JSON service |

Exit codes:

| Error Code | Meaning | Handling |
| --- | --- | --- |
| `0` | Success | Continue |
| `1` | Runtime error (I/O, parse failure, unsupported input) | Inspect the message on stderr |
| `2` | Usage error (unknown command, missing or invalid option) | Fix the invocation; see `<command> --help` |
| `3` | Validation or benchmark gate failure | Inspect report output |

Rate limiting and quota: not applicable; the CLI runs locally with no service quota.

## Directory Structure

```text
pagella/
├── crates/              # 28 workspace crates (ir, pdf, ofd, docx, pptx, xlsx, xls, doc, ppt, wps, cfb, encoding, interop, invoice, license, caj, wasm, gm, tsa, epub, typeset, understand, write, render, bench, cli, oracle, capi)
├── docs/ bench/ corpus/ scripts/ fuzz/   # references, scores, manifests, helpers, fuzz targets
└── .github/             # CI, nightly fuzz, release workflows, issue/PR templates
```

## Performance

Test environment: Apple M5 Max, 18 logical CPUs, `aarch64-macos`; stable Rust toolchain.

Test method: `cargo run -p pagella-cli -- bench --suite smoke --json`; scores recorded in [`bench/README.md`](./bench/README.md).

| Metric | Value | Comparison Baseline |
| --- | --- | --- |
| `smoke` `pass_rate` | 1.00 (5/5 cases) | First recorded run (no prior baseline) |
| `smoke` `duration_ms` | 2.64 ms | First recorded run (no prior baseline) |

Bottleneck analysis: the smoke suite is a harness self-check only; no document-processing performance exists yet. Tuning recommendations: none at M0; document performance suites arrive in M1, M4 and M5.

## Security and Privacy

Data collection and storage: none. Pagella has no telemetry and no network calls at runtime; documents are read only from paths given on the command line, with the invoking user's file permissions and no elevated privileges.

Transport encryption: not applicable; the CLI is local. The planned `serve` command will bind to localhost only.

Known risks: this is the 1.0.0 release build; some format paths (full OFD 1.1, real vendor CAJ/CEB/SEP variants, scanned-page OCR) are still in progress; do not process untrusted production documents without isolated testing.

Vulnerability reporting channel: open a private report through GitHub Security Advisories at <https://github.com/ntars/pagella/security/advisories/new>. See [SECURITY.md](./SECURITY.md) for the security policy.

## Compatibility

| Dimension | Supported Range | Verification Status |
| --- | --- | --- |
| Operating System | macOS (aarch64, x86_64), Linux (x86_64, aarch64), Windows (x86_64) | Build matrix configured in CI; runtime tests run locally on macOS aarch64 |
| Runtime | Rust 1.85+ (MSRV), edition 2024 | `cargo test --workspace` on macOS aarch64 |
| WebAssembly | `wasm32-unknown-unknown` | Compile check (`make check-wasm`) |
| Browser / Database | Not applicable (no browser UI, no database) | — |

Explicitly unsupported: 32-bit and big-endian targets, GPUs, non-Standard PDF security handlers and public-key encryption.

## Known Issues and Limitations

**Known Issues**

| Issue Description | Scope of Impact | Temporary Workaround | Tracking Link |
| --- | --- | --- | --- |
| Real vendor CAJ/CEB/CEBX/SEP variants not fully validated (self-authored CAJ1/CEB1/CEBX/SEP1 containers are read) | `convert` on vendor-specific files | Convert via OFD/PDF/XLSX/PPTX/DOCX | [Roadmap](#future-roadmap) |
| Scanned-page OCR is heuristic | Pure image PDFs | Use text-layer PDFs | [Roadmap](#future-roadmap) |

**Current Limitations**

`doc-ir` v1 is frozen (2026-12-24); library APIs may still change without notice. Corpus bytes are not redistributed; only the hash manifest, schema and source registry are committed.

**Unimplemented Features**

| Feature | Status | Planned Status |
| --- | --- | --- |
| Full OFD 1.1 feature set (templates, composites, seals with 骑缝章) | Partial | In progress |
| Vendor CAJ/KDH, CEB/CEBX/SEP formats (self-authored containers read) | Partial | In progress |
| Scanned-page OCR (image → text) | Heuristic | In progress |
| CFF large-charset subsetting, RIP/CMYK, PAdES LTV | Partial | Planned |
| WASM bindings and browser demo | wasm32 exports + npm smoke pass; registry publish pending | Planned |
| Reproducible release artifacts | 1.0.0 archives + reproducible build recorded; registry workflow pending | Pending registry workflow |

## Changelog

Version changes follow Semantic Versioning and the Keep a Changelog structure; for the complete record, see [CHANGELOG.md](./CHANGELOG.md). Pre-release versions (`1.0.0-alpha.N`) are tracked under `[Unreleased]`.

## Future Roadmap

> The following are planned items, not delivery commitments; the actual scope and timing are subject to release records.

| Planned Item | Status | Target Version |
| --- | --- | --- |
| M1–M4: PDF read/render/write, IR, convert, typesetting | Implemented | 1.0.0 |
| M5: OCR, layout, table/formula recognition | Text-layer + self-authored Chinese OCR paths implemented; real scans partial | 1.0.x |
| M6+: PDF/UA, OFD write/sign, RIP, `serve`, WASM exports | Implemented (browser demo/registry publish pending) | 1.0.x |
| 信创: musl static, LoongArch, 麒麟/UOS verification | musl static + target checks done; container/real-hardware validation blocked externally (K-06) | 1.0.x |

## Contributing

- Development environment setup: install Rust via rustup, then `cargo build --workspace`; run `make ci` for the full gate (`fmt`, `clippy -D warnings`, `test`, `bench`, `deny`).
- Branching model: `main` is protected; work on a feature branch and open a pull request.
- Commit convention: Conventional Commits (`<type>(<scope>): <subject>`).
- PR requirements: run the full gate locally, add tests and a benchmark when a capability changes, and update `CHANGELOG.md` under `[Unreleased]`.
- Code of conduct: see [CODE_OF_CONDUCT.md](./CODE_OF_CONDUCT.md).
- Issue templates: see [.github/ISSUE_TEMPLATE/](./.github/ISSUE_TEMPLATE/); contribution details in [CONTRIBUTING.md](./CONTRIBUTING.md).

## 独立自研声明

Pagella 是独立自研项目，与任何厂商无关联。WPS、知网、方正等名称仅作格式兼容描述（描述性使用），不构成商标使用或关联声明。

## License

Copyright © 2026 Pagella contributors. Licensed under MIT.

This project is licensed under the MIT license; see [LICENSE](./LICENSE) for the full text.

## THIRD-PARTY.md Compliance Statement

This project uses third-party components and materials; a summary of their licenses and copyright information is in [THIRD-PARTY.md](./THIRD-PARTY.md). This chapter does not replace the THIRD-PARTY.md file.
