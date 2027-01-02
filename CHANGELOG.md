# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Version rules for this repository:

- Released versions are pure `major.minor.patch` (no `v` prefix, no build
  metadata). Git tags use the same pure numeric string.
- Pre-release versions (`1.0.0-alpha.N`, `-beta.N`, `-rc.N`) are not listed as
  sections here; their release notes are taken from `[Unreleased]` at tag time.
- The `1.0.0` section describes the feature set, not bug fixes.
- Only released changes are recorded. Unfinished work lives in the project
  checklist, not here.

## [Unreleased]

### Added

- Language-binding smoke gate (round 75): `scripts/verify_bindings.sh` checks
  that every binding entry point declared in `docs/embedding.md` (C ABI,
  Python, Go cgo, Node N-API, WASM npm) is present, and in `--smoke` mode
  re-runs the C ABI / Go / Node / WASM npm smokes (absent toolchains skip
  with a reason, never silently dropped). New `make verify-bindings` target
  is part of `make ci`, and the GitHub CI `claims` job runs it with
  `--smoke`; `verify_claims.sh` asserts the wiring so the "已完成" binding
  claims cannot drift back out of the routine gate.
- XLSX charts, rich text decorations, conditional formats and hyperlinks
  (round 70): chart PNGs now draw titles, axes, grid lines, category/value
  labels, data labels and a legend with series swatches (ASCII labels; non-ASCII
  falls back to indices/series numbers), read per-series solid colors from
  `c:spPr`, and render stacked/percentStacked bars plus area, radar and
  doughnut geometries. Rich text runs carry underline, strike-through,
  superscript/subscript, font family, highlight and shading through the
  `xlsx-rich-text` annotation, render them in PDF (underline/strike lines,
  smaller shifted runs, highlight rectangles) and PPTX (`u`, `strike`,
  `baseline`, `<a:highlight>`, `<a:latin>`), and round-trip them on XLSX
  writeback. Conditional formatting now supports `colorScale` interpolation,
  `dataBar` (approximated as solid fill with
  `xlsx_conditional_format_approximated`) and `containsText`/`beginsWith`/
  `endsWith` dxf rules. Gradient and pattern fills are approximated by their
  average/foreground color while keeping style losses. External hyperlinks
  become cell-style `link` entries and PDF `/Subtype /Link` URI annotations;
  unresolved hyperlinks still record `xlsx_hyperlink_omitted`.
- XLSX formula phase 5, dynamic arrays and external link round-trip (round
  69): the formula engine now supports `SEQUENCE`, `FILTER`, `SORT` and
  `UNIQUE` with element-wise range comparisons, dynamic array spills
  (`#SPILL!` conflict detection against occupied cells, formulas, merged
  ranges, earlier spills and sheet bounds), and `xlsx-meta` `array` ranges
  written back as `<f t="array" ref="...">`. External workbook links now
  preserve their raw `xl/externalLinks/*` parts and relationships through an
  `xlsx-external-links` annotation, restore `externalReferences` and
  `externalLinks` on XLSX writeback, and report cached/omitted references
  per formula cell. `TEXT` adds `AM/PM`/`A/P`, conditional sections,
  trailing-comma thousands scaling, quoted literals and strips color tokens
  with `xlsx_text_format_color_omitted`; `FIND`/`SEARCH` support wildcards
  and new functions add `EXACT`, `REPT`, `TEXTBEFORE`, `TEXTAFTER`, `VALUE`,
  `NUMBERVALUE`, `TIME`, `HOUR`, `MINUTE`, `SECOND`, `TODAY` and `NOW` (82
  functions total). Structured table references (`Table1[Column]`,
  `[#All]`, `[#Data]`, `[#Headers]`, `[[#Data],[Column]]`) resolve via
  `xl/tables/*.xml`. Sheet XML is parsed row-by-row from fragments for both
  the main reader and cross-sheet pre-scan without building a whole-sheet
  DOM. New tests cover dynamic arrays, spill conflicts, external link
  round-trip, structured references and a CLI end-to-end conversion.
- XLSX charts, rich text runs and conditional formatting (round 68): charts
  with numeric series are now rasterized by a pure-Rust PNG encoder into
  bar/line/scatter/pie images (`chart:<path>` image resources) alongside
  the existing text summary, so PDF embeds `/Subtype /Image` XObjects and
  PPTX embeds `<p:pic>` pictures (chartsheets included; charts without
  numeric caches keep the text placeholder). Inline and shared rich text
  runs are carried in `xlsx-rich-text:<sheet>` annotations and rendered as
  run-level bold/italic/color/size runs in PDF and PPTX, and preserved as
  `<is><r><rPr>` runs on XLSX writeback. Cell styles now carry per-side
  border colors, vertical alignment and `ht` row heights; PDF draws
  per-side borders and respects row heights/vertical alignment and clamps
  merged rectangles to the page, PPTX writes per-side lines, row heights,
  vertical anchors and run-level rich text. Simple `cellIs` conditional
  formatting dxf rules are applied to cell styles for PDF/PPTX, hyperlinks
  record `xlsx_hyperlink_omitted`, and style losses are split into
  feature-level messages (wrap/font/pattern/diagonal/dxf/gradient).
- DOCX section layout phase 3 (round 67): `docx-sections` now records
  `type` (`nextPage`/`continuous`/`evenPage`/`oddPage`), `title_pg`,
  `even_and_odd_headers` (from `word/settings.xml`) and `col_items`
  (`<w:col>` widths/spacing). The PDF writer continues `continuous`
  sections on the same page, inserts blank pages for `evenPage`/`oddPage`,
  honors unequal column widths and `w:sep` separators, balances short
  multi-column sections on their final page, inherits header/footer
  references across sections, and emits textboxes at their containing
  paragraph/table position instead of appending them to the last section.
  `pagella_ir::docx_running_aux` lets PPTX/EPUB/OFD skip auxiliary
  header/footer blocks in body flow and render running headers/footers per
  slide/chapter/page with `{{PAGE}}`/`{{NUMPAGES}}` expanded. SEQ fields
  are renumbered per identifier (ARABIC/ROMAN/ALPHABET), IF conditions are
  re-evaluated, and DATE fields keep their cached display while recording a
  `docx_field_cached` loss (superseded by round 71 date evaluation).
