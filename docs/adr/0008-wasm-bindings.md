# ADR 0008: WASM bindings scope

- Status: Accepted
- Date: 2026-12-19
- Deciders: Pagella maintainers

## Context

Pagella compiles to `wasm32-unknown-unknown` from M0 onward. A browser demo
and an `@pagella/wasm` package are planned for M6+, but WASM cannot host the
CLI process model, local file paths, or the localhost service.

## Decision

1. wasm32 compile checks are a continuous gate from M0; passing the check is
   not the same as shipping browser bindings.
2. The first WASM binding exposes a narrow library API: parse/convert to IR,
   typeset, and rasterize from in-memory bytes. No filesystem, process, or
   network access is included.
3. CLI, `pagella serve`, model downloads, and external oracle scripts are not
   part of the WASM surface.
4. Errors cross the WASM boundary as structured JSON, mirroring the FFI status
   model in ADR 0003.
5. The browser demo is a demonstration of the library API, not a second
   product roadmap.

## Consequences

- `make check-wasm` remains meaningful before bindings exist.
- The initial WASM package is small and deterministic.
- Features requiring host resources stay in the native binary.
