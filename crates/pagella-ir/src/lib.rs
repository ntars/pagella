//! Pagella document IR — `doc-ir` v1 (frozen).
//!
//! The unified document model that all Pagella readers and writers compile
//! against. `Document` carries pages, blocks, lines, glyphs, styles,
//! formulas, tables, annotations, resources, plus a `SourceFormat` and a
//! `ConversionLoss` list so round-trip fidelity is auditable.
//!
//! The reader/writer contract (`DocReader`/`DocWriter` in [`crate::spec`])
//! makes every supported format a first-class citizen of `pagella convert`
//! and the `pagella interop --matrix` exchange matrix.

#![forbid(unsafe_code)]

pub mod source;
pub mod spec;

/// Schema version of the IR wire schema. Bumped only by an explicit ADR
/// once `doc-ir` v1 is frozen.
pub const IR_SCHEMA_VERSION: u32 = 1;

/// Human-readable status of the IR crate.
pub const IR_STATUS: &str = "v1 frozen (2026-12-24)";

/// Magic prefix for the M0 binary skeleton decoder.
pub const SKELETON_MAGIC: &[u8; 4] = b"PGIR";

/// Maximum number of pages accepted by the skeleton decoder.
pub const MAX_SKELETON_PAGES: usize = 1024;

/// A point in page space, origin at the top-left, y grows downward.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    /// Horizontal coordinate.
    pub x: f64,
    /// Vertical coordinate.
    pub y: f64,
}

/// An axis-aligned rectangle in page space.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
}

impl Rect {
    /// Creates a rectangle from origin and size.
    #[must_use]
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Returns `true` when the rectangle has no positive area.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }
}

/// A document is an ordered list of pages plus document-wide resources and
/// annotations. Coordinates use a top-left origin with `y` growing downward.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Document {
    /// Pages in physical page order.
    pub pages: Vec<Page>,
    /// Document-wide resource table referenced by blocks and glyphs.
    pub resources: Vec<ResourceRef>,
    /// Annotations anchored to pages.
    pub annotations: Vec<Annotation>,
    /// Origin format of the content (used for routing and metrics).
    pub source_format: source::SourceFormat,
    /// Conversion losses incurred when mapping into the IR.
    pub losses: source::ConversionLoss,
}

/// A single page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    /// Page width in points.
    pub width: f64,
    /// Page height in points.
    pub height: f64,
    /// Top-level blocks.
    pub blocks: Vec<Block>,
    /// Reading-order indexes into `blocks`; empty means physical order.
    pub reading_order: Vec<u32>,
}

/// A top-level content block.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Block {
    /// Bounding box in page space.
    pub bbox: Rect,
    /// Block payload.
    pub kind: BlockKind,
    /// Text lines when the block carries text.
    pub lines: Vec<Line>,
    /// Reading-order rank within its page.
    pub reading_order: u32,
}

/// A line of text inside a block.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Line {
    /// Line bounding box in page space.
    pub bbox: Rect,
    /// Baseline `y` coordinate.
    pub baseline: f64,
    /// Glyphs in visual order.
    pub glyphs: Vec<Glyph>,
    /// Unicode text reconstructed from glyphs.
    pub text: String,
    /// Resolved run style for the line.
    pub style: Style,
}

/// A single positioned glyph.
#[derive(Debug, Clone, PartialEq)]
pub struct Glyph {
    /// Tight glyph bounding box in page space.
    pub bbox: Rect,
    /// Pen origin before advance.
    pub origin: Point,
    /// Unicode character, or a private-use placeholder when unmapped.
    pub character: char,
    /// Horizontal or vertical advance in page units.
    pub advance: f64,
    /// Resource reference for the font used by this glyph.
    pub resource: Option<ResourceRef>,
}

impl Default for Glyph {
    fn default() -> Self {
        Self {
            bbox: Rect::default(),
            origin: Point::default(),
            character: '\0',
            advance: 0.0,
            resource: None,
        }
    }
}