- DOCX section layout phase 6, text box placement and page mapping losses
  (round 73): PDF layout and the non-PDF page plan now share
  `docx_sections_can_merge` and `docx_parity_blank_required` rules from
  `pagella-ir`. `docx_page_mapping_losses` estimates overflowing section
  content with the same column/line metrics and records
  `docx_page_mapping_approximated` (CLI `convert` prints a warning for
  non-PDF outputs while page numbers keep matching the emitted output pages).
  Text boxes honor `wp:anchor` `align`/`relativeFrom` (`page`/`margin`),
  `posOffset` and `wp:inline` `wp:extent` dimensions, and record
  `docx_textbox_anchor_approximated` for `behindDoc`/`relativeHeight`/
  `pctPos*`/text-wrap features that are not modeled. Table cell text no
  longer swallows text box text, so cell text boxes render once. Complex
  field stacks now fold nested `fldSimple` results and nested complex fields
  in instructions, filtering contained tokens. DATE supports `dddd`/`ddd`
  weekday names and records `docx_date_timezone_utc` when time fields are
  evaluated in UTC. Non-PDF footnote/endnote numbering is sequential in
  document order, and body text expands inline `[1]` footnote anchors and
  `[Comment id by author (date)]` comment anchors.
- DOCX section layout phase 5, nested fields and non-PDF page mapping
  (round 72): `pagella_ir::docx_output_pages` computes the non-PDF output
  page plan from `docx-sections` (continuous sections with compatible
  geometry/layout share one output page, and `evenPage`/`oddPage` section
  starts insert blank pages that use the previous section's page size and
  header/footer parity rules). PPTX, EPUB and OFD now combine the source
  IR pages of each output page and emit blank parity pages, so
  `{{PAGE}}`/`{{NUMPAGES}}` match the rendered slide/chapter/OFD page count.
  Body complex fields are parsed with a stack so nested fields fold their
  display into the outer field and only the outer `{{FLD:...}}` token is
  emitted. Text boxes use the nearest `wp:anchor` `positionH`/`positionV`
  `posOffset` coordinates and exclude nested `txbxContent` text so nested
  text boxes render once. `SEQ \s n` resets numbering at heading level via
  `w:outlineLvl`/`Heading N`/`标题 N` styles, and DATE patterns support
  `MMMM`/`MMM` month names and `AM/PM`/`A/P` markers. Non-PDF footnote and
  endnote texts render with `[id]` prefixes and comments with
  `[Comment id by author (date)]` metadata.
- DOCX section layout phase 4 and non-PDF auxiliary content (round 71):
  continuous sections sharing a page now select and render each section's
  own header/footer (deduplicated), apply the second section's column
  widths/spacing/separator, and start a new column/page when the column
  layout changes mid-page. `col_items` per-column `w:space` drives column
  coordinates; short-section balancing now includes table cell text and
  images. `evenPage`/`oddPage` blank pages use the previous section's page
  size and header/footer parity rules and are counted in
  `{{PAGE}}`/`{{NUMPAGES}}`. `title_pg` and `even_and_odd_headers` now gate
  `first`/`even` header and footer selection in both PDF layout and
  `docx_running_aux`. PPTX/EPUB/OFD skip referenced footnote/endnote/comment
  auxiliary blocks and render the referenced note text at the bottom of the
  page/slide/chapter containing the reference, with page placeholders
  matching the rendered page count. SEQ supports `\r` restart, `\c`
  repeat and `\h` hidden display (unknown switches fall back to cached text
  with a `docx_field_switch_ignored` loss; `\s` heading resets arrive in
  round 72); IF supports
  `AND`/`OR`/`NOT` and nested parentheses; DATE evaluates the current UTC
  date using its `\@` pattern (TOC/REF/HYPERLINK keep cached text with a
  `docx_field_cached` loss), and header/footer DATE/SEQ/IF fields are
  evaluated too. The DOCX writer preserves `w:type`, `w:titlePg`,
  `<w:col>` items and writes `word/settings.xml` for
  `w:evenAndOddHeaders`.
- XLSX formula phase 4 and multi-sheet memory (round 66): `TEXT` now
  formats time (`hh:mm`, `hh:mm:ss`, with `m` disambiguated as month or
  minute from adjacent `h`/`s`) and scientific notation (`0.00E+00`), and
  the engine adds `TRIM`, `UPPER`, `LOWER`, `CONCAT`, `TEXTJOIN`,
  `SUBSTITUTE`, `FIND`, and `SEARCH` (66 functions total). Whole-column and
  whole-row references (`A:A`, `A:B`, `1:1`, `1:3`) expand over the used
  cell range. Multi-cell array formulas spill top-level array constants and
  ranges into their `ref` range while still recording
  `xlsx_array_formula_approximated`; single-cell/scalar array formulas keep
  the previous behaviour. External workbook references read cached values
  from `xl/externalLinks/*` (`xlsx_external_reference_cached`) and fall back
  to `#REF!` with `xlsx_external_reference_omitted` when no cache exists.
  Multi-sheet reading no longer retains every worksheet XML in memory:
  sheet XMLs are read on demand, released after use, and only referenced
  sheets are re-read for the cross-sheet pre-scan (scale gate
  `xlsx_multisheet_100k_rows` peak RSS 230.38 MB, down from 235.58 MB).
- XLSX chart series, merged styled tables and rich text (round 65): chart
  placeholders now parse `c:ser` series names, `c:cat` categories and
  `c:val`/`c:yVal` cached values and append `; Categories: ...;
  Series: <name>: v1, v2` to the `Chart: <title> (<type>, N series)` text.
  Chart sheets resolve their drawing/chart relationships and emit a
  `Sheet: <name>` placeholder page with `xlsx_chart_placeholder` instead of
  recording `xlsx_chart_omitted`. The PDF styled-table writer consumes
  `row_spans` (skipping merged continuation cells and drawing one fill and
  border rectangle across the merged span) and aligns column widths to the
  print-area `col_start`. Inline and shared rich-text runs are concatenated
  to full text with an `xlsx_rich_text_omitted` loss, number format color
  tokens record `xlsx_number_format_color_omitted`, hyperlinks record
  `xlsx_hyperlink_omitted`, and `xlsx_style_omitted` now also covers
  non-default font families, non-solid patterns and diagonal borders.
