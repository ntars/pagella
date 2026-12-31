# Pagella Architecture

> Status: living document, Updated: 2026-12-27. This document is the working version of
> the project brief; milestone details live in the project checklist.

## 1. One-sentence goal

One repository, one document IR, one binary, MIT-licensed, no Python, no
AGPL, no cloud:

```
read (PDF / OFD / DOCX / EPUB / scans)
  → understand (OCR / layout / tables / formulas)
  → typeset (clreq Chinese typesetting / math)
  → write (PDF / OFD edit · signing · PDF/UA)
  → output (raster / RIP)
```

## 2. Differentiators

1. **Chinese typesetting** — clreq line-breaking prohibitions, punctuation
   compression, CJK/Latin mixed spacing, CJK font metrics and subsetting.
2. **Math** — OMML ⇄ LaTeX typesetting with inline breaking and multi-line
   alignment.
3. **PDF writing and accessibility** — PDF editing, forms, signing, PDF/UA
   tagging, plus OFD read/write and signing.

## 3. Hard boundaries

- No editor UI, no SaaS, no standalone skill/MCP product, no shell-script
  product body.
- XLSX calculation and rendering are in the core (ADR 0010); IronCalc is a test reference only. No general OCR framework
  (PaddleOCR / MinerU occupy it), no browser engine / SQLite / typesetter
  rewrite.
- No AGPL/GPL linking: MuPDF (AGPL), Ghostscript (AGPL), Poppler (GPL) are
  test-only references.

## 4. Invariants

| # | Invariant | Criterion |
|---|---|---|
| 1 | One binary / one library end-to-end | `pagella` works with no Python runtime and no server dependency |
| 2 | License constraint | MIT output; dependencies only MIT / Apache-2.0 / BSD-compatible; `cargo-deny` blocks copyleft |
| 3 | Benchmark first | every layer has an executable benchmark; no capability ships without one |
| 4 | Cadence | a runnable artifact every ≤4 weeks; no release if the gate fails |
| 5 | Run first, abstract later | `doc-ir` freezes at M3; no "general kernel" before the freeze, no bypass after it |
| 6 | Distribution | GitHub is the only entry point; English-first README; library before CLI |

## 5. Forms

| Form | What it is | Audience | Constraints |
|---|---|---|---|
| Library (primary) | `libpagella`, C ABI export, Rust crates inside | apps, Office alternatives, readers, print drivers | no global state, pure-function API, thread-safe |
| CLI (distribution entry) | single `pagella` binary, subcommands | developers, CI, scripts | static, no Python; curl \| sh / brew / Releases |
| Service (optional) | `pagella serve`, local HTTP/JSON | browsers, plugins, MCP adapters | localhost only, no cloud by default |

## 6. Workspace crates

| Crate | Responsibility | Freeze / delivery |
|---|---|---|
| `pagella-ir` | doc-ir: page / block / line / glyph / style / font metrics / coordinates / reading order | M3 freeze |
| `pagella-pdf` | PDF parse, interpret, write, encryption, images/fonts | M1 / M2 |
| `pagella-ofd` | OFD read / write / SM2 sign & verify | M3 read, M6+ write |
| `pagella-docx` | DOCX (WordprocessingML) reader / writer | M3 |
| `pagella-pptx` | PPTX (PresentationML) reader / writer | N-02 |
| `pagella-xlsx` | XLSX reader + minimal formula evaluation | W-01 |
| `pagella-xls` | Legacy BIFF8 `.xls` reader | X-02 |
| `pagella-doc` | Legacy Word 97 `.doc` reader | X-02 |
| `pagella-ppt` | Legacy PowerPoint 97 `.ppt` reader | X-02 |
| `pagella-wps` | UOF 2.0 / WPS ZIP-variant reader | K-04 / X-03 |
| `pagella-cfb` | OLE/CFB container reader | X-02 |
| `pagella-encoding` | GB 18030-2022 / GBK / GB2312 conversion | K-05 |
| `pagella-interop` | N×N format round-trip exchange matrix | N-02 |
| `pagella-invoice` | VAT e-invoice field extraction | K-04 |
| `pagella-license` | electronic license field extraction | K-04 |
| `pagella-caj` | synthetic CAJ/KDH container reader | K-04 / X-04 |
| `pagella-wasm` | WASM bindings (text extract / render / validate) | W-15 |
| `pagella-gm` | SM2/SM3/SM4 and GM CMS | K-03 |
| `pagella-tsa` | RFC 3161 time-stamp structures | K-03 |
| `pagella-epub` | EPUB reader / writer | M3 |
| `pagella-typeset` | clreq, math typesetting, line breaking, gongwen, ruby | M4 |
| `pagella-understand` | layout / OCR / table / formula recognition + model runtime | M5 |
| `pagella-write` | PDF/OFD edit, forms, signing, PDF/A, PDF/UA, PDF writing | M2 / M6+ |
| `pagella-render` | rasterization, RIP, print raster | M1 / M6+ |
| `pagella-bench` | benchmark harness, corpus management, score output | M0 onward |
| `pagella-cli` | the `pagella` binary | M0 onward |
| `pagella-capi` | C ABI (cdylib/staticlib): version / text / render / convert | M6+ |
| `oracle` | generic format-equivalence oracle layer | M0 onward |

