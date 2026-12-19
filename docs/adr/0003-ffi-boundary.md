# ADR 0003: FFI boundary and error codes

- Status: Accepted
- Date: 2026-12-19
- Deciders: Pagella maintainers

## Context

Pagella must be usable as a single binary and as an embeddable engine from
C-like hosts. The Rust crates use rich error enums and `Result`, which cannot
cross an ABI boundary. The CLI already defines four stable process exit codes
that hosts often mirror.

## Decision

1. FFI lives in a dedicated library surface, not inside the core crates.
   Core crates stay `#![forbid(unsafe_code)]`; the FFI crate owns all
   `extern "C"` shims and pointer handling.
2. Every exported function returns an integer status code:
   `0` success, `1` runtime failure, `2` usage failure, `3` validation or gate
   failure. These match `crates/pagella-cli/src/error.rs`.
3. Output values are returned through caller-provided out-parameters. A null
   out-parameter is a usage error. No panic may unwind across the boundary.
4. Diagnostics are copied into a caller-provided UTF-8 buffer with an explicit
   capacity and an out length; truncation is reported but not treated as a
   runtime failure.
5. Buffers allocated by Pagella are released only through a matching
   `pagella_string_free` function.

## Consequences

- Hosts can map status codes to their own error model without parsing text.
- Unsafe code is confined to one auditable crate.
- Adding a new exported function requires an error-code mapping test.