- XLSX formula phase 3 (round 64): the formula engine now supports array
  constants (`{1,2;3,4}`), 3D sheet ranges (`Sheet1:Sheet3!A1`,
  `Sheet1:Sheet3!A1:B1`, quoted `'Sheet1:Sheet3'!A1`), `TEXT` (numeric,
  percent, y/m/d date and `@` text formats), `COUNTBLANK`, and `COUNTA`
  (58 functions total). External workbook references evaluate to `#REF!`.
  Workbooks using `<workbookPr date1904="1">` evaluate `DATE`, `YEAR`,
  `MONTH`, `DAY`, and `TEXT` in the 1904 date system. Array formulas
  (`<f t="array" ref="..">`) are evaluated as single-cell values, preserve
  their `array` metadata in `xlsx-meta`, and round-trip as
  `<f t="array" ref="..">`, while recording
  `xlsx_array_formula_approximated`; external references record
  `xlsx_external_reference_omitted`. Multi-sheet workbooks read each sheet
  XML once, skip the cross-sheet pre-scan when no formula references another
  sheet, and otherwise pre-scan only the transitively referenced sheets.
  The scale gate gains `xlsx_multisheet_100k_rows` (4 sheets, 100k rows,
  3D formula).
- XLSX charts, pivot/VBA losses and cross-format visual styles (round 63):
  chart anchors now resolve `xl/charts/chart*.xml` (title, chart type, series
  count) and emit a `Chart: <title> (<type>, N series)` text placeholder block
  with an `xlsx_chart_placeholder` loss instead of dropping the chart;
  `xl/pivotTables/*.xml` records `xlsx_pivot_omitted`, `xl/vbaProject.bin`
  records `xlsx_vba_omitted`, and chart sheets record `xlsx_chart_omitted`.
  The XLSX reader resolves fonts/fills/borders/alignment and theme colors
  (`xl/theme/theme1.xml`, including tint) into an `xlsx-cell-styles:<sheet>`
  annotation; the PDF writer renders styled cell grids (fills, borders, text
  color/font size/alignment, synthetic bold via `2 Tr`, italic shear) and the
  PPTX writer writes cell fill/borders/run colors/bold/italic/alignment into
  table cells. `wrapText`/vertical alignment/dxfs/gradients still record
  `xlsx_style_omitted`.
- DOCX multi-section layout phase 2 (round 62): `docx_to_ir` now emits
  `w:tbl` tables (including nested tables) and paragraph drawings in body
  order, so each section's tables and images stay on that section's IR page;
  PDF layout consumes `docx-sections` `cols` (`w:num`/`w:space`) for
  equal-width multi-column layout (1–4 columns), applies per-section
  `pg_mar` margins plus header/footer distances, renders running headers and
  footers per page by section type (`default`/`first`/`even`, skipping the
  auxiliary blocks from normal flow), and places referenced footnote,
  endnote, and comment text at the bottom of the referencing page.
  `pagella_ir::render_text_placeholders_for_page` expands
  `{{PAGE}}`/`{{NUMPAGES}}` in PPTX/EPUB/OFD output, and SEQ/DATE/IF fields
  are recognized as `{{FLD:...}}` tokens and round-trip through
  `w:fldSimple`.
- XLSX formula phase 2 (round 61): the formula engine now parses scientific
  notation (`1E3`, `1.5E-2`), cross-sheet references and ranges
  (`Sheet2!A1`, `'Sheet name'!A1`, `Sheet2!A1:A3`) with workbook-wide sheet
  value/formula tables and cross-sheet cycle detection, wildcard criteria
  (`*`, `?`, `~` escape, case-insensitive) in the COUNTIF/SUMIF family, and
  adds `SUMPRODUCT`, `IFS`, `XLOOKUP`, `DATE`, `YEAR`, `MONTH`, `DAY` (Excel
  1900 date serials; 55 functions total). Multi-sheet workbooks pre-collect
  raw sheet values/formulas before evaluation; single-sheet workbooks keep
  the single-parse path, and worksheet part paths resolve through
  `xl/_rels/workbook.xml.rels` (falling back to positional `sheetN.xml`).
  Array formulas, `TEXT`, and 3D sheet ranges remain unsupported and fall
  back to cached values/`#VALUE!`.
- XLSX round-trip metadata: XLSX cells now preserve formula definitions with
  cached/evaluated values, number-format styles (`xl/styles.xml` custom
  `numFmt`/`cellXfs`), freeze panes (`<pane>` attributes), row heights, and
  explicit `<rowBreaks>` through an optional `xlsx-meta:<sheet>` IR annotation
  (JSON); `ir_to_xlsx` writes them back while old IR without metadata still
  writes plain values. Display formatting is applied to evaluated formula
  results, and `t="str"` formula results read their cached `<v>` value.
- XLSX writing: `pagella_xlsx::write::ir_to_xlsx` rebuilds a SpreadsheetML
  package (workbook/styles/worksheets) from XLSX-style IR pages; `pagella
  convert -o out.xlsx`, `convert --list`, and `interop` `Format::Xlsx` writer
  are wired; values, inline text, merged ranges (per-cell `row_spans` via
  `decode_table_merges`), and column widths round-trip. XLSX/DOCX/PPTX table
  merge semantics now share the per-cell convention, so xlsx merges emit
  `<w:gridSpan>`/`<w:vMerge>` and `<a:tc gridSpan/rowSpan>`; formula cells
  write evaluated values (formula definitions are not stored in IR).
- DOCX/PPTX fidelity: `docx_to_ir` appends header/footer/footnote/endnote/
  comment text as IR blocks (visible in PDF/text extraction); DOCX and PPTX
  writers embed supplied image resources (`word/media/*`, `ppt/media/*`,
  relationships and `w:drawing`/`p:pic`) and report missing resources as
  `image_missing` conversion losses; `pptx_to_ir` preserves shape bounding
  boxes and table blocks.
- XLSX formula engine: string literals and text criteria (`COUNTIF(A1:A5,">2")`),
  absolute/mixed references (`$A$1`), `&` concatenation, scalar arguments in
  aggregate functions (`SUM(A1:A3,10)`), `SUMIFS`/`COUNTIFS`/`AVERAGEIFS`/
  `INDEX`/`MATCH`/`VLOOKUP`/`IFERROR`/`LEFT`/`RIGHT`/`MID`/`LEN`, explicit
  Excel error values (`#DIV/0!`, `#VALUE!`, `#N/A`, ...), shared-formula
  expansion in the XLSX reader, and raw numeric values for formatted cells.
