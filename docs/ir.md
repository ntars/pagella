# Pagella document IR

Status: **frozen v1** (`IR_SCHEMA_VERSION = 1`, `pagella-ir`; Updated: 2026-12-27).
The model is frozen at M3 after the golden snapshots and review; until then
additive changes are allowed. The v1 freeze review is recorded in
[`ir-v1-freeze.md`](ir-v1-freeze.md); the `ir-v1` tag remains pending the
operator's explicit commit/tag request. All coordinates are in PDF points with the
origin at the **top-left** corner of the page and `y` growing downward, so
`y` values increase toward the bottom of the page.

## 1. Document and Page

`Document` is the root container:

| Field | Type | Meaning |
| --- | --- | --- |
| `pages` | `Vec<Page>` | Pages in physical order. |
| `resources` | `Vec<ResourceRef>` | Document-wide resource table referenced by blocks and glyphs. |
| `annotations` | `Vec<Annotation>` | Annotations anchored to pages. |

`Page` holds geometry and content:

| Field | Type | Meaning |
| --- | --- | --- |
| `width`, `height` | `f64` | Page size in points. |
| `blocks` | `Vec<Block>` | Top-level content blocks in source order. |
| `reading_order` | `Vec<u32>` | Reading-order indexes into `blocks`; an empty vector means physical block order. |

A page's `reading_order` is a permutation of `0..blocks.len()` when present.
Consumers must tolerate an empty vector for producers that do not compute a
reading order yet.

## 2. Block

`Block` is a top-level layout unit:

| Field | Type | Meaning |
| --- | --- | --- |
| `bbox` | `Rect` | Block bounding box in page space. |
| `kind` | `BlockKind` | Block payload category. |
| `lines` | `Vec<Line>` | Text lines; empty for non-text blocks. |
| `reading_order` | `u32` | Reading-order rank within the page. |

`BlockKind` variants:

- `Unknown` — not yet classified.
- `Text(String)` — plain text block with optional `lines` for positioned text.
- `Image { resource, alt }` — placed image with optional resource reference and
  alternative text.
- `Formula(FormulaNode)` — structured formula node.
- `Table { rows, columns }` — table metadata; cell geometry lives in child
  blocks when a producer emits table structure.

## 3. Line and Glyph

`Line` groups glyphs with a shared baseline and style:

| Field | Type | Meaning |
| --- | --- | --- |
| `bbox` | `Rect` | Line bounding box. |
| `baseline` | `f64` | Baseline `y` coordinate. |
| `glyphs` | `Vec<Glyph>` | Glyphs in visual order. |
| `text` | `String` | Unicode text reconstructed from the glyphs. |
| `style` | `Style` | Resolved run style for the line. |

`Glyph` describes one positioned character:

| Field | Type | Meaning |
| --- | --- | --- |
| `bbox` | `Rect` | Tight glyph bounding box. |
| `origin` | `Point` | Pen origin before advance. |
| `character` | `char` | Unicode character, or a private-use placeholder when unmapped. |
| `advance` | `f64` | Horizontal or vertical advance in page units. |
| `resource` | `Option<ResourceRef>` | Font resource used for this glyph. |

`line.text` must match the concatenation of `glyph.character` values except
that unmapped glyphs may use a private-use placeholder. Producers preserve
unmapped glyphs instead of silently dropping them.

## 4. Style and Color

`Style` carries formatting that affects drawn text:

| Field | Type | Meaning |
| --- | --- | --- |
| `font` | `Option<ResourceRef>` | Optional font resource. |
| `font_size` | `f64` | Font size in page units. |
| `color` | `Color` | Fill color. |
| `tracking` | `f64` | Extra letter spacing in page units. |
| `horizontal_scale` | `f64` | Horizontal glyph scale (`1.0` normal). |
| `line_height` | `f64` | Line height as a multiple of `font_size` (`1.2` default). |
| `text_align` | `TextAlign` | Left, Center, Right, or Justify. |
| `text_indent` | `f64` | First-line indentation in page units. |

`Color` uses device RGB components in `0..=1`: `{ red, green, blue }`.
The default style is `font_size = 12.0`, black color, zero tracking, and
`horizontal_scale = 1.0`.

## 5. Font metrics

`FontMetrics` stores the measurements needed for line breaking and layout:

| Field | Type | Meaning |
| --- | --- | --- |
| `family` | `String` | Font family name. |
| `ascent` | `f64` | Ascender at 1 em in page units. |
| `descent` | `f64` | Descender (non-positive) at 1 em. |
| `line_gap` | `f64` | Recommended line gap at 1 em. |
| `units_per_em` | `f64` | Source font units per em. |
| `default_advance` | `f64` | Advance for unmapped/default glyphs. |
| `full_width_advance` | `Option<f64>` | Full-width CJK advance when known. |

Metrics are stored normalized to page units where possible; consumers may
scale by `font_size` when a source provides em-relative values.

## 6. Coordinates and bounding boxes

`Point { x, y }` and `Rect { x, y, width, height }` are axis-aligned in page
space. A rectangle is empty when `width <= 0` or `height <= 0`. Producers
convert PDF user-space coordinates (origin bottom-left, `y` upward) into the
IR coordinate system by flipping `y` against the page height and preserving
width/height. Rotation is applied before conversion.

## 7. Reading order

Reading order is a producer-supplied logical order over blocks. When
`Page.reading_order` is non-empty it must be a permutation of block indexes;
when empty, consumers fall back to `blocks` order. `Block.reading_order`
records the rank of the block for producers that flatten order into blocks.

## 8. Formula nodes

`FormulaNode` preserves formulas without committing to a layout implementation:

| Field | Type | Meaning |
| --- | --- | --- |
| `text` | `String` | Linearized formula text. |
| `display` | `bool` | Display block (`true`) versus inline (`false`). |
| `source` | `FormulaSource` | Source representation. |
| `raw` | `Option<String>` | Optional raw source markup (for example original OMML XML). |

`FormulaSource` values: `UnicodeMath` (default), `Omml` (Office Math Markup
Language text preserved verbatim), and `Unknown`. Formula layout is deferred
to M4; the IR only preserves the node and its reading-order position.

## 9. Annotations

`Annotation` anchors a PDF annotation or source comment to a page:

| Field | Type | Meaning |
| --- | --- | --- |
| `page` | `usize` | Zero-based page index. |
| `kind` | `AnnotationKind` | Link, Note, Highlight, FormField, or Other. |
| `rect` | `Rect` | Annotation rectangle in page space. |
| `contents` | `String` | Visible text or descriptive contents. |
| `alt` | `Option<String>` | Alternative text when non-textual. |
| `block` | `Option<u32>` | Optional related block index on the page. |
| `resource` | `Option<ResourceRef>` | Optional resource owned by the annotation. |

## 10. Resource references

`ResourceRef { kind, name }` references the document resource table by stable
name. `ResourceKind` categories are `Font`, `Image`, `Form`, `ColorSpace`, and
`Other`. Names are unique within a category for a given document; the
document `resources` table is the source of truth for resolving references.

## 11. Wire skeleton and versioning

`IR_SCHEMA_VERSION` is `0` until the M3 freeze. `encode_skeleton` and
`decode_skeleton` implement the M0 bounded binary skeleton: `PGIR` magic,
`u16` page count, and two `f32` values (width, height) per page. Rich model
fields (`blocks`, `lines`, `styles`, `resources`, `annotations`) are not yet
encoded by the skeleton; the skeleton decoder returns empty collections for
them and must stay total and panic-free for arbitrary input.
