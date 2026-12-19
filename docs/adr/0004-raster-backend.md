# ADR 0004: Rasterization backend selection

- Status: Accepted
- Date: 2026-12-19
- Deciders: Pagella maintainers

## Context

Pagella needs deterministic CPU rasterization for untrusted PDFs on macOS,
Linux and Windows, with optional SIMD acceleration and a later Metal/GPU
backend. External rendering engines either carry heavier licenses, larger
binary sizes, or different antialiasing semantics that would break SSIM
baselines.

## Decision

1. The default rasterizer is implemented inside `pagella-render` in Rust:
   path flattening, 8 sub-scanline coverage antialiasing, exact horizontal
   coverage, scanline filling, stroking with caps/joins, and blend modes.
2. Image codecs are limited to small, permissively licensed crates that have
   passed `cargo-deny`. No C/C++ graphics engine is linked into the default
   build.
3. SIMD (aarch64 NEON / x86 AVX2) is introduced behind a separate, benchmarked
   path that must produce pixel-identical output to the scalar path on the
   smoke corpus before it becomes default.
4. Metal/GPU is optional and enabled only when it improves p95 render time
   without changing output beyond the agreed SSIM threshold.
5. Reference renderers (MuPDF, PDFKit, Poppler) are used only by `pagella diff`
   and CI scripts, never linked into the product.

## Consequences

- Rendering output is reproducible across platforms for a fixed input and DPI.
- Performance work is measured with `bench --suite pdf-render`, not by
  visual inspection.
- Any new graphics dependency requires a license review and a pixel-diff
  comparison against the scalar baseline.
