# ADR 0010: XLSX calculation and rendering inside the core

- Status: Accepted
- Date: 2026-12-19
- Deciders: Pagella maintainers

## Context

The original roadmap excluded spreadsheet calculation because another project
(IronCalc) occupied that niche. The M3 scope was subsequently expanded from
`DOCX / EPUB / OFD` reading to `DOCX / XLSX / PPTX / EPUB / OFD`, with XLSX
reading, formula calculation, pagination and rendering all in the kernel.
The truth-machine experiment additionally requires Excel `CalculateFull`
results as authoritative values, plus printed page breaks and column widths.

## Decision

1. XLSX reading, formula evaluation, print pagination and rendering are part
   of the Pagella core, not an external service or a plugin.
2. Spreadsheet results are compared against the Excel truth table generated
   by `bench/oracle/excel.ps1` using the structured `diff_xlsx` comparator.
3. IronCalc and similar projects are **test references only** until their
   license and dependency constraints are reviewed in a separate ADR; no
   source or binary dependency is taken.
4. Formula support must record value, formula text and number format
   separately, because a matching value with a wrong number format is a
   visible regression.

## Consequences

- M3 scope and sample requirements increase: at least 50 XLSX samples and a
  three-way truth table per case.
- `pagella-oracle/diff@1` carries XLSX metrics for value, formula, number
  format, page breaks and column widths.
- External library comparison remains possible without affecting the build.
