# Pagella API Reference

> What this file solves: Documents the public `pagella` CLI surface, exit codes, and the current library crate boundaries so callers do not depend on internal details.

Status: release `1.0.0` (Updated: 2026-12-31). The CLI contract below is stable; library APIs may still change until the next freeze. See [architecture.md](./architecture.md) for goals and boundaries.

## 1. Command-Line Interface

```text
pagella <command> [options]
pagella --version | --help
```

| Command | Milestone | Status | Purpose |
| --- | --- | --- | --- |
| `render` | M1 | Working | Rasterize PDF pages to images |
| `info` | M1 | Working | Print PDF version, page geometry, encryption and metadata |
| `text` | M1 | Working | Extract text runs with page-space coordinates |
| `diff` | M1 | Working | Compare two rendered PNG images (SSIM/pixel diff) |
| `convert` | M3 | Working | Convert DOCX/XLSX/PPTX/XLS/DOC/PPT/EPUB/OFD/UOF/WPS/CEB/SEP/CAJ to PDF/DOCX/PPTX/EPUB/OFD/UOF/WPS/ET/DPS |
| `math` | M4 | Working | Typeset LaTeX/OMML formula to PDF |
| `ocr` | M5 | Working (text layer) | Layout analysis and OCR on documents |
| `edit` | M2 | Working | Apply structured edits to a PDF |
| `sign` | M2 | Working (RSA + `--gm`) | PAdES / GM PDF signature |
| `tag` | M2 | Working | PDF/UA structure tree and accessibility entries |
| `forms` | M2 | Working | List or fill AcroForm fields (`list` / `fill --set name=value`) |
| `validate` | M2 | Working | Validate against `basic|pdfa|pdfua|signature|gm|gongwen|ofd11` |
| `merge` / `split` | M2 | Working | Merge or split PDFs |
| `models` | M5 | Working | Manage local OCR/layout model weights |
| `bench` | M0 | Working | Run a benchmark suite |
| `oracle` | M0 | Working | Oracle adapters and corpus verification |
| `sbom` | M0 | Working | Generate CycloneDX SBOM |
| `typeset` | K-01 | Working | GB/T 9704-2012 official document typesetting |
| `reverse` | X-01 | Working | Inspect PDF encryption/structure and OFD/CFB structure |
| `license` | K-04 | Working | Extract electronic license fields |
| `invoice` | K-04 | Working | Extract VAT e-invoice fields |
| `interop` | N-02 | Working | N×N exchange matrix (`--matrix`) |
| `gm` | K-03 | Working | SM2/SM3/SM4 and RFC 3161 time-stamp utilities |
| `ofd` | K-03 | Working | OFD SM2 signing and verification |
| `serve` | M6+ | Working | Optional localhost-only HTTP/JSON service |
| `help` | M0 | Working | Print help for a command |
Run `pagella <command> --help` for the authoritative option list.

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
| `pagella-caj` | CAJ/KDH container reader (synthetic CAJ1 format) | Working |
| `pagella-wasm` | WASM bindings: `version`, `text_extract`, `render_pdf_to_png_base64`, `validate_pdf` | Working |
| `pagella-gm`, `pagella-tsa` | SM2/SM3/SM4, GM CMS, RFC 3161 time-stamps | Working |
| `pagella-epub` | EPUB reader/writer | Working |
| `pagella-typeset` | clreq, math typesetting, gongwen, ruby | Working |
| `pagella-understand` | Layout / OCR / table / formula recognition + model runtime | In development |
| `pagella-write` | PDF editing, forms, signing, PDF/A, PDF/UA | Working |
| `pagella-render` | Rasterization, RIP, print raster | In development (M1) |
| `pagella-bench` | Benchmark harness, corpus manifest tooling | Working |
| `pagella-capi` | C ABI (cdylib/staticlib): `pagella_version`, `pagella_text`, `pagella_render`, `pagella_convert`, `pagella_free` | Working |
| `pagella-cli` | `pagella` binary | Working |
| `oracle` | Generic format-equivalence oracle layer | Working |

Library API signatures are not frozen and are not documented here yet; until the M3 freeze, use the CLI or the crate READMEs in `crates/`.

## 3. Rate Limiting and Quota

Not applicable: the CLI runs locally and calls no service. The planned `serve` command will bind to localhost only.
