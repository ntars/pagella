# Document IR v1 freeze review

> Updated: 2026-12-27

Status: **frozen — `IR_SCHEMA_VERSION = 1`** (2026-12-26). The in-tree schema
version and golden snapshots are frozen; creating the git `ir-v1` tag remains an
operator step (automation performs no commits/tags without an explicit request).

This review records the M3 document-IR surface and the compatibility rules that
apply after the `ir-v1` tag is created. The normative field descriptions remain in
[`ir.md`](ir.md).

## 1. Surface reviewed

| Area | Frozen surface |
| --- | --- |
| Root | `Document { pages, resources, annotations }` |
| Page | `Page { width, height, blocks, reading_order }` |
| Block | `Block { bbox, kind, lines, reading_order }` and `BlockKind::{Unknown, Text, Image, Formula, Table}` |
| Text | `Line`, `Glyph`, `Style`, `Color`, `TextAlign` |
| Formula | `FormulaNode { text, display, source, raw }`, `FormulaSource::{UnicodeMath, Omml, Unknown}` |
| Table | `BlockKind::Table { rows, columns }` with cell blocks emitted separately |
| Annotation | `Annotation`, `AnnotationKind={Link, Note, Highlight, FormField, Other}` |
| Resources | `ResourceRef { kind, name }`, `ResourceKind={Font, Image, Form, ColorSpace, Other}` |
| Versioning | `IR_SCHEMA_VERSION`, `encode_skeleton` / `decode_skeleton` (`PGIR`) |

## 2. Compatibility rules after freezing

1. New struct fields must be optional (`Option<T>`, `Vec<T>`, or documented
   defaulted scalar) and existing decoding/rendering paths must keep producing
   valid output when they are absent.
2. Existing enum variants and field meanings must not change. New variants must
   have an explicit default/fallback path in consumers.
3. Reading order semantics stay: non-empty `Page.reading_order` is a permutation of
   block indexes; empty means physical block order.
4. Coordinates stay PDF points, origin top-left, `y` growing downward.
5. The PGIR wire format stays bounded and panic-free for arbitrary input;
   adding rich fields to the wire format requires a new schema version.

## 3. Golden snapshots

The following snapshots in `crates/pagella-ir/tests/golden/` are the review baseline.
`cargo test -p pagella-ir` renders and compares them deterministically.

| Snapshot | SHA-256 |
| --- | --- |
| `empty.snap` | `6934481c9b9f01bb8f438fafbbd4817e5374f645395de749c4e8b080a6c37fd1` |
| `text.snap` | `86ac97527d575f439d603af055ae525f23856cf61a756f662f8adf3b01166749` |
| `multi_page.snap` | `e9dd9e5eb46e49a337bc2e634b7bb74ed386bf0d3ef854e5f8441645f45f9be7` |
| `formula_and_blocks.snap` | `2f122db6b3510afb3ab2de52832e4d24daf7d7496bce421a0684bd2c5b0fd0ed` |
| `annotations.snap` | `7ba71d7b087bb2a1dccd43b106f981d6206623b8b79c4d7386cbb4fa86fa93c8` |

## 4. Open items deferred past freeze

- Rich IR wire encoding (current skeleton covers page geometry only).
- Formula layout consumes `FormulaNode` in M4; IR only preserves node text, display
  flag, source, and optional raw markup.
- Table cell geometry and merged-cell metadata stay in producer-emitted child blocks
  and future optional fields; `Table { rows, columns }` remains valid unchanged.

## 5. Tag step (requires explicit operator action)

Once the repository owner approves a commit/tag, create the `ir-v1` tag on the frozen
revision and update `IR_SCHEMA_VERSION`/`ir.md` status in the same change. No commit,
tag, or push is performed by autonomous checklist rounds.