- Oracle K7 external adoption: `pagella oracle run --suite <name> --cases <dir>
  --adapter <script> --golden <dir> [--json]` runs any external kernel script
  over a directory of cases, compares its `{"metrics":{...}}` JSON with golden
  artifacts and emits `pagella-oracle/report@1` reports (exit 0 pass / 3 fail /
  1 invalid adapter output or missing artifact). Toy kernel goldens live in
  `examples/toy-kernel/golden/`.

### Fixed

- XLSX drawing images and style-loss reporting: XLSX reading now resolves
  worksheet drawing relationships, parses `oneCellAnchor`/`twoCellAnchor`
  pictures and media bytes, emits IR `Image` blocks with `xl/media/*`
  resources, and `xlsx_to_ir_with_images` returns the media map for CLI
  conversion to PDF/PPTX/XLSX; `ir_to_xlsx_with_images` writes drawings,
  sheet/drawing relationships and media back. Unreferenced drawings and charts
  record explicit `xlsx_drawing_omitted`/`xlsx_chart_omitted` losses, and
  visual cell styles that cannot be rendered in flow formats record
  `xlsx_style_omitted` (while XLSX output preserves them via `xlsx-styles`).
- XLSX visual styles, conditional formatting, data validation and drawing
  losses: XLSX reading now preserves raw `xl/styles.xml` in an `xlsx-styles`
  annotation plus per-cell `style_id`, and keeps raw `conditionalFormatting`,
  `dataValidations`, and `autoFilter` fragments in `xlsx-meta`; `ir_to_xlsx`
  writes those back (fonts/bold/colors/fills/borders/alignment, dxfs, cell
  `s=` ids, validation/filter XML). Workbooks containing `xl/drawings/*`
  record an explicit `xlsx_drawing_omitted` `LossRecord` (and `xlsx_image_omitted`
  for standalone media) instead of silently dropping them.
- DOCX multi-section pagination and complex fields: `docx_to_ir` now splits
  body content into one IR page per `w:sectPr` section using each section's
  `w:pgSz` dimensions (portrait/landscape), and the PDF writer uses the
  `docx-sections` annotation's `pg_mar` values as per-page layout margins,
  replaces `{{FN/EN/CM}}`/`{{FLD:...}}` placeholders as before, and expands
  `{{PAGE}}`/`{{NUMPAGES}}` to the current page number and total page count.
  Complex fields (`w:fldChar`/`w:instrText` TOC/REF/HYPERLINK) are recognized
  as `{{FLD:...}}` tokens and round-trip through `w:fldSimple`.
- DOCX placeholder rendering and page setup: `pagella_ir::render_text_placeholders`
  now strips `{{FN/EN/CM:<id>}}` citation markers and expands
  `{{FLD:<kind>|<instr>|<display>}}` tokens to display text in the PDF, PPTX,
  EPUB, and OFD writers, so reference markers no longer leak as literals;
  simple TOC/REF/HYPERLINK fields and `w:hyperlink` relations round-trip as
  `w:fldSimple` (with percent-escaped payloads), and `docx-sections` now
  preserves per-section `w:pgSz`/`w:pgMar`/`w:cols` attributes (including
  landscape page size) when writing multi-section documents.
- DOCX references and multi-section structure: `docx_to_ir` now emits
  `{{FN:id}}`/`{{EN:id}}`/`{{CM:id}}` placeholders for footnote/endnote/comment
  references, stores footnote/comment id/author/date/initials in
  `docx-aux-info:<part>` annotations, and records section break positions plus
  original `[w:type, part]` header/footer references in a `docx-sections`
  annotation. `ir_to_docx_with_images` writes the reference runs back in place,
  emits paragraph-level `w:sectPr` for earlier sections and the final body
  `w:sectPr` with preserved `w:type` references, and groups footnote/comment
  paragraphs by id with author/date/initials attributes; old IR without these
  annotations keeps the previous single-section fallback.
- Large-file memory: `pagella text` streams spans to stdout instead of
  retaining all spans, PDF stream decoding takes ownership for unfiltered
  streams, PDF layout lines no longer allocate per-character glyph boxes, and
  the XLSX reader releases its XML DOM and moves grid values before building
  IR blocks. `bench_gate.py --scale` now records per-case RSS and enforces a
  default 300 MB peak threshold (`rss_peak_mb` 718.86 MB → 205.09 MB on the
  100 MB PDF / 100k-row XLSX workloads).
- DOCX/PPTX auxiliary structure and picture readback: DOCX auxiliary paragraphs
  now carry optional `docx-aux:<part>` source markers in IR annotations;
  `ir_to_docx_with_images` writes them back to `word/header*.xml`,
  `footer*.xml`, `footnotes.xml`, `endnotes.xml`, and `comments.xml` with
  relationships and `sectPr` references (body no longer duplicates helper text)
  and preserves `{{PAGE}}`/`{{NUMPAGES}}` fields as `w:fldSimple`; `pptx_to_ir`
  parses `p:pic` blips/relationships/media into `Image` blocks and document
  resources (`ppt/media/*`) with bbox and alt text.
- CLI/docs contract drift: `pagella interop --matrix` without `--json` now prints
  a human summary (`interop matrix: N sources, M cells, P pass, F fail`) instead
  of failing on a missing `metrics` field; `pagella convert` rejects unknown
  output extensions (for example `.xlsx`) with a usage error instead of
  silently writing PDF bytes; README/CHANGELOG/format matrix/CLI schema and
  documented counts were aligned with the 1.0.0 implementation, and
  `scripts/verify_claims.sh` now gates these contracts.
- DOCX/PPTX writing: table cells are populated from the text blocks that
  follow a table in the IR (tab-separated spreadsheet rows or row-major cell
  text skipping vertical-merge continuations). The placeholder `R{row}C{col}`
  cells and duplicated loose paragraphs are gone; empty tables stay empty.

- PDF writing: characters missing from the embedded font now get unique
  placeholder glyphs and correct ToUnicode mappings instead of collapsing onto
  gid 0 (which made `pagella text` return the first missing character for every
  missing glyph). `pagella convert --font <ttf|otf>` embeds a caller-supplied
  font for full CJK glyph coverage.

