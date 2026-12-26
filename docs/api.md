# Pagella API Reference

> What this file solves: Documents the public `pagella` CLI surface, exit codes, and the current library crate boundaries so callers do not depend on internal details.

Status: M1 (`1.0.0-alpha.2`). The CLI contract below is stable; library crates are pre-freeze until M3 and may change without notice. See [architecture.md](./architecture.md) for goals and boundaries.

## 1. Command-Line Interface

```text
pagella <command> [options]
pagella --version | --help
```

| Command | Milestone | Status | Synopsis | Purpose |
| --- | --- | --- | --- | --- |
| `render` | M1 | In development | `pagella render <in.pdf> -o <out-dir> [--dpi <n>] [--page <n>]` | Rasterize PDF pages to images |
| `convert` | M3 | Stub | `pagella convert <in> -o <out.pdf>` | Convert DOCX / EPUB / OFD / scanned input to PDF |
| `ocr` | M5 | Stub | `pagella ocr <scan.pdf> -o <out.md> [--lang <tag>]` | Layout analysis and OCR on scanned documents |
| `edit` | M2 | Stub | `pagella edit <in.pdf> --ops <edit.json> -o <out.pdf>` | Apply structured edits to a PDF |
| `sign` | M2 | Stub | `pagella sign <in.pdf> --cert <key.p12> -o <out.pdf>` | Apply a PAdES digital signature |
| `validate` | M2 | Stub | `pagella validate <in.pdf> --profile <name>` | Validate against a conformance profile |
| `merge` | M2 | Stub | `pagella merge <a.pdf> <b.pdf> ... -o <out.pdf>` | Merge several PDFs into one |
| `split` | M2 | Stub | `pagella split <in.pdf> --pages <range> -o <out-dir>` | Split a PDF into page ranges |
| `models` | M5 | Stub | `pagella models pull <name>` | Manage local OCR / layout model weights |
| `bench` | M0 | Working | `pagella bench --suite <name> [--json] [--pretty] [--list]` | Run a benchmark suite and print metrics |
| `serve` | M6+ | Stub | `pagella serve [--port <port>]` | Optional localhost-only HTTP/JSON service |

Run `pagella <command> --help` for the authoritative option list. Commands marked Stub exit with an explicit not-yet-implemented message and a non-zero code.

### 1.1 Exit Codes

| Code | Name | Meaning | Handling |
| --- | --- | --- | --- |
| `0` | `EXIT_SUCCESS` | Command completed | Continue |
| `1` | `EXIT_RUNTIME` | I/O failure, parse failure, unsupported input | Inspect message on stderr |
| `2` | `EXIT_USAGE` | Unknown command, missing or invalid option | Fix invocation using `<command> --help` |
| `3` | `EXIT_VALIDATION` | Validation or benchmark gate did not pass | Inspect report output |

Source of truth: `crates/pagella-cli/src/error.rs`.

### 1.2 `render` options (M1, in development)

| Parameter | Type | Required | Default | Description |
| --- | --- | --- | --- | --- |
| `<in.pdf>` | path | Yes | — | Input PDF |
| `-o, --output <dir>` | path | Yes | — | Output directory for page images |
| `--dpi <n>` | number | No | `150` | Rasterization resolution; must be a valid positive number |
| `--page <n>` | integer | No | all pages | Render one 1-based page; `0` is rejected as usage error |
| `--password <pw>` | string | No | — | Reserved for encrypted PDFs; decryption is not implemented yet |

### 1.3 `bench` options (M0, working)

| Parameter | Type | Required | Default | Description |
| --- | --- | --- | --- | --- |
| `--suite <name>` | string | Yes | — | Registered suite name (`smoke` in M0) |
| `--json` | flag | No | off | Emit one-line `pagella.bench/v1` JSON |
| `--pretty` | flag | No | off | Emit pretty-printed JSON |
| `--list` | flag | No | off | List registered suites |

Return value: process exit code `0` on success; metrics are written to stdout. The `pagella.bench/v1` schema contains `schema`, `tool`, `suite`, `machine`, `started_at`, `duration_ms`, `metrics`, and `cases`.

## 2. Library Crates (pre-freeze)

| Crate | Responsibility | Public status |
| --- | --- | --- |
| `pagella-ir` | Document IR (page / block / line / glyph / style / font metrics) | Pre-freeze until M3 |
| `pagella-pdf` | PDF parsing, interpretation, writing, encryption | Working |
| `pagella-ofd` | OFD read/write, signature verify/sign | Working |
| `pagella-docx` | DOCX (WordprocessingML) reader/writer | Working |
| `pagella-pptx` | PPTX (PresentationML) reader/writer | Working |
| `pagella-xlsx` | XLSX reader + minimal formula evaluation | Working |
| `pagella-xls`, `pagella-doc`, `pagella-ppt` | Legacy BIFF8/Word97/PowerPoint97 readers | Working (X-02) |
| `pagella-wps` | UOF 2.0 / WPS ZIP-variant reader | Working |
| `pagella-cfb` | OLE/CFB container reader | Working |
| `pagella-encoding` | GB 18030-2022 / GBK / GB2312 conversion | Working |
| `pagella-interop` | N×N format round-trip matrix | Working |
| `pagella-invoice`, `pagella-license` | VAT e-invoice / e-license field extraction | Working |
| `pagella-gm`, `pagella-tsa` | SM2/SM3/SM4, GM CMS, RFC 3161 time-stamps | Working |
| `pagella-epub` | EPUB reader/writer | Working |
| `pagella-typeset` | clreq, math typesetting, gongwen, ruby | Working |
| `pagella-understand` | Layout / OCR / table / formula recognition + model runtime | In development |
| `pagella-write` | PDF editing, forms, signing, PDF/A, PDF/UA | Working |
| `pagella-render` | Rasterization, RIP, print raster | In development (M1) |
| `pagella-bench` | Benchmark harness, corpus manifest tooling | Working |
| `pagella-cli` | `pagella` binary | Working |
| `oracle` | Generic format-equivalence oracle layer | Working |

Library API signatures are not frozen and are not documented here yet; until the M3 freeze, use the CLI or the crate READMEs in `crates/`.

## 3. Rate Limiting and Quota

Not applicable: the CLI runs locally and calls no service. The planned `serve` command will bind to localhost only.
