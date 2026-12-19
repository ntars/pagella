# ADR 0012: PDF/UA tagging and PAdES validation data

- Status: Accepted
- Date: 2026-12-19
- Deciders: Pagella maintainers

## Context

Pagella writes PDFs that must remain accessible and whose signatures must
remain verifiable after incremental editing. Two separate mechanisms are
needed: a structure tree with language and alternative text for PDF/UA, and a
Document Security Store (DSS) with certificate, CRL and OCSP material for
long-term signature validation.

## Decision

1. `pagella-write::tagging` adds a structure tree skeleton
   `StructTreeRoot → Document → page P → text P`, writes `/Lang`,
   `/MarkInfo << /Marked true >>` and `/DisplayDocTitle`, and groups text spans
   by y position into paragraphs with `/Alt`.
2. `pagella-write::dss` writes `/Certs`, `/CRLs`, `/OCSPs` streams and a `/VRI`
   entry per signature field. Both features emit `ObjectUpdate` values for
   `incremental_save`; they never rewrite the original byte prefix.
3. Marked-content MCIDs and complete reading-order reconstruction are future
   work; the current structure tree is a valid skeleton, not a claim of full
   PDF/UA conformance.
4. Timestamp chains and full long-term validation are outside this ADR.

## Consequences

- `pagella tag` can repair the accessibility catalog entries of an existing
  PDF without regenerating its content.
- `validate_document("pdfua")` no longer reports structural errors after
  tagging, while font-embedding and other issues remain independent.
- Validation data survives later incremental edits because DSS streams are
  added as new objects rather than replacing prior revisions.