## [1.0.0] - 2026-12-31

Pagella 1.0.0：无界面的 Office 文件内核 + K7 判据套件。统一 docx / xlsx / pptx / ofd / pdf / epub 与旧版 Office、WPS、CAJ 的语义（`doc-ir` v1）与度量排版，中文原生（clreq、公文版式、国密签章），可解析可逆向；对外提供可复跑的等价判据（`pagella-oracle/report@1`）。

主要能力：

- 格式读写：DOCX / XLSX / PPTX / EPUB / OFD / PDF / XLS / DOC / PPT / UOF / WPS / CEB / CEBX / SEP / CAJ / KDH / TXT 读取与转换，DOCX / PPTX / OFD / EPUB / PDF / UOF / WPS 写入（XLSX 写入尚未实现）。
- PDF：解析、渲染（栅格化、diff）、写入/编辑、AcroForm 表单、PAdES/国密签章、校验（PDF/A、PDF/UA、PDF/X）。
- 排版：clreq 中文排版（禁则、挤压、竖排、ruby）、公文版式模板、CJK 字体度量与回退、OMML/LaTeX 公式。
- 国密与签章：SM2 / SM3 / SM4、CMS、OFD 签章与验签、RFC 3161 时间戳。
- 文档理解：OCR（版式、表格、公式）、发票/证照字段抽取。
- 判据与工程：`doc-ir` v1、交换矩阵、oracle 报告/差异、bench、单二进制 CLI（26 命令）、`serve` HTTP/JSON + MCP、WASM 导出。

### Added

#### CLI 与核心


- `pagella` CLI skeleton with `--version`, `--help`, per-command help, and the
  exit-code contract (0 success / 1 runtime / 2 usage / 3 validation).
- `pagella bench --suite smoke --json` benchmark harness with machine info,
  metrics, and case results (`pagella.bench/v1` schema).
- M1: color spaces (Gray/RGB/CMYK/ICCBased/Indexed/Separation/DeviceN,
  CalGray/CalRGB/Lab, ICC matrix-shaper profiles with Bradford adaptation,
  shared by content fills, shadings, and images) and
  shadings Type 1–7 (function, axial, radial, free-form/lattice/Coons/tensor
  mesh patches), tiling patterns, and image decoding with SMask masks.
- AcroForm multi-select choice filling (`/V` arrays and `/I` indices).
- AcroForm rich-text fields write escaped `/RV` XHTML alongside `/V`.
- Embedded file attachments: add/list/remove APIs and `edit` ops `attach`/`detach`.
- AcroForm rotated widget appearances via `/MK /R` (BBox + Form `/Matrix`).
- AcroForm `/Q` alignment with inherited quadding and Helvetica/`/Widths` measurement.
- Write: add visual text-block cover rectangle helper.
- Write: add byte-level text replacement for simple unfiltered content streams.
- Write/CLI: estimate replacement overflow and reject with `--reflow error`.
- CLI: shrink-to-fit mode for overflowing text replacements.
- CLI: deterministic random edit-operation robustness test.
- Write: PAdES DSS validation-data streams and VRI.
- CLI: local HTTP/JSON service with MCP-style tool adapter.
- CLI: CycloneDX SBOM generation from Cargo.lock.
- Write: emit Tc/Tz from IR tracking and horizontal scale.
- CLI: pagella diff --regions and --heatmap outputs.
- CLI: pagella diff --json emits pagella.diff/v1 report.
- CLI: add pagella info with pagella.info/v1 JSON output.
- Write: XMP summary helper and pagella info XMP fields.
- CLI: pagella tag and edit accept --password.
- CLI: pagella serve --token enforces Bearer authentication.
- CLI: pagella info reports annotation count and outline presence.
- CLI: configurable diff --region-gap for region merging.



#### 格式读写（DOCX / XLSX / PPTX / EPUB / OFD / 旧版 Office / 国产格式）


- M0 workspace skeleton: 11 crates (`pagella-ir`, `pagella-pdf`,
  `pagella-ofd`, `pagella-docx`, `pagella-epub`, `pagella-typeset`,
  `pagella-understand`, `pagella-write`, `pagella-render`, `pagella-bench`,
  `pagella-cli`).
- DOCX: added OPC package reader and basic paragraph-to-IR conversion with ZIP/XML error handling.
- DOCX: added docDefaults/style/direct run property inheritance for font size, color, and font family in IR conversion.
- DOCX: added numbering.xml parsing with decimal and bullet list prefixes in IR conversion.
- DOCX: preserved per-run font size, color, and font family across mixed runs in one paragraph.
- DOCX: resolved style basedOn chains for run properties and inherited numbering.
- DOCX: resolved word/theme/theme1.xml major/minor fonts from rFonts theme attributes.
- DOCX: added multilevel list placeholder numbering with letter/Roman formats and deeper-level resets.
- DOCX: converted drawing/pict image relationships into IR image blocks with alt text.
- DOCX: converted w:tbl tables to IR Table blocks with gridSpan column counts and cell text blocks.
- DOCX: read header, footer, footnote, endnote, and comment parts with paragraph text extraction.
- DOCX: converted inline/display OMML formulas into IR Formula blocks with raw markup.
- DOCX: added `docx_to_ir_with_warnings` diagnostics for unknown body and run elements.
- OFD: parsed PageArea/PhysicalBox page dimensions and TextObject FillColor.
- EPUB: flattened nested block containers and converted img elements to IR image resources with alt text.
- EPUB: converted HTML tables with colspan column counts and cell text blocks.
- DOCX: read word/media binary parts and embed DOCX images in CLI conversion.
- DOCX: extracted text box (`w:txbxContent`) paragraphs without duplicating outer paragraph text.
- IR/EPUB: preserve HTML table row spans in IR.
- DOCX: preserve vertical cell merges in IR row spans.
- IR/DOCX: preserve table column widths from tblGrid.
- Oracle: add JSON artifact adapters for docx/xlsx/pptx office suites.
- Oracle: structured docx/xlsx/pptx diff comparators and CLI diff subcommand.
- Docs: ADR 0010–0012 for XLSX core scope, oracle schemas and PDF/UA/DSS.
- DOCX: minimal IR-to-DOCX writer with tables, vMerge and formulas; convert can emit .docx.
- DOCX: nested table reading with per-cell text deduplication.
- EPUB: nested table reading with per-cell text deduplication.
- EPUB: per-cell CSS styling and inline XHTML <style> rules.
- DOCX: use wp:extent to size image blocks.
- DOCX: parse VML shape style lengths for picture dimensions.
- PPTX: new pagella-pptx crate writes minimal PresentationML slides; convert emits .pptx.
- CLI: `pagella reverse inspect` reports encryption/permissions (PDF) and structure (OFD).
- CFB: new pagella-cfb crate reads OLE Compound File containers (FAT/DIFAT/MiniFAT).
- Legacy Office: pagella-xls (BIFF8), pagella-doc (Word97 FIB/CLX), pagella-ppt (PowerPoint97 text atoms) readers; convert supports xls/doc/ppt.
- EPUB: read manifest image bytes and embed EPUB images in CLI conversion.
- OFD: read MultiMedia image bytes and embed OFD images in CLI conversion.
- CLI: added end-to-end test for DOCX media image embedding in `convert`.
- EPUB: added container/OPF package parsing (metadata, manifest, spine) and basic XHTML-to-IR page conversion.
- EPUB: added EPUB3 nav and EPUB2 NCX table-of-contents parsing with nesting depth.
- EPUB: added minimal CSS rule/inline style application to XHTML IR blocks.
- OFD: added package parsing (OFD/Document/Content/fonts/signatures) and basic text/image content-to-IR conversion.
- CLI: added `convert <in> -o <out.pdf>` for DOCX, EPUB, and OFD inputs.



