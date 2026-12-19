# ADR 0005: Relationship to hayro

- Status: Accepted
- Date: 2026-12-19
- Deciders: Pagella maintainers

## Context

hayro is an existing MIT-licensed Rust PDF rendering project. Its existence
affects whether Pagella should reuse, vendor, or compete with its rendering
pipeline. Pagella's differentiators are Chinese typesetting, Office-family
truth-machine comparisons, and the write/edit/sign pipeline.

## Decision

1. hayro is classified as a **test reference**, not a dependency and not a
   vendored source base.
2. No hayro source code, binary, or generated artifact is copied into the
   repository. The default build contains no hayro crate.
3. hayro output may be used as one of several SSIM references in CI alongside
   MuPDF, PDFKit and Poppler.
4. If a specific algorithm from hayro is needed later, it must be reimplemented
   from public specifications, reviewed against its MIT license, and recorded
   in a new ADR.

## Consequences

- Pagella's renderer remains independently auditable and license-clean.
- Reference comparisons can still use hayro without affecting distribution.
- The classification is rechecked whenever the renderer roadmap changes.
