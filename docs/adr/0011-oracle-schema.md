# ADR 0011: Oracle report and diff schemas

- Status: Accepted
- Date: 2026-12-19
- Deciders: Pagella maintainers

## Context

Format-equivalence checks compare Pagella against external references
(Excel/Word/PowerPoint COM automation, LibreOffice, WPS). Results must be
reproducible across machines and reviewable in CI. Metrics need a stable
order so Markdown tables and score diffs do not churn.

## Decision

1. Oracle reports use `pagella-oracle/report@1`, defined by
   `schema/oracle-report-v1.json`. Every report records schema, suite, case,
   source SHA-256, oracle app/version/build, ordered metrics, verdict and
   tolerance.
2. Structured Office diffs use `pagella-oracle/diff@1` from
   `pagella-oracle::diff`. Metric names are sorted; all metrics are numeric.
3. Comparators emit raw deviations (counts, ratios, maximum deltas) rather
   than pass/fail booleans. The verdict is applied at the suite level.
4. Baseline tables are rendered from report metadata, not hand-edited.
5. External adapter scripts are test-only; no output of an oracle run may be
   fed back into the writing engine as truth.

## Consequences

- `pagella oracle baseline`, `pagella oracle diff` and corpus verification all
  consume the same JSON shapes.
- Adding a metric is a schema change; adding a case is not.
- CI can compare score rows across runs without parsing free-form text.
