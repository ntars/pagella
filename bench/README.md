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
  "tool": { "name": "pagella", "version": "1.0.0-alpha.1" },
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
| `typeset` | M4 | clreq benchmark pages, math examples (planned) |
| `omni` | M5 | OmniDocBench text/table/formula metrics, pages/s (planned) |

## Score table

> Machine column records `cpu_model` and `target` from the JSON report.
> Update this table on every milestone gate and on every release.

| Suite | Metric | Score | Machine | Date |
|---|---|---|---|---|
| `smoke` | `pass_rate` | 1.00 (5/5 cases) | Apple M5 Max · aarch64-macos | 2026-12-18 |
| `smoke` | `duration_ms` | 2.64 ms | Apple M5 Max · aarch64-macos | 2026-12-18 |
| `pdf-render` | `pass_rate` | 0.970 (65/67 cases; 2 expected: encrypted + malformed) | Apple M5 Max · aarch64-macos | 2026-12-18 |
| `pdf-render` | `p95_case_ms` | 37.21 ms (72 dpi, 67 cases) | Apple M5 Max · aarch64-macos | 2026-12-18 |
| `pdf-render` | `max_case_ms` | 311.03 ms | Apple M5 Max · aarch64-macos | 2026-12-18 |
| `pdf-render` | full corpus 150 dpi | 1089/1091 rendered pages, p95 64.9 ms, 0 panics, 26 encrypted skipped | Apple M5 Max · aarch64-macos | 2026-12-18 |
| `pdf-render` | SSIM vs PDFKit (150 dpi, TAMReview page 1) | 0.9647 (gate ≥ 0.95) | Apple M5 Max · aarch64-macos | 2026-12-18 |

## Pixel diff / SSIM

`pagella diff <reference.png> <actual.png> [--threshold N] [--min-ssim X]`
compares two PNG renders (8x8 SSIM plus mean absolute difference and changed
pixel ratio; exit code `3` when below `--min-ssim`). `crates/pagella-render/examples/pixel_diff.rs`
is the standalone equivalent. `scripts/pdf-diff.sh <pdf> <page> <dpi> [min-ssim]`
renders a reference with `mutool`, `pdftoppm`, or the macOS PDFKit helper
(`scripts/ref-render-pdfkit.swift`), renders the same page with `pagella render`,
and diffs the two.

Sanity baseline (2026-12-18, Apple M5 Max, 150 dpi): TAMReview p1 0.9647,
ArabicCIDTrueType p1 0.9931, cmykjpeg p1 0.9906, clippath 0.9860,
filled-background 0.9999, 160F-2019 (PDFKit with widgets) 0.9093.

## Gate rule

A milestone gate is a hard gate: if the benchmark fails or regresses, the
release does not ship. CI uploads the smoke report as an artifact and posts
the score diff on pull requests.