#### PDF 读写、渲染与校验


- `cargo-fuzz` targets: `pdf_lexer`, `pdf_page_tree`, `pdf_content`, `ir`.
- M1: PDF 1.4–1.7 parsing (classic/xref streams, object streams, incremental
  updates, standard security handler including AES), filters (Flate, LZW,
  ASCII85/Hex, RunLength, CCITT Group 3/4, JBIG2, JPX, predictors) and page
  tree traversal in `pagella-pdf`.
- M1 preview documentation and benchmark baselines updated for `pdf-render`
  (67 cases, p95 within gate) and full pdf.js corpus regression.
- M1: pure-Rust baseline JPEG encoder (`render --format jpeg --quality`).
- Renderer: transparency group Form `/BBox` clipping.
- Renderer: knockout transparency group path fills reset against the group backdrop.
- Renderer: knockout transparency group images reset against the group backdrop.
- Renderer: non-isolated transparency groups composite directly against the page backdrop.
- PDF/UA validation: structure-tree `/S`, `/P`, cycle, RoleMap, MCR/OBJR and `/Tabs` checks.
- PDF/A validation: resource color spaces (ICCBased, Indexed, Separation, DeviceN, device RGB/CMYK output-intent matching).
- PDF/A validation: content-stream device color operators with recursive Form XObject scanning.
- PDF/A validation: tiling pattern streams and pattern/shading color spaces.
- PDF/A validation: ExtGState soft-mask group resources and content.
- PDF/A validation: inline image `/CS` color spaces.
- PDF/A validation: resource color space aliases and nested Indexed base spaces.
- PDF/A validation: ExtGState blend modes, alpha ranges, and soft-mask structure.
- PDF/A validation: page, Form XObject, and soft-mask transparency group structure.
- PDF/UA validation: annotation `/Contents` or `/Alt` descriptions and widget `/TU` inheritance.
- PDF/UA validation: Figure `/Alt` or `/ActualText` requirement.
- PDF/UA validation: List/LI and LBody requirements.
- PDF/UA validation: structure types must be standard or mapped through RoleMap.
- PDF/A validation: XMP metadata PDF/A identification warning; fixed XMP magic window length check.
- PDF/A validation: reject embedded JavaScript actions across all objects.
- PDF/A validation: also reject Launch, Sound, Movie, ResetForm, and ImportData actions.
- PDF/A validation: annotation dictionary/subtype checks and missing normal appearance warning.
- Document IR: added `pagella-pdf::pdf_to_ir` converting text spans into IR blocks, lines, glyphs, and resource references with page rotation handling.
- Document IR: `pdf_to_ir` now also converts page annotations with rects, contents, alt text, and widget parent titles.
- Write: added `ir_to_pdf_with_images` embedding JPEG and 8-bit PNG images as PDF XObjects.
- CLI: expose `replace_text` edit operation for simple PDF text replacement.
- Write/CLI: remove text from simple PDF content streams via `remove_text`.
- Write: render inline color runs in rich-text form field appearances.
- Write: automatic PDF/UA structure-tree tagging.
- CLI: `pagella tag` command for PDF/UA tagging.
- PDF: fallback rendering for Ink annotations.
- Render: shared blend-run hot loop with backend detection.
- Render: PNG gray+alpha and RGBA decode composited over white.
- Render: palette (color type 3) PNG decode via PLTE.
- Render: diff regions and ASCII heatmap helpers.
- Write: MCID marked-content references and ParentTree entries in PDF/UA tagging.
- PDF: BDC/BMC/EMC content-operator handling with MCID callbacks.
- PDF: MP/DP point-marked content and BX/EX compatibility section operators.
- PDF: Type3 metrics (d0/d1) and flatness/rendering-intent (i/ri) operators.
- Serve: add pdf_text MCP tool returning pagella.text/v1 spans.
- Write: set /Tabs /S on annotated pages during PDF/UA tagging.
- Validate: check PDF/UA ParentTree /Nums shape and ParentTreeNextKey.
- Validate: check PAdES DSS certificate streams and /VRI coverage.
- Render: sub-byte (1/2/4-bit) palette PNG decoding.
- Scripts: corpus anonymize script stripping PDF metadata and XMP.
- CLI: pagella validate accepts --password for encrypted PDFs.
- CLI: pagella validate --json emits pagella.validate/v1.
- Validate: PDF/A XMP part/conformance value checks.
- Render/CLI: diff difference-mask PNG output via --mask.
- Render: SSIM fallback for images smaller than one 8x8 window.
- CLI: validate diff --min-ssim is finite and within 0..=1.
- Write: extract xmp:CreatorTool and pdf:Producer in XMP summaries.
- Write: added basic Helvetica IR-to-PDF serialization.
- Write: added greedy Latin wrapping with hyphenation and page pagination for IR-to-PDF output.



