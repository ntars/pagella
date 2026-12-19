# ADR 0006: Model sources and license policy

- Status: Accepted
- Date: 2026-12-19
- Deciders: Pagella maintainers

## Context

The M5 understanding layer needs OCR, layout and formula models. Model weights
are not automatically covered by the MIT license of the surrounding Rust
code, and cloud-only inference would violate the no-cloud requirement.

## Decision

1. Every model shipped or downloaded by `pagella models` must have an explicit
   license recorded in the corpus ledger before it can enter a release.
2. Acceptable licenses: MIT, Apache-2.0, BSD variants, OFL, and other SPDX
   licenses approved by `deny.toml`. Proprietary or unknown licenses are
   reference-only and never bundled.
3. Weights are local files with SHA-256 pins. `pagella models verify`
   re-checks the hash and prints the license record.
4. GGUF is the interchange format for model weights. F32 and Q8_0 multi-tensor
   files are supported by the local runtime; other quantizations require a
   new decoder and a new test fixture.
5. No model download happens implicitly during build, test, or document
   conversion.

## Consequences

- The initial repository ships only tiny synthetic GGUF fixtures.
- Adding a real OCR model requires a license audit, a hash pin and a benchmark
   entry with pages/s and quality metrics.
- Traceability is preserved through `models inspect` and corpus records.