## 7. CLI surface (target)

```
pagella render   in.pdf   -o out/ --dpi 150
pagella convert  in.docx  -o out.pdf
pagella ocr      scan.pdf -o out.md --lang zh
pagella edit     in.pdf   --ops edit.json -o out.pdf
pagella sign     in.pdf   --cert k.p12
pagella validate in.pdf   --profile pdfua
pagella models   pull <name>
pagella bench    --suite omni --json
pagella serve    --port 8710
```

Exit codes: `0` success, `1` runtime error, `2` usage error, `3` validation
or gate failure.

## 8. Roadmap and gates

| Milestone | Duration | Output | Gate |
|---|---|---|---|
| **M0** skeleton | week 1 | workspace + CLI + bench harness + corpus manifest | `pagella bench --suite smoke --json` valid; CI green on three platforms |
| **M1** PDF read + render | 4 weeks | `pagella render` | 1000 PDF pass rate; pixel diff against frozen golden baseline; 1h fuzz |
| **M2** PDF write + edit | 4 weeks | `pagella edit` / `sign` / `validate` | unchanged regions diff=0; `pagella validate --profile pdfa`; self-frozen baseline |
| **M3** IR freeze + DOCX/EPUB/OFD read | 4 weeks | `pagella convert` (basic) | doc-ir spec frozen + golden snapshots |
| **M4** typeset | 4 weeks | clreq + math | clreq/GB benchmark pages 100%; math structure correct |
| **M5** understand | 6 weeks | `pagella ocr` | OmniDocBench ≥ baseline; pages/s; model licenses compliant |
| **M6+** later | — | PDF/UA, OFD write, signing, RIP, WASM, serve | defined per item |

## 9. Versioning and releases

- Version starts at `1.0.0`; the single source of truth is
  `workspace.package.version` in `Cargo.toml`.
- Released versions are pure `major.minor.patch`; no `v` prefix, no build
  metadata. Git tags use the same pure numeric string.
- Pre-release channel uses `-alpha.N` / `-beta.N` / `-rc.N`; pre-releases are
  not listed in the CHANGELOG main sequence and never ship in final
  artifacts.
- Every release records its notes in `CHANGELOG.md`; the `1.0.0` section
  describes the feature set.
- README badges, CHANGELOG, tags, and package metadata must agree with the
  true source.

## 10. Risk and red lines

1. No UI: library + CLI + serve only.
2. No AGPL/GPL linking; `cargo-deny` enforces it.
3. No general kernel before the IR freeze; no bypass after it.
4. No release when the gate fails.
5. Model, substitute-font, and metric-table licenses must have a written
   basis; copyrighted font files are never copied.
6. Data never leaves the machine.
7. Both aarch64/NEON and x86 backends are covered in CI; Windows is a
   first-class target.
