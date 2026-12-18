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
| `pdf-render` | M1 | parse success rate, SSIM / pixel diff, p95 page time (planned) |
| `typeset` | M4 | clreq benchmark pages, math examples (planned) |
| `omni` | M5 | OmniDocBench text/table/formula metrics, pages/s (planned) |

## Score table

> Machine column records `cpu_model` and `target` from the JSON report.
> Update this table on every milestone gate and on every release.

| Suite | Metric | Score | Machine | Date |
|---|---|---|---|---|
| `smoke` | `pass_rate` | 1.00 (5/5 cases) | Apple M5 Max · aarch64-macos | 2026-12-18 |
| `smoke` | `duration_ms` | 2.64 ms | Apple M5 Max · aarch64-macos | 2026-12-18 |

## Gate rule

A milestone gate is a hard gate: if the benchmark fails or regresses, the
release does not ship. CI uploads the smoke report as an artifact and posts
the score diff on pull requests.