/// Text style attached to a line or run.
#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    /// Optional font resource reference.
    pub font: Option<ResourceRef>,
    /// Font size in page units.
    pub font_size: f64,
    /// Fill color.
    pub color: Color,
    /// Extra letter spacing in page units.
    pub tracking: f64,
    /// Horizontal glyph scale, `1.0` for normal width.
    pub horizontal_scale: f64,
    /// Line height as a multiple of `font_size` (`1.2` default).
    pub line_height: f64,
    /// Horizontal alignment for the line.
    pub text_align: TextAlign,
    /// First-line indentation in page units.
    pub text_indent: f64,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            font: None,
            font_size: 12.0,
            color: Color::default(),
            tracking: 0.0,
            horizontal_scale: 1.0,
            line_height: 1.2,
            text_align: TextAlign::Left,
            text_indent: 0.0,
        }
    }
}

/// Horizontal text alignment in the IR model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextAlign {
    /// Left-aligned.
    #[default]
    Left,
    /// Centered.
    Center,
    /// Right-aligned.
    Right,
    /// Justified.
    Justify,
}

/// Device RGB color components in `0..=1`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Color {
    /// Red component.
    pub red: f64,
    /// Green component.
    pub green: f64,
    /// Blue component.
    pub blue: f64,
}

/// Font metrics needed for layout and line breaking.
#[derive(Debug, Clone, PartialEq)]
pub struct FontMetrics {
    /// Font family name.
    pub family: String,
    /// Ascender in page units at 1 em.
    pub ascent: f64,
    /// Descender (non-positive) in page units at 1 em.
    pub descent: f64,
    /// Recommended line gap in page units at 1 em.
    pub line_gap: f64,
    /// Units per em used by the source font.
    pub units_per_em: f64,
    /// Advance for an unmapped or default glyph.
    pub default_advance: f64,
    /// Full-width advance for CJK glyphs, when known.
    pub full_width_advance: Option<f64>,
}

impl Default for FontMetrics {
    fn default() -> Self {
        Self {
            family: String::new(),
            ascent: 0.8,
            descent: -0.2,
            line_gap: 0.0,
            units_per_em: 1000.0,
            default_advance: 0.5,
            full_width_advance: None,
        }
    }
}

/// Resource category in the IR resource table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResourceKind {
    /// Font program or font dictionary.
    Font,
    /// Raster or vector image.
    Image,
    /// Reusable form XObject or page fragment.
    Form,
    /// Color space or color profile.
    ColorSpace,
    /// Any other resource.
    #[default]
    Other,
}

/// Reference to a resource by stable name and category.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResourceRef {
    /// Resource category.
    pub kind: ResourceKind,
    /// Resource name within the document resource table.
    pub name: String,
}

/// A structured formula payload.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FormulaNode {
    /// Linearized formula text.
    pub text: String,
    /// Whether the formula is displayed as a block.
    pub display: bool,
    /// Source representation of the formula.
    pub source: FormulaSource,
    /// Optional raw source markup (for example the original OMML XML).
    pub raw: Option<String>,
}

/// Where a formula's source markup came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FormulaSource {
    /// Unicode math or plain text.
    #[default]
    UnicodeMath,
    /// Office Math Markup Language preserved as text.
    Omml,
    /// Unknown or opaque source.
    Unknown,
}

/// Annotation category carried by the IR.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnnotationKind {
    /// Hyperlink.
    Link,
    /// Sticky note or comment.
    Note,
    /// Text highlight or markup.
    Highlight,
    /// Form field widget.
    FormField,
    /// Any other annotation.
    #[default]
    Other,
}

/// An annotation anchored to a page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Annotation {
    /// Zero-based page index.
    pub page: usize,
    /// Annotation category.
    pub kind: AnnotationKind,
    /// Annotation rectangle in page space.
    pub rect: Rect,
    /// Visible text or descriptive contents.
    pub contents: String,
    /// Alternative text for non-textual annotations.
    pub alt: Option<String>,
    /// Optional related block index on the page.
    pub block: Option<u32>,
    /// Optional resource reference owned by the annotation.
    pub resource: Option<ResourceRef>,
}

/// The kind of a block.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum BlockKind {
    /// Not yet classified.
    #[default]
    Unknown,
    /// Plain text content.
    Text(String),
    /// Placed image.
    Image {
        /// Image resource reference.
        resource: Option<ResourceRef>,
        /// Alternative text retained from the source document.
        alt: Option<String>,
    },
    /// Structured formula node.
    Formula(FormulaNode),
    /// Table block with row and column counts.
    Table {
        /// Number of rows.
        rows: usize,
        /// Number of columns.
        columns: usize,
        /// Row span per source cell; `0` marks a vertically merged continuation cell.
        row_spans: Vec<usize>,
        /// Source column widths in points when available.
        column_widths: Vec<f64>,
    },
}

