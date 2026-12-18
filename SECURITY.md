# Security Policy

## Reporting a vulnerability

Report security issues privately through GitHub Security Advisories:
<https://github.com/ntars/pagella/security/advisories/new>. Do not open a
public issue for a vulnerability before a fix is available.

Include:

- affected version (`pagella --version`) and platform;
- a minimal reproducer document or command line, if possible;
- impact assessment (crash, memory safety, hang, data disclosure).

We aim to acknowledge reports within 72 hours and to ship a fix or mitigation
within 30 days for confirmed issues.

## Scope

Pagella processes untrusted documents locally. Memory safety, parser crashes,
infinite loops, and resource exhaustion on malformed PDF/DOCX/EPUB/OFD input
are in scope. The optional `pagella serve` endpoint binds to localhost only;
exposing it to a network is out of scope.

## Design commitments

- `#![forbid(unsafe_code)]` in every crate unless an ADR explicitly approves
  an exception.
- No document content leaves the machine; there is no telemetry and no cloud
  dependency.
- Fuzz targets run nightly; a crash is treated as a release blocker.
- Dependencies are audited with `cargo-deny` (advisories, licenses, bans,
  sources).