#### 排版、公式与字体


- M1: content-stream interpreter (paths, graphics state, text, XObjects, forms,
  images, marked content, patterns, shadings, ExtGState, transparency alpha,
  all 16 PDF blend modes from `/BM`, Alpha/Luminosity soft masks from
  `/SMask`, and transparency-group Form XObjects)
  and font pipeline: Type1/CFF/TrueType/Type0/CIDFont, Encodings, ToUnicode,
  embedded CMaps, predefined Unicode/GBK/Shift-JIS/Big5/EUC-KR/UHC CMaps,
  vertical writing
  metrics and glyph outlines.
- M2: PDF writer (`pagella-write`) with object serialization, classic xref
  rebuild, object-stream (`/ObjStm`) + xref-stream (`/Type /XRef`) writing,
  byte-preserving incremental save preserving `/Prev` chains, and
  `pagella edit --ops` metadata (`/Info`), page-rotation, and page
  reorder/delete updates, plus `pagella merge`, `pagella split`, and
  `pagella validate --profile pdfa|pdfua|signature|basic` structural checks,
  coordinate-bearing text extraction (`pagella-pdf::text_extract`), and
  AcroForm field reading plus text, checkbox, radio, and choice filling with
  generated appearances and `/DR` `/DA` font reuse, and page insertion from
  another PDF via `pagella edit` `insert` operations, and annotation
  add/update/delete (`highlight`, `text`, `free_text`, `stamp`) with appearances,
  `pagella sign` detached CMS (RSA SHA-256) signing with ByteRange patching,
  hex-string PDF object serialization, XMP metadata read/update/remove via
  `pagella edit` `xmp` / `remove_xmp`, and cryptographic detached CMS
  verification in `pagella validate --profile signature` (RSA PKCS#1 v1.5,
  SHA-256, `/ByteRange` offset/length pairs), and raw 8-bit RGB render
  output via `pagella render --format raw`, and inherited AcroForm field
  flags/options/default-appearance resolution, and `pagella text` extraction
  (`--json` emits `pagella.text/v1` spans with coordinates), including text
  from annotation appearance streams and logical Type 3 glyph text (without
  rendering fallback glyphs), plus page content additions for Helvetica text
  blocks and raw RGB image XObjects (`edit` ops `text_block`/`image`).
- PDF/A validation: OutputIntent structure/profile checks and recursive Form XObject font checks.
- AcroForm inherited `/DR /Font` lookup across parent fields.
- Vertical writing: Tz applies to glyph horizontal scale only, with regression coverage for vertical advances and TJ offsets.
- Document IR: added `docs/ir.md` pre-freeze spec and extended `pagella-ir` with lines, glyphs, styles, font metrics, formula nodes, annotations, and resource references.
- Document IR: FormulaNode gained optional raw source markup.
- Write: added `ir_to_pdf_with_font_and_images` combining subset font embedding with image XObjects.
- Typeset: added greedy and simplified Knuth-Plass line breaking with configurable kinsoku and first-line indent.
- Typeset: added punctuation compression, CJK-Latin spacing insertion, and line justification spacing.
- Typeset: added LaTeX math subset parser into the same formula tree.
- Typeset: add LaTeX matrix/pmatrix/bmatrix environments mapped to Matrix/Delimiter nodes.
- Typeset: add baseline-relative formula metrics measurement (`MathMetrics`, `measure_math`).
- Typeset: add inline formula line-box metrics (`inline_line_metrics`, `InlineLineMetrics`).
- Typeset: add document grid snapping and widow/orphan page-break adjustment.
- Typeset: add fixed/multiple/at-least line spacing resolution and digit-unit spacing insertion.
- Typeset: add clreq baseline geometric integration tests for kinsoku, punctuation, spacing, grid, widow/orphan.
- Bench: added `typeset` suite with 8 clreq/formula cases and a passing suite test.
- Write: render Formula IR blocks as text and stroked-line PDF content primitives.
- Typeset: render tall formula delimiters as stretchy vector line segments.
- Typeset: add punctuation-compressed justification widths and mixed justification helper.
- Typeset: apply hanging punctuation offset to trailing line units.
- Typeset: add vertical column line breaking by column height.
- CLI: add `pagella math <expr>` for LaTeX/OMML formula PDF output.
- Typeset: add common unit/quantifier tokens and extended digit-unit spacing.
- Typeset: add dictionary segmentation and word-aware line breaking helpers.
- Typeset: add CJK metrics license classification and audit helpers.
- Write: add bold/italic font variants for rich-text form appearances.
- Typeset/Write: parse inline formulas and expand real text line boxes.
- Write: draw inline formulas as PDF primitives instead of literal dollar text.
- Bench: add 100 generated CJK line-breaking cases to typeset suite.
- Typeset: read normalized metrics from real TrueType font files.
- Typeset: vertical glyph placement with rotation and baselines.
- Write: vertical PDF text matrices for rotated glyphs.
- Typeset: real CJK font metric verification with OFL fixture.
- Write: CFF (OTTO) font embedding via CIDFontType0 and FontFile3.
- Typeset: open-font substitution mapping and line-break compatibility check.
- Typeset: LaTeX \left...\right delimiters and \text groups.
- Typeset: named LaTeX delimiters in \left...\right.
- Assets: self-developed 6660-document Chinese corpus, stroke-based TrueType font, and self-authored truth harness.
- Write: added `ir_to_pdf_with_font` with TrueType glyf/loca subsetting and Type0/Identity-H font embedding.



#### 国密与签章


- CI workflows for fmt, clippy, test, cross-platform build, wasm32 check,
  cargo-deny, coverage, bench artifact, nightly fuzzing, and tagged releases.
- M1: `pagella render` scanline canvas, anti-aliased fills/strokes, clipping,
  Gouraud mesh rasterization, text rendering with embedded/fallback glyphs,
  image compositing, and PNG output; corpus benchmark, pixel-diff/SSIM tooling
  and wasm32/quality gates in `pagella-render`.
