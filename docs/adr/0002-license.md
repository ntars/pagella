# ADR 0002: Project license — MIT

- Status: Accepted
- Date: 2026-12-18
- Deciders: Pagella maintainers

## Context

Pagella is a document engine intended to be embedded in commercial and open
applications, including Office alternatives and print pipelines. Competitors
in the space include AGPL (MuPDF, Ghostscript) and GPL (Poppler) code, which
constrain embedding.

## Decision

License the repository under the **MIT License**. Dependencies are restricted
by `deny.toml` to an allowlist: MIT, Apache-2.0, Apache-2.0 WITH
LLVM-exception, BSD-2-Clause, BSD-3-Clause, ISC, Unicode-3.0, Unicode-DFS-2016,
and Zlib. Copyleft licenses (AGPL, GPL, LGPL) are denied.

MuPDF, Ghostscript and Poppler may be used only as external test references;
no code from them is linked or copied.

## Consequences

- Downstream users can embed the library in closed-source products.
- Some high-quality PDF/rendering crates with copyleft licenses are excluded;
  ADR 0005 records the position on hayro and other MIT renderers.
- Every dependency addition requires a license check in CI.