/// Errors returned by the IR skeleton decoder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IrError {
    /// Input ended before a complete value could be read.
    UnexpectedEof,
    /// The magic prefix did not match [`SKELETON_MAGIC`].
    BadMagic,
    /// The page count exceeds [`MAX_SKELETON_PAGES`].
    TooManyPages,
    /// A coordinate was not finite.
    NonFinite,
    /// Any other decoder or conversion error.
    Other(String),
}

impl core::fmt::Display for IrError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::UnexpectedEof => f.write_str("unexpected end of IR skeleton input"),
            Self::BadMagic => f.write_str("bad IR skeleton magic"),
            Self::TooManyPages => f.write_str("too many pages in IR skeleton"),
            Self::NonFinite => f.write_str("non-finite coordinate in IR skeleton"),
            Self::Other(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for IrError {}

fn read_u16(input: &[u8], pos: &mut usize) -> Result<u16, IrError> {
    let end = pos.checked_add(2).ok_or(IrError::UnexpectedEof)?;
    let bytes: [u8; 2] = input
        .get(*pos..end)
        .ok_or(IrError::UnexpectedEof)?
        .try_into()
        .map_err(|_| IrError::UnexpectedEof)?;
    *pos = end;
    Ok(u16::from_le_bytes(bytes))
}

fn read_f32(input: &[u8], pos: &mut usize) -> Result<f32, IrError> {
    let end = pos.checked_add(4).ok_or(IrError::UnexpectedEof)?;
    let bytes: [u8; 4] = input
        .get(*pos..end)
        .ok_or(IrError::UnexpectedEof)?
        .try_into()
        .map_err(|_| IrError::UnexpectedEof)?;
    *pos = end;
    let value = f32::from_le_bytes(bytes);
    if !value.is_finite() {
        return Err(IrError::NonFinite);
    }
    Ok(value)
}

/// Decodes the M0 IR binary skeleton.
///
/// Layout: `PGIR` magic, `u16` page count, then for each page two `f32`
/// values (width, height). Trailing bytes are ignored. This function is
/// total: any byte slice either decodes or returns an [`IrError`].
pub fn decode_skeleton(input: &[u8]) -> Result<Document, IrError> {
    if input.get(..4) != Some(SKELETON_MAGIC.as_slice()) {
        return Err(IrError::BadMagic);
    }
    let mut pos = 4usize;
    let count = usize::from(read_u16(input, &mut pos)?);
    if count > MAX_SKELETON_PAGES {
        return Err(IrError::TooManyPages);
    }
    let mut pages = Vec::with_capacity(count);
    for _ in 0..count {
        let width = f64::from(read_f32(input, &mut pos)?);
        let height = f64::from(read_f32(input, &mut pos)?);
        pages.push(Page {
            width,
            height,
            blocks: Vec::new(),
            reading_order: Vec::new(),
        });
    }
    Ok(Document {
        pages,
        resources: Vec::new(),
        annotations: Vec::new(),
        source_format: source::SourceFormat::Unknown,
        losses: source::ConversionLoss::default(),
    })
}

/// Encodes the M0 IR binary skeleton (inverse of [`decode_skeleton`]).
#[must_use]
pub fn encode_skeleton(doc: &Document) -> Vec<u8> {
    let mut out = Vec::with_capacity(6 + doc.pages.len() * 8);
    out.extend_from_slice(SKELETON_MAGIC);
    let count = u16::try_from(doc.pages.len().min(MAX_SKELETON_PAGES)).unwrap_or(0);
    out.extend_from_slice(&count.to_le_bytes());
    for page in doc.pages.iter().take(usize::from(count)) {
        out.extend_from_slice(&(page.width as f32).to_le_bytes());
        out.extend_from_slice(&(page.height as f32).to_le_bytes());
    }
    out
}

/// Decodes per-cell table `row_spans` into merged cell ranges
/// `(start_row, start_col, end_row, end_col)`.
///
/// Convention: `row_spans` is row-major with `rows * columns` entries. A value
/// of `0` marks a continuation cell (vertical and/or horizontal); a value
/// `> 1` on a non-continuation cell gives its vertical span; contiguous
/// continuation cells to the right of a start cell give its horizontal span.
#[must_use]
pub fn decode_table_merges(
    rows: usize,
    columns: usize,
    row_spans: &[usize],
) -> Vec<(usize, usize, usize, usize)> {
    if rows == 0 || columns == 0 {
        return Vec::new();
    }
    let mut taken = vec![false; rows * columns];
    let mut merges = Vec::new();
    for row in 0..rows {
        for col in 0..columns {
            let index = row * columns + col;
            if taken[index] {
                continue;
            }
            let span = row_spans.get(index).copied().unwrap_or(1);
            if span == 0 {
                continue;
            }
            let mut width = 1usize;
            while col + width < columns {
                let next = row * columns + col + width;
                if taken[next] || row_spans.get(next).copied().unwrap_or(1) != 0 {
                    break;
                }
                width += 1;
            }
            let height = span.max(1);
            if height > 1 || width > 1 {
                let end_row = (row + height - 1).min(rows - 1);
                let end_col = (col + width - 1).min(columns - 1);
                for r in row..=end_row {
                    for c in col..=end_col {
                        taken[r * columns + c] = true;
                    }
                }
                merges.push((row, col, end_row, end_col));
            } else {
                taken[index] = true;
            }
        }
    }
    merges
}

/// Renders text placeholders used by DOCX import conventions.
///
/// `{{FN:<id>}}`, `{{EN:<id>}}` and `{{CM:<id>}}` citation markers are
/// stripped; `{{FLD:<kind>|<instr>|<display>}}` tokens are replaced by their
/// percent-decoded display text. Other text (including `{{PAGE}}`) is kept.
#[must_use]
pub fn render_text_placeholders(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find("{{") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos..];
        if after.starts_with("{{FN:") || after.starts_with("{{EN:") || after.starts_with("{{CM:") {
            if let Some(end) = after.find("}}") {
                rest = &after[end + 2..];
                continue;
            }
        } else if after.starts_with("{{FLD:")
            && let Some(end) = after.find("}}")
        {
            let inner = &after[6..end];
            let mut parts = inner.splitn(3, '|');
            let _kind = parts.next();
            let _instr = parts.next();
            if let Some(display) = parts.next() {
                out.push_str(&percent_decode(display));
                rest = &after[end + 2..];
                continue;
            }
        }
        out.push('{');
        rest = &after[1..];
    }
    out.push_str(rest);
    out
}