- PAdES signing: optional SHA-512 CMS digest via `sign_pdf_with_digest` and `pagella sign --digest`.
- PAdES signing: RSASSA-PSS with SHA-256/SHA-512 via `sign_pdf_pss_with_digest` and `pagella sign --pss`.
- CLI: pagella merge, split and sign accept --password.
- GM: new pagella-gm crate with self-developed SM3 hash and SM4 (ECB/CBC/CTR) standard vectors.
- GM: self-developed SM2 curve, keygen, SM3-ZA sign/verify, KDF and C1C3C2 encryption with standard vector tests.
- TSA: new pagella-tsa crate parsing/encoding RFC 3161 TimeStampReq/Resp/Token/TSTInfo DER.
- CLI: `pagella gm sm3|sm2-keygen|sm2-sign|sm2-verify|tsa-parse` subcommands.
- GM: detached CMS build/verify, self-signed SM2 X.509, PDF `sign --gm`, and `validate --profile gm`.



#### 文档理解与 OCR


- PDF/UA validation: Table row and TR cell requirements.
- PDF/UA validation: TH `/A` table scope attribute requirement.
- Understand: added OCR page/block/line source model with OCR-to-IR conversion.
- Typeset: added OMML parser producing a formula layout tree (fractions, radicals, scripts, n-ary, matrices, delimiters, functions).
- Typeset: add normalized CJK font metrics reference table with aliases and fallback.
- Typeset: add hanging punctuation offsets and equal-width column layout interface.
- Typeset: add formula layout primitives (`FormulaDrawOp`, `FormulaLayout`, `layout_math`).
- Typeset: add 100 generated formula structural cases covering trees, metrics, and layout primitives.
- Typeset: add multi-line formula block layout with alignment and numbering.
- Understand: add scan preprocessing (grayscale, Otsu binarization, median denoise, skew estimation).
- Understand: add shadow removal, grayscale rotation, and deskew wrapper.
- Understand: add symmetric int8/int4 weight quantize/dequantize helpers with packed nibbles.
- Understand: add OCR reading-order helpers for horizontal, multi-column, and vertical-RTL layouts.
- Understand: add OCR table structure recognition from positioned text lines.
- Understand: add pure-Rust dense tensor primitives (matmul, relu, argmax, softmax).
- Understand: add OCR layout region classification (header/footer/watermark/body kinds).
- Understand: add model manifest parsing, SHA-256 verification, and local cache installation helpers.
- Understand: add OCR page Markdown export with formula/image/table and optional bbox comments.
- Understand: add OCR benchmark metrics (CER, table cells, formula match, pages/s).
- Understand: add minimal GGUF v3 single-tensor F32 reader/writer with alignment checks.
- Understand: add ink connected-component detection and horizontal line grouping helpers.
- Understand: add heuristic linear formula to LaTeX normalization for OCR formula blocks.
- Understand: infer table row/column spans from OCR cell bounding boxes.
- Understand: expose recognized OCR table cells as IR text blocks.
- Understand/CLI: fetch model sources over plain HTTP with redirect and size limits.
- Understand: detect reading-order columns from OCR block x-intervals.
- Understand: add multi-tensor F32 GGUF read/write support.
- Understand: read and write GGUF string metadata alongside tensors.
- Understand: add Q8_0-style quantized int8 GGUF tensor codec.
- Understand: execute small feed-forward tensor graphs.
- CLI: derive OCR Markdown from embedded PDF text when no recognition model is available.
- CLI: convert PDF embedded text through the OCR-to-IR pipeline.
- Bench: add synthetic OCR suite with CER, throughput, layout, table, and fixture cases.
- CLI: verify OCR benchmark suite JSON report.
- CLI: verify cached model hashes and print model licenses.
- Understand: build executable model graphs from GGUF weights.
- CLI: inspect cached GGUF model tensors and metadata.
- Understand: ignore image blocks when detecting text columns.
- Oracle: render reproducible baseline tables from reports.
- Understand: multi-tensor Q8_0 GGUF and dequantized model graph.
- Understand: sigmoid and broadcast multiply tensor graph nodes.
- Bench: refresh score table for all registered suites.
- Docs: ADR 0003–0008 for FFI, rasterizer, hayro, models, fonts and WASM.
- Typeset: expanded LaTeX math symbol table.
- Models: unified F32/Q8_0 GGUF inspection for pagella models inspect.
- Math: matrix cell centering covered by layout test.
- CLI: pagella ocr --json emits pagella.ocr/v1.
- Docs: quickstart covers validate/ocr JSON and serve token options.
- IR: `doc-ir` v1 schema version, SourceFormat/LossRecord, DocReader/DocWriter contracts and PDF round-trip.
- CLI: add `pagella ocr <ocr.json> -o out.md` JSON fixture to Markdown path.
- CLI: add `pagella convert <ocr.json> -o out.pdf` OCR fixture to IR to PDF path.
- CLI: wire `pagella models pull <name>` with manifest source, SHA-256 verification, and cache installation.



#### 语料与真值


- `pagella-corpus` manifest tooling (`verify`, `add`, `scan`, `stats`) and the
  corpus manifest v0.
- Oracle: add pagella-oracle crate, report schema, smoke suite, and CLI commands.
- Oracle: add corpus verification script and oracle documentation.
- Oracle: add script-backed adapters and Windows Office oracle scripts.
- Corpus: provenance governance audit and separate oracle manifest.
- Docs: docs/spec 8 specs (incl. oracle-kit), provenance/reverse-formats, goal gate U1–U7, cleanroom check, oracle sensitivity script.



#### 文档、门禁与工程


- Repository documents: README, CONTRIBUTING, SECURITY, CODE_OF_CONDUCT,
  architecture notes, ADRs, `deny.toml`, and license allowlist.
- Document IR: added five golden snapshot fixtures and a snapshot test harness under `crates/pagella-ir/tests`.
- Docs: added document IR v1 freeze review with golden snapshot hashes and post-freeze rules.
- Docs: GitHub Pages site skeleton and quickstart.
- Docs: first competitive and benchmark review snapshot.
- Write: specific unsupported-image diagnostics for GIF and EMF.
- Scripts: curl|sh installer for release binaries.
- Document IR: Style now carries line_height, text_align, and text_indent.
- Repository documentation completed against the sopbook standard: 20-section
  bilingual README, THIRD-PARTY.md, docs/api.md, docs/naming.md,
  docs/release.md, GitHub issue/PR templates, and bilingual repo metadata.
