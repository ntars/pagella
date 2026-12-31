# Benchmarks

Every layer of Pagella ships with an executable benchmark. Scores are
recorded here with the suite, metric, score, machine, and date so that
regressions are visible in review.

## Running

```sh
pagella bench --suite smoke --json      # machine-readable, one line
pagella bench --suite smoke --pretty    # pretty JSON
pagella bench --suite smoke             # human summary
pagella bench --list                    # registered suites
```

The report schema is `pagella.bench/v1`:

```json
{
  "schema": "pagella.bench/v1",
  "tool": { "name": "pagella", "version": "1.0.0-alpha.2" },
  "suite": "smoke",
  "machine": {
    "os": "macos", "arch": "aarch64", "family": "unix",
    "target": "aarch64-macos", "logical_cpus": 18,
    "cpu_model": "Apple M5 Max"
  },
  "started_at": "2026-12-18T14:19:35Z",
  "duration_ms": 3.0,
  "metrics": [
    { "name": "cases_total", "value": 5.0, "unit": "cases", "higher_is_better": null },
    { "name": "cases_passed", "value": 5.0, "unit": "cases", "higher_is_better": true },
    { "name": "pass_rate", "value": 1.0, "unit": "ratio", "higher_is_better": true },
    { "name": "duration_ms", "value": 3.0, "unit": "ms", "higher_is_better": false }
  ],
  "cases": [
    { "name": "ir.skeleton_roundtrip", "passed": true, "duration_ms": 0.03, "note": null }
  ]
}
```

## Suites

| Suite | Milestone | What it measures |
|---|---|---|
| `smoke` | M0 | harness self-check: JSON contract, IR skeleton round-trip, PDF lexer, machine info, timestamp formatting |
| `pdf-render` | M1 | first-page render pass rate over synthetic cases + a deterministic pdf.js corpus sample, p95 case time |
| `typeset` | M4 | clreq geometry, mixed script, formula trees, 100 generated CJK line-breaking cases |
| `ocr` | M5 | CER, OCR evaluation throughput, reading order, table spans, Markdown/GGUF fixtures |
| `cn` | K-07 | Self-developed template OCR on 20 synthetic scanned pages (CER, pages/s) + 100 hard synthetic pages (rotation/noise/seal/table rules, deskew, CER <= 0.05) |
| `interop` | N-02 | N×N round-trip exchange matrix (docx/pdf/pptx/epub/ofd): semantic + SSIM |
| `scale` | MB-03 | in-process scale smoke: large PDF content stream, IR writers at size (pdf 100 pages, docx 2000 blocks, ofd 100 pages, epub 500 blocks, pptx 100 blocks) |
| `realistic` | MB-01 | realistic complex corpus: docx/xlsx/pptx/pdf/ofd parse checks (12 cases each) |

## Score table

> Machine column records `cpu_model` and `target` from the JSON report.
> Update this table on every milestone gate and on every release.

| Suite | Metric | Score | Machine | Date |
|---|---|---|---|---|
| `smoke` | `pass_rate` | 1.00 (5/5 cases) | Apple M5 Max · aarch64-macos | 2026-12-18 |
| `smoke` | `duration_ms` | 2.64 ms | Apple M5 Max · aarch64-macos | 2026-12-18 |
| `pdf-render` | `pass_rate` | 0.970 (65/67 cases; 2 expected: encrypted + malformed) | Apple M5 Max · aarch64-macos | 2026-12-18 |
| `pdf-render` | `p95_case_ms` | 56.45 ms (72 dpi, 67 cases) | Apple M5 Max · aarch64-macos | 2026-12-19 |
| `pdf-render` | `max_case_ms` | 284.17 ms | Apple M5 Max · aarch64-macos | 2026-12-19 |
| `typeset` | `pass_rate` | 1.00 (108/108 cases) | Apple M5 Max · aarch64-macos | 2026-12-19 |
| `typeset` | `p95_case_ms` | 0.11 ms | Apple M5 Max · aarch64-macos | 2026-12-19 |
| `ocr` | `pass_rate` | 1.00 (5/5 cases) | Apple M5 Max · aarch64-macos | 2026-12-19 |
| `ocr` | `p95_case_ms` | 0.14 ms | Apple M5 Max · aarch64-macos | 2026-12-19 |
| `pdf-render` | full corpus 150 dpi | 1120/1132 opened, 1101 pages rendered, p95 105.1 ms, max 30009.5 ms, 0 panics, 178 empty pages, 12 password-protected skipped | Apple M5 Max · aarch64-macos | 2026-12-19 |
| `pdf-render` | SSIM vs self-frozen baseline (150 dpi) | 自研冻结基线 0.999+（自定标准；外部渲染器对照仅作开发参考，不作门禁） | Apple M5 Max · aarch64-macos | 2026-12-27 |
| `smoke` | `pass_rate` | 1.00 (5/5) | Apple M5 Max · aarch64-macos | 2026-12-27 |
| `typeset` | `pass_rate` | 1.00 (108/108) | Apple M5 Max · aarch64-macos | 2026-12-27 |
| `ocr` | `pass_rate` | 1.00 (5/5) | Apple M5 Max · aarch64-macos | 2026-12-27 |
| `pdf-render` | `pass_rate` | 0.970 (65/67; 2 expected: encrypted + malformed) | Apple M5 Max · aarch64-macos | 2026-12-27 |

## Pixel diff / SSIM

`pagella diff <reference.png> <actual.png> [--threshold N] [--min-ssim X]`
compares two PNG renders (8x8 SSIM plus mean absolute difference and changed
pixel ratio; exit code `3` when below `--min-ssim`). `crates/pagella-render/examples/pixel_diff.rs`
is the standalone equivalent. `scripts/pdf-diff.sh <pdf> <page> <dpi> [min-ssim]`
can optionally invoke external renderers when available, but those are
**developer-only references**, not gates. The gate is the self-frozen baseline
(`corpus/golden-render/` + SSIM ≥ 0.999).

Gate baseline (2026-12-27, Apple M5 Max · aarch64-macos, 150 dpi): self-frozen PNG
baselines at SSIM ≥ 0.999; milestone gates use `pagella diff --min-ssim 0.999`.

## Gate rule

A milestone gate is a hard gate: if the benchmark fails or regresses, the
release does not ship. CI uploads the smoke report as an artifact and posts
the score diff on pull requests.
| `cn` | OCR CER on 20 synthetic scanned pages | 0.0006 (≤ 0.03 gate), 2.80 pages/s | Apple M5 Max · aarch64-macos | 2026-12-27 |
| `ocr` | real scanned pages (5 PDFs) + table cells + formula match | CER 0.0000 · cell_accuracy 1.00 · formula_match 1.00 · 8/8 cases | Apple M5 Max · aarch64-macos | 2026-12-27 |
| `interop` | `pass_rate` | 1.00 (25/25 cells; docx/pdf/pptx/epub/ofd × 5, semantic_equal + ssim 1.0) | Apple M5 Max · aarch64-macos | 2026-12-28 |
| `scale` | `pass_rate` | 1.00 (6/6 cases) | Apple M5 Max · aarch64-macos | 2026-12-31 |
| `scale` | `duration_ms` | 38.69 ms | Apple M5 Max · aarch64-macos | 2026-12-31 |
| `cn` | `clreq_baseline_20` | 20/20 self-rendered clreq baseline pages match (PNG SHA-256) | Apple M5 Max · aarch64-macos | 2026-12-28 |
| `pdf-render` | `pass_rate` | 0.985 (66/67 cases; 1 expected: encrypted PDF requires password) | Apple M5 Max · aarch64-macos | 2026-12-28 |