/// Running header/footer text and skipped auxiliary blocks for DOCX-derived
/// IR, shared by non-PDF writers (PPTX/EPUB/OFD).
#[derive(Debug, Clone, Default)]
pub struct DocxRunningAux {
    /// `(page index, block index)` pairs for auxiliary header/footer and
    /// referenced note blocks that should not be rendered in normal body flow.
    pub skip_blocks: std::collections::HashSet<(usize, u32)>,
    /// Running header text per IR page (empty when none).
    pub headers: Vec<String>,
    /// Running footer text per IR page (empty when none).
    pub footers: Vec<String>,
    /// Referenced footnote/endnote/comment texts rendered at each page bottom.
    pub notes: Vec<Vec<String>>,
}

fn is_header_footer_part(part: &str) -> bool {
    let file = part.rsplit('/').next().unwrap_or(part);
    file.starts_with("header") || file.starts_with("footer")
}

fn note_kind_for_part(part: &str) -> Option<&'static str> {
    if part.ends_with("footnotes.xml") {
        Some("FN")
    } else if part.ends_with("endnotes.xml") {
        Some("EN")
    } else if part.ends_with("comments.xml") {
        Some("CM")
    } else {
        None
    }
}

fn collect_note_refs(text: &str, refs: &mut Vec<(String, String)>) {
    let mut rest = text;
    loop {
        let candidates = [("{{FN:", "FN"), ("{{EN:", "EN"), ("{{CM:", "CM")];
        let mut next: Option<(usize, &str, &str)> = None;
        for (prefix, kind) in candidates {
            if let Some(position) = rest.find(prefix)
                && next.is_none_or(|(best, _, _)| position < best)
            {
                next = Some((position, prefix, kind));
            }
        }
        let Some((position, prefix, kind)) = next else {
            break;
        };
        let after = &rest[position + prefix.len()..];
        let Some(end) = after.find("}}") else {
            break;
        };
        let id = after[..end].trim();
        if !id.is_empty() {
            let entry = (kind.to_owned(), id.to_owned());
            if !refs.contains(&entry) {
                refs.push(entry);
            }
        }
        rest = &after[end + 2..];
    }
}

