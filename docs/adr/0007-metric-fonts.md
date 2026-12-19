# ADR 0007: Metric substitution fonts

- Status: Accepted
- Date: 2026-12-19
- Deciders: Pagella maintainers

## Context

Chinese layout depends on exact font metrics: full-width advances, ascent,
descent, line gap, punctuation compression and vertical writing. Common
target fonts (Microsoft YaHei, SimSun, SimHei, FangSong, KaiTi) are
proprietary, so Pagella cannot bundle them. A reference table alone is not
enough for reproducible line breaks.

## Decision

1. The built-in `CJK_FONT_METRICS` table is a **reference only** for
   proprietary families. Entries record license category and must not be
   presented as shipped fonts.
2. Open substitutes must be OFL-1.1 or Apache-2.0. Noto Sans CJK SC and
   Noto Serif CJK SC are the current reference substitutes.
3. Layout uses em-normalized metrics so a substitute with matching advance
   and vertical metrics reproduces line breaks without embedding the
   proprietary font.
4. Real font files are read through `read_ttf_metrics` when available; the
   table is a fallback, not an override.
5. Any metric clone claim must be backed by a line-break comparison against
   the truth machine, not by visual similarity alone.

## Consequences

- No proprietary font binary is distributed.
- Font substitution remains auditable through the license audit API.
- Font-specific bugs are reproduced by supplying a licensed font file plus
  its TTF metrics, not by hard-coded family names.
