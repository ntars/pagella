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
| `pdf-render` | SSIM vs PDFKit (150 dpi, TAMReview page 1) | 0.9647 (gate ≥ 0.95) | Apple M5 Max · aarch64-macos | 2026-12-18 |
| `pdf-render` | SSIM vs PDFKit (150 dpi, shading/pattern samples) | axial_shading_many_inputs 1.0000; radial_gradients 0.9763; shading_extend 0.9766; annotation_shading_ctm 0.9862; tiling_shading_ctm 0.9808; perf_shadings_function_based 0.9999; colorspace_sin 0.9946; mesh_shading_empty 0.9972; perf_shadings_mesh_triangles 0.9682; perf_shadings_mesh_patches 0.9939 | Apple M5 Max · aarch64-macos | 2026-12-19 |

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
Shading baseline (2026-12-19): axial_shading_many_inputs p1 1.0000,
radial_gradients p1 0.9763, shading_extend p1 0.9766, gradientfill p1 0.9154,
tracemonkey p1 0.9370.

## Gate rule

A milestone gate is a hard gate: if the benchmark fails or regresses, the
release does not ship. CI uploads the smoke report as an artifact and posts
the score diff on pull requests.