fn annotation_json_id(contents: &str) -> Option<String> {
    let key = "\"id\":\"";
    let start = contents.find(key)? + key.len();
    let rest = &contents[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_owned())
}

fn parse_section_flags(contents: &str) -> Vec<(bool, bool)> {
    let bytes = contents.as_bytes();
    let mut flags = Vec::new();
    let mut depth = 0i32;
    let mut start = None;
    for (index, byte) in bytes.iter().enumerate() {
        match byte {
            b'{' => {
                depth += 1;
                if depth == 1 {
                    start = Some(index);
                }
            }
            b'}' => {
                if depth == 1
                    && let Some(start) = start.take()
                {
                    let object = &contents[start..=index];
                    flags.push((
                        object.contains("\"title_pg\":true"),
                        object.contains("\"even_and_odd_headers\":true"),
                    ));
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    flags
}

fn select_running_part(
    references: &[(String, String)],
    first_in_section: bool,
    page_number: usize,
    title_pg: bool,
    even_and_odd_headers: bool,
) -> Option<&str> {
    let find = |kind: &str| {
        references
            .iter()
            .find(|(reference_type, _)| reference_type.eq_ignore_ascii_case(kind))
            .map(|(_, part)| part.as_str())
    };
    if first_in_section
        && title_pg
        && let Some(part) = find("first")
    {
        return Some(part);
    }
    if even_and_odd_headers
        && page_number % 2 == 0
        && let Some(part) = find("even")
    {
        return Some(part);
    }
    find("default")
}

/// Resolves DOCX running headers/footers, referenced note texts, and
/// auxiliary skip blocks for writers that render one page/slide/chapter per IR
/// page.
#[must_use]
pub fn docx_running_aux(document: &Document) -> DocxRunningAux {
    let mut aux = DocxRunningAux::default();
    let section_count = document.pages.len().max(1);
    let mut section_flags = vec![(false, false); section_count];
    if let Some(annotation) = document
        .annotations
        .iter()
        .find(|annotation| annotation.alt.as_deref() == Some("docx-sections"))
    {
        let parsed = parse_section_flags(&annotation.contents);
        for (index, flags) in parsed.into_iter().enumerate() {
            if index < section_flags.len() {
                section_flags[index] = flags;
            }
        }
    }
    let mut headers: Vec<Vec<(String, String)>> = vec![Vec::new(); section_count];
    let mut footers: Vec<Vec<(String, String)>> = vec![Vec::new(); section_count];
    for annotation in &document.annotations {
        let Some(alt) = annotation.alt.as_deref() else {
            continue;
        };
        let (kind, rest) = if let Some(rest) = alt.strip_prefix("docx-header-ref:") {
            (0u8, rest)
        } else if let Some(rest) = alt.strip_prefix("docx-footer-ref:") {
            (1u8, rest)
        } else {
            continue;
        };
        let Some((section, reference_type)) = rest.split_once(':') else {
            continue;
        };
        let Ok(section) = section.parse::<usize>() else {
            continue;
        };
        if section >= section_count {
            continue;
        }
        let entry = (reference_type.to_owned(), annotation.contents.clone());
        if kind == 0 {
            headers[section].push(entry);
        } else {
            footers[section].push(entry);
        }
    }
    for index in 1..section_count {
        if headers[index].is_empty() {
            headers[index] = headers[index - 1].clone();
        }
        if footers[index].is_empty() {
            footers[index] = footers[index - 1].clone();
        }
    }
    let mut referenced_parts: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (header_refs, footer_refs) in headers.iter().zip(footers.iter()) {
        for (_, part) in header_refs.iter().chain(footer_refs.iter()) {
            referenced_parts.insert(part.clone());
        }
    }
    let mut page_note_refs: Vec<Vec<(String, String)>> = vec![Vec::new(); document.pages.len()];
    let mut referenced_notes: std::collections::HashSet<(String, String)> =
        std::collections::HashSet::new();
    for (page_index, page) in document.pages.iter().enumerate() {
        for block in &page.blocks {
            let mut texts: Vec<&str> = block.lines.iter().map(|line| line.text.as_str()).collect();
            if let BlockKind::Text(text) = &block.kind {
                texts.push(text.as_str());
            }
            for text in texts {
                collect_note_refs(text, &mut page_note_refs[page_index]);
            }
        }
        for entry in &page_note_refs[page_index] {
            referenced_notes.insert(entry.clone());
        }
    }
    let mut paragraphs: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    let mut notes: std::collections::HashMap<(String, String), String> =
        std::collections::HashMap::new();
    for annotation in &document.annotations {
        let Some(alt) = annotation.alt.as_deref() else {
            continue;
        };
        let Some(part) = alt.strip_prefix("docx-aux:") else {
            continue;
        };
        paragraphs
            .entry(part.to_owned())
            .or_default()
            .push(annotation.contents.clone());
        let info_alt = format!("docx-aux-info:{part}");
        let info = document.annotations.iter().find(|candidate| {
            candidate.alt.as_deref() == Some(info_alt.as_str())
                && candidate.page == annotation.page
                && candidate.block == annotation.block
        });
        let id = info.and_then(|info| annotation_json_id(&info.contents));
        if let Some(kind) = note_kind_for_part(part) {
            if let Some(id) = id.clone() {
                let entry = notes.entry((kind.to_owned(), id.clone())).or_default();
                if !entry.is_empty() {
                    entry.push(' ');
                }
                entry.push_str(&annotation.contents);
            }
            let referenced = id
                .as_ref()
                .is_some_and(|id| referenced_notes.contains(&(kind.to_owned(), id.clone())));
            if referenced && let Some(block) = annotation.block {
                aux.skip_blocks.insert((annotation.page, block));
            }
        } else if is_header_footer_part(part)
            && referenced_parts.contains(part)
            && let Some(block) = annotation.block
        {
            aux.skip_blocks.insert((annotation.page, block));
        }
    }
    for page_index in 0..document.pages.len() {
        let page_number = page_index + 1;
        let (title_pg, even_and_odd_headers) = section_flags
            .get(page_index)
            .copied()
            .unwrap_or((false, false));
        let header_part = select_running_part(
            &headers[page_index],
            true,
            page_number,
            title_pg,
            even_and_odd_headers,
        );
        let footer_part = select_running_part(
            &footers[page_index],
            true,
            page_number,
            title_pg,
            even_and_odd_headers,
        );
        let header = header_part
            .and_then(|part| paragraphs.get(part))
            .map(|items| items.join(" "))
            .unwrap_or_default();
        let footer = footer_part
            .and_then(|part| paragraphs.get(part))
            .map(|items| items.join(" "))
            .unwrap_or_default();
        aux.headers.push(header);
        aux.footers.push(footer);
        let mut page_notes = Vec::new();
        for (kind, id) in &page_note_refs[page_index] {
            if let Some(text) = notes.get(&(kind.clone(), id.clone())) {
                page_notes.push(text.clone());
            }
        }
        aux.notes.push(page_notes);
    }
    aux
}

/// Renders text placeholders and expands `{{PAGE}}`/`{{NUMPAGES}}` for
/// writers that know the current page number and total page count.
#[must_use]
pub fn render_text_placeholders_for_page(
    text: &str,
    page_number: usize,
    total_pages: usize,
) -> String {
    render_text_placeholders(text)
        .replace("{{PAGE}}", &page_number.to_string())
        .replace("{{NUMPAGES}}", &total_pages.to_string())
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[index + 1..index + 3])
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            out.push(byte);
            index += 3;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_page_placeholders_for_writers() {
        let text = "Page {{PAGE}} of {{NUMPAGES}} {{FN:1}}{{FLD:REF|REF X|Fig%201}}";
        assert_eq!(
            render_text_placeholders_for_page(text, 2, 5),
            "Page 2 of 5 Fig 1"
        );
    }

    #[test]
    fn skeleton_roundtrip() {
        let doc = Document {
            pages: vec![
                Page {
                    width: 595.0,
                    height: 842.0,
                    blocks: Vec::new(),
                    reading_order: Vec::new(),
                },
                Page {
                    width: 612.0,
                    height: 792.0,
                    blocks: Vec::new(),
                    reading_order: Vec::new(),
                },
            ],
            resources: Vec::new(),
            annotations: Vec::new(),
            source_format: source::SourceFormat::Unknown,
            losses: source::ConversionLoss::default(),
        };
        let bytes = encode_skeleton(&doc);
        let decoded = decode_skeleton(&bytes).expect("valid skeleton");
        assert_eq!(decoded.pages.len(), 2);
        assert!((decoded.pages[0].width - 595.0).abs() < 1e-3);
        assert!((decoded.pages[1].height - 792.0).abs() < 1e-3);
    }

    #[test]
    fn skeleton_rejects_bad_input() {
        assert_eq!(decode_skeleton(b""), Err(IrError::BadMagic));
        assert_eq!(decode_skeleton(b"PGIR"), Err(IrError::UnexpectedEof));
        assert_eq!(
            decode_skeleton(b"PGIR\x01\x00\x00"),
            Err(IrError::UnexpectedEof)
        );
    }

    #[test]
    fn rich_model_carries_styles_formulas_annotations_and_resources() {
        let font = ResourceRef {
            kind: ResourceKind::Font,
            name: "F1".to_owned(),
        };
        let glyph = Glyph {
            bbox: Rect::new(10.0, 20.0, 7.0, 12.0),
            origin: Point { x: 10.0, y: 32.0 },
            character: 'P',
            advance: 7.0,
            resource: Some(font.clone()),
        };
        let line = Line {
            bbox: Rect::new(10.0, 20.0, 7.0, 12.0),
            baseline: 32.0,
            text: "P".to_owned(),
            glyphs: vec![glyph],
            style: Style {
                font: Some(font.clone()),
                font_size: 12.0,
                ..Style::default()
            },
        };
        let block = Block {
            bbox: Rect::new(10.0, 20.0, 7.0, 12.0),
            kind: BlockKind::Formula(FormulaNode {
                text: "x+1".to_owned(),
                display: false,
                source: FormulaSource::Omml,
                raw: None,
            }),
            lines: vec![line],
            reading_order: 0,
        };
        let page = Page {
            width: 595.0,
            height: 842.0,
            blocks: vec![block],
            reading_order: vec![0],
        };
        let annotation = Annotation {
            page: 0,
            kind: AnnotationKind::Link,
            rect: Rect::new(10.0, 20.0, 7.0, 12.0),
            contents: "link".to_owned(),
            alt: Some("link alt".to_owned()),
            block: Some(0),
            resource: Some(font.clone()),
        };
        let document = Document {
            pages: vec![page],
            resources: vec![font],
            annotations: vec![annotation],
            source_format: source::SourceFormat::Unknown,
            losses: source::ConversionLoss::default(),
        };
        assert_eq!(document.pages[0].blocks[0].lines[0].text, "P");
        assert_eq!(document.pages[0].blocks[0].lines[0].style.font_size, 12.0);
        assert_eq!(document.pages[0].reading_order, vec![0]);
        assert_eq!(document.annotations[0].kind, AnnotationKind::Link);
        assert_eq!(document.resources[0].kind, ResourceKind::Font);
        assert_eq!(
            document.pages[0].blocks[0].kind,
            BlockKind::Formula(FormulaNode {
                text: "x+1".to_owned(),
                display: false,
                source: FormulaSource::Omml,
                raw: None,
            })
        );
    }

    #[test]
    fn decodes_per_cell_table_merges() {
        assert_eq!(
            decode_table_merges(3, 2, &[2, 0, 0, 0, 1, 1]),
            vec![(0, 0, 1, 1)]
        );
        assert_eq!(
            decode_table_merges(2, 3, &[1, 0, 0, 1, 1, 1]),
            vec![(0, 0, 0, 2)]
        );
        assert_eq!(
            decode_table_merges(2, 2, &[1, 1, 1, 1]),
            Vec::<(usize, usize, usize, usize)>::new()
        );
    }

    #[test]
    fn renders_reference_and_field_placeholders() {
        let text =
            "A {{FN:1}} B {{EN:2}} C {{CM:3}} {{FLD:TOC|TOC \\o|Table%20of%20Contents}} {{PAGE}}";
        assert_eq!(
            render_text_placeholders(text),
            "A  B  C  Table of Contents {{PAGE}}"
        );
    }
}
