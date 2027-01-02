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
///
/// `bytes` carries the resource payload when known (for example the raw
/// image stream behind an `Image` resource). It defaults to empty so that
/// references created before the payload was attached, or by producers that
/// do not read binary parts, remain lightweight.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResourceRef {
    /// Resource category.
    pub kind: ResourceKind,
    /// Resource name within the document resource table.
    pub name: String,
    /// Raw resource payload bytes (empty when the payload is unknown).
    pub bytes: Vec<u8>,
}

impl ResourceRef {
    /// Interns `name`/`bytes` into the document's resource table, reusing an
    /// existing same-named resource of the same kind and refreshing its
    /// payload when the caller supplies bytes.
    pub fn intern(
        resources: &mut Vec<ResourceRef>,
        kind: ResourceKind,
        name: &str,
        bytes: Vec<u8>,
    ) -> ResourceRef {
        let existing = resources
            .iter_mut()
            .find(|resource| resource.kind == kind && resource.name == name);
        if let Some(existing) = existing {
            if !bytes.is_empty() {
                existing.bytes = bytes;
            }
            existing.clone()
        } else {
            let resource = ResourceRef {
                kind,
                name: name.to_owned(),
                bytes,
            };
            resources.push(resource.clone());
            resource
        }
    }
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

/// One output page in a DOCX-derived IR document after merging continuous
/// sections and inserting `evenPage`/`oddPage` blank pages.
#[derive(Debug, Clone, Default)]
pub struct DocxOutputPage {
    /// IR page indices whose blocks belong to this output page (empty for a
    /// parity blank page).
    pub sources: Vec<usize>,
    /// `(section index, is first page of that section)` pairs present on this
    /// output page.
    pub sections: Vec<(usize, bool)>,
    /// Section used for page geometry and fallback layout metadata.
    pub primary_section: usize,
    /// Whether this output page is a parity blank page.
    pub blank: bool,
    /// Page width in points.
    pub width: f64,
    /// Page height in points.
    pub height: f64,
}

#[derive(Debug, Clone)]
struct DocxSectionMeta {
    section_type: String,
    columns: usize,
    column_space: f64,
    column_widths: Vec<f64>,
    column_spaces: Vec<f64>,
    column_separator: bool,
    margin_top: f64,
    margin_right: f64,
    margin_bottom: f64,
    margin_left: f64,
    title_pg: bool,
    even_and_odd_headers: bool,
}

impl Default for DocxSectionMeta {
    fn default() -> Self {
        Self {
            section_type: "nextPage".to_owned(),
            columns: 1,
            column_space: 36.0,
            column_widths: Vec::new(),
            column_spaces: Vec::new(),
            column_separator: false,
            margin_top: 72.0,
            margin_right: 72.0,
            margin_bottom: 72.0,
            margin_left: 72.0,
            title_pg: false,
            even_and_odd_headers: false,
        }
    }
}

#[derive(Debug, Clone)]
enum MiniJson {
    Null,
    Bool(bool),
    String(String),
    Array(Vec<MiniJson>),
    Object(Vec<(String, MiniJson)>),
}

impl MiniJson {
    fn get(&self, key: &str) -> Option<&MiniJson> {
        let Self::Object(entries) = self else {
            return None;
        };
        entries
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&[MiniJson]> {
        match self {
            Self::Array(values) => Some(values),
            _ => None,
        }
    }
}

struct MiniJsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> MiniJsonParser<'a> {
    fn parse(text: &'a str) -> Option<MiniJson> {
        let mut parser = Self {
            bytes: text.as_bytes(),
            pos: 0,
        };
        parser.skip_ws();
        parser.value()
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn value(&mut self) -> Option<MiniJson> {
        self.skip_ws();
        let byte = *self.bytes.get(self.pos)?;
        match byte {
            b'"' => self.string().map(MiniJson::String),
            b'[' => self.array(),
            b'{' => self.object(),
            b't' => {
                self.literal(b"true")?;
                Some(MiniJson::Bool(true))
            }
            b'f' => {
                self.literal(b"false")?;
                Some(MiniJson::Bool(false))
            }
            b'n' => {
                self.literal(b"null")?;
                Some(MiniJson::Null)
            }
            b'-' | b'0'..=b'9' => {
                self.skip_number()?;
                Some(MiniJson::Null)
            }
            _ => None,
        }
    }

    fn literal(&mut self, text: &[u8]) -> Option<()> {
        if self.bytes.get(self.pos..self.pos + text.len())? == text {
            self.pos += text.len();
            Some(())
        } else {
            None
        }
    }

    fn string(&mut self) -> Option<String> {
        if *self.bytes.get(self.pos)? != b'"' {
            return None;
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let byte = self.bytes[self.pos];
            self.pos += 1;
            match byte {
                b'"' => return Some(out),
                b'\\' => {
                    let escaped = *self.bytes.get(self.pos)?;
                    self.pos += 1;
                    match escaped {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hex = self.bytes.get(self.pos..self.pos + 4)?;
                            let code =
                                u32::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?;
                            self.pos += 4;
                            out.push(char::from_u32(code)?);
                        }
                        _ => return None,
                    }
                }
                _ => {
                    let start = self.pos - 1;
                    while self.pos < self.bytes.len()
                        && self.bytes[self.pos] >= 0x80
                        && self.bytes[self.pos] & 0xC0 == 0x80
                    {
                        self.pos += 1;
                    }
                    out.push_str(std::str::from_utf8(&self.bytes[start..self.pos]).ok()?);
                }
            }
        }
        None
    }

    fn skip_number(&mut self) -> Option<()> {
        let start = self.pos;
        if self.bytes.get(self.pos) == Some(&b'-') {
            self.pos += 1;
        }
        while self.pos < self.bytes.len()
            && matches!(
                self.bytes[self.pos],
                b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-'
            )
        {
            self.pos += 1;
        }
        (self.pos > start).then_some(())
    }

    fn array(&mut self) -> Option<MiniJson> {
        self.pos += 1;
        let mut values = Vec::new();
        loop {
            self.skip_ws();
            if self.bytes.get(self.pos) == Some(&b']') {
                self.pos += 1;
                return Some(MiniJson::Array(values));
            }
            values.push(self.value()?);
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Some(MiniJson::Array(values));
                }
                _ => return None,
            }
        }
    }

    fn object(&mut self) -> Option<MiniJson> {
        self.pos += 1;
        let mut entries = Vec::new();
        loop {
            self.skip_ws();
            if self.bytes.get(self.pos) == Some(&b'}') {
                self.pos += 1;
                return Some(MiniJson::Object(entries));
            }
            let key = self.string()?;
            self.skip_ws();
            if self.bytes.get(self.pos) != Some(&b':') {
                return None;
            }
            self.pos += 1;
            let value = self.value()?;
            entries.push((key, value));
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Some(MiniJson::Object(entries));
                }
                _ => return None,
            }
        }
    }
}

fn parse_attribute_pairs(value: Option<&MiniJson>) -> Vec<(String, String)> {
    let Some(items) = value.and_then(MiniJson::as_array) else {
        return Vec::new();
    };
    let mut pairs = Vec::new();
    for item in items {
        let Some(pair) = item.as_array() else {
            continue;
        };
        let Some(name) = pair.first().and_then(MiniJson::as_str) else {
            continue;
        };
        let Some(value) = pair.get(1).and_then(MiniJson::as_str) else {
            continue;
        };
        pairs.push((name.to_owned(), value.to_owned()));
    }
    pairs
}

fn parse_section_metas(document: &Document) -> Vec<DocxSectionMeta> {
    let Some(annotation) = document
        .annotations
        .iter()
        .find(|annotation| annotation.alt.as_deref() == Some("docx-sections"))
    else {
        return Vec::new();
    };
    let Some(value) = MiniJsonParser::parse(&annotation.contents) else {
        return Vec::new();
    };
    let Some(sections) = value.as_array() else {
        return Vec::new();
    };
    let mut metas = Vec::new();
    for section in sections {
        let mut meta = DocxSectionMeta::default();
        if let Some(section_type) = section.get("type").and_then(MiniJson::as_str) {
            meta.section_type = section_type.to_owned();
        }
        meta.title_pg = section
            .get("title_pg")
            .and_then(MiniJson::as_bool)
            .unwrap_or(false);
        meta.even_and_odd_headers = section
            .get("even_and_odd_headers")
            .and_then(MiniJson::as_bool)
            .unwrap_or(false);
        for (key, raw) in parse_attribute_pairs(section.get("cols")) {
            let key = key.strip_prefix("w:").unwrap_or(&key);
            match key {
                "num" => {
                    if let Ok(value) = raw.parse::<usize>() {
                        meta.columns = value.clamp(1, 4);
                    }
                }
                "space" => {
                    if let Ok(value) = raw.parse::<f64>()
                        && value.is_finite()
                        && value > 0.0
                    {
                        meta.column_space = value / 20.0;
                    }
                }
                "sep" => {
                    meta.column_separator = matches!(raw.as_str(), "1" | "true" | "True");
                }
                _ => {}
            }
        }
        for (key, raw) in parse_attribute_pairs(section.get("pg_mar")) {
            let key = key.strip_prefix("w:").unwrap_or(&key);
            if let Ok(value) = raw.parse::<f64>()
                && value.is_finite()
                && value > 0.0
            {
                let points = value / 20.0;
                match key {
                    "top" => meta.margin_top = points,
                    "right" => meta.margin_right = points,
                    "bottom" => meta.margin_bottom = points,
                    "left" => meta.margin_left = points,
                    _ => {}
                }
            }
        }
        if let Some(items) = section.get("col_items").and_then(MiniJson::as_array) {
            for item in items {
                let pairs = parse_attribute_pairs(Some(item));
                let mut width = None;
                let mut space = None;
                for (key, raw) in pairs {
                    let key = key.strip_prefix("w:").unwrap_or(&key);
                    if let Ok(value) = raw.parse::<f64>()
                        && value.is_finite()
                    {
                        if key == "w" && value > 0.0 {
                            width = Some(value / 20.0);
                        } else if key == "space" && value >= 0.0 {
                            space = Some(value / 20.0);
                        }
                    }
                }
                if let Some(width) = width {
                    meta.column_widths.push(width);
                    meta.column_spaces.push(space.unwrap_or(-1.0));
                }
            }
        }
        metas.push(meta);
    }
    metas
}

/// Section layout attributes that determine whether a continuous section can
/// share the previous section's page in PDF and non-PDF outputs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DocxSectionMergeInfo {
    /// Effective column count (1-4).
    pub columns: usize,
    /// Explicit column widths in points.
    pub column_widths: Vec<f64>,
    /// Per-column spacing in points (`-1.0` when not specified).
    pub column_spaces: Vec<f64>,
    /// Whether column separator lines are enabled.
    pub column_separator: bool,
}

/// Shared continuous-section merge rule used by both the PDF layout writer
/// and [`docx_output_pages`].
#[must_use]
pub fn docx_sections_can_merge(
    previous: &DocxSectionMergeInfo,
    next: &DocxSectionMergeInfo,
) -> bool {
    let previous_signature = (
        previous
            .columns
            .max(1)
            .max(previous.column_widths.len().min(4)),
        previous.column_widths.clone(),
        previous.column_spaces.clone(),
        previous.column_separator,
    );
    let next_signature = (
        next.columns.max(1).max(next.column_widths.len().min(4)),
        next.column_widths.clone(),
        next.column_spaces.clone(),
        next.column_separator,
    );
    previous_signature == next_signature || (previous_signature.0 <= 1 && next_signature.0 > 1)
}

fn can_merge_sections(previous: &DocxSectionMeta, next: &DocxSectionMeta) -> bool {
    let info = |meta: &DocxSectionMeta| DocxSectionMergeInfo {
        columns: meta.columns,
        column_widths: meta.column_widths.clone(),
        column_spaces: meta.column_spaces.clone(),
        column_separator: meta.column_separator,
    };
    docx_sections_can_merge(&info(previous), &info(next))
}

/// Shared parity rule for `evenPage`/`oddPage` section starts.
#[must_use]
pub fn docx_parity_blank_required(section_type: &str, next_page_number: usize) -> bool {
    match section_type.to_ascii_lowercase().as_str() {
        "evenpage" => next_page_number % 2 != 0,
        "oddpage" => next_page_number % 2 == 0,
        _ => false,
    }
}

fn page_dimensions(page: &Page) -> (f64, f64) {
    let width = if page.width.is_finite() && page.width > 0.0 {
        page.width
    } else {
        595.0
    };
    let height = if page.height.is_finite() && page.height > 0.0 {
        page.height
    } else {
        842.0
    };
    (width, height)
}

/// Computes the non-PDF output page plan for a DOCX-derived IR document.
///
/// Continuous sections with compatible geometry/layout share one output page,
/// and `evenPage`/`oddPage` section starts insert blank pages that use the
/// previous section's geometry. Non-DOCX documents map each IR page to one
/// output page.
#[must_use]
pub fn docx_output_pages(document: &Document) -> Vec<DocxOutputPage> {
    if document.pages.is_empty() {
        return vec![DocxOutputPage {
            sources: Vec::new(),
            sections: Vec::new(),
            primary_section: 0,
            blank: true,
            width: 595.0,
            height: 842.0,
        }];
    }
    let metas = parse_section_metas(document);
    let meta_for = |index: usize| metas.get(index).cloned().unwrap_or_default();
    let mut pages: Vec<DocxOutputPage> = Vec::new();
    let mut current: Option<DocxOutputPage> = None;
    for (page_index, page) in document.pages.iter().enumerate() {
        let meta = meta_for(page_index);
        let (width, height) = page_dimensions(page);
        let section_type = meta.section_type.to_ascii_lowercase();
        let continuous = section_type == "continuous"
            && current.as_ref().is_some_and(|current| {
                (current.width - width).abs() < 0.5 && (current.height - height).abs() < 0.5
            })
            && page_index
                .checked_sub(1)
                .map(meta_for)
                .is_some_and(|previous| can_merge_sections(&previous, &meta));
        if !continuous {
            if let Some(finished) = current.take()
                && (!finished.sources.is_empty() || pages.is_empty())
            {
                pages.push(finished);
            }
            if matches!(section_type.as_str(), "evenpage" | "oddpage") && !pages.is_empty() {
                let next_number = pages.len() + 1;
                if docx_parity_blank_required(&section_type, next_number) {
                    let previous_section = page_index.saturating_sub(1);
                    let (blank_width, blank_height) = document
                        .pages
                        .get(previous_section)
                        .map(page_dimensions)
                        .unwrap_or((width, height));
                    pages.push(DocxOutputPage {
                        sources: Vec::new(),
                        sections: vec![(previous_section, false)],
                        primary_section: previous_section,
                        blank: true,
                        width: blank_width,
                        height: blank_height,
                    });
                }
            }
            current = Some(DocxOutputPage {
                sources: vec![page_index],
                sections: vec![(page_index, true)],
                primary_section: page_index,
                blank: false,
                width,
                height,
            });
        } else if let Some(current) = current.as_mut() {
            current.sources.push(page_index);
            if !current
                .sections
                .iter()
                .any(|(section, _)| *section == page_index)
            {
                current.sections.push((page_index, true));
            }
        }
    }
    if let Some(finished) = current.take()
        && (!finished.sources.is_empty() || pages.is_empty())
    {
        pages.push(finished);
    }
    if pages.is_empty() {
        pages.push(DocxOutputPage {
            sources: Vec::new(),
            sections: Vec::new(),
            primary_section: 0,
            blank: true,
            width: 595.0,
            height: 842.0,
        });
    }
    pages
}

fn meta_column_widths(meta: &DocxSectionMeta, width: f64) -> Vec<f64> {
    let columns = meta.columns.max(1).max(meta.column_widths.len().min(4));
    let max_width = (width - meta.margin_left - meta.margin_right).max(40.0);
    let gaps: Vec<f64> = (0..columns)
        .map(|index| {
            if index + 1 >= columns {
                return 0.0;
            }
            meta.column_spaces
                .get(index)
                .copied()
                .filter(|value| value.is_finite() && *value >= 0.0)
                .unwrap_or_else(|| meta.column_space.max(0.0))
        })
        .collect();
    let total_gap: f64 = gaps.iter().sum();
    let equal = if columns > 1 {
        ((max_width - total_gap) / columns as f64).max(20.0)
    } else {
        max_width
    };
    if meta.column_widths.len() == columns
        && meta
            .column_widths
            .iter()
            .all(|value| value.is_finite() && *value > 0.0)
    {
        meta.column_widths.clone()
    } else {
        vec![equal; columns]
    }
}

fn estimate_wrapped_line_count(text: &str, font_size: f64, max_width: f64) -> usize {
    let char_width = |character: char| {
        if character == ' ' {
            font_size * 0.25
        } else if character.is_ascii() {
            font_size * 0.5
        } else {
            font_size
        }
    };
    let space_width = char_width(' ');
    let max_width = max_width.max(1.0);
    let mut lines = 0usize;
    let mut current = 0.0f64;
    for word in text.split_whitespace() {
        let word_width: f64 = word.chars().map(char_width).sum();
        let separator = if current > 0.0 { space_width } else { 0.0 };
        if current + separator + word_width <= max_width {
            current += separator + word_width;
            continue;
        }
        if current > 0.0 {
            lines += 1;
        }
        if word_width <= max_width {
            current = word_width;
            continue;
        }
        let mut chunk = 0.0f64;
        for character in word.chars() {
            let width = char_width(character);
            if chunk > 0.0 && chunk + width > max_width {
                lines += 1;
                chunk = 0.0;
            }
            chunk += width;
        }
        current = chunk;
    }
    if current > 0.0 || lines == 0 {
        lines += 1;
    }
    lines
}

fn estimate_pdf_pages_for_output(
    document: &Document,
    output_page: &DocxOutputPage,
    metas: &[DocxSectionMeta],
) -> usize {
    if output_page.blank || output_page.sources.is_empty() {
        return 1;
    }
    let mut page_count = 1usize;
    let mut column = 0usize;
    let mut cursor_y = metas
        .get(output_page.primary_section)
        .map_or(72.0, |meta| meta.margin_top);
    let mut has_content = false;
    let mut previous_signature: Option<(usize, Vec<f64>, Vec<f64>, bool)> = None;
    for (position, source) in output_page.sources.iter().enumerate() {
        let Some(source_page) = document.pages.get(*source) else {
            continue;
        };
        let meta = metas.get(*source).cloned().unwrap_or_default();
        let (width, height) = page_dimensions(source_page);
        let signature = (
            meta.columns.max(1).max(meta.column_widths.len().min(4)),
            meta.column_widths.clone(),
            meta.column_spaces.clone(),
            meta.column_separator,
        );
        if position > 0
            && previous_signature
                .as_ref()
                .is_some_and(|prev| *prev != signature)
        {
            column = 0;
        }
        if position == 0 {
            cursor_y = meta.margin_top;
        }
        previous_signature = Some(signature);
        let columns = meta.columns.max(1).max(meta.column_widths.len().min(4));
        let widths = meta_column_widths(&meta, width);
        let bottom_limit = height - meta.margin_bottom;
        let margin_top = meta.margin_top;
        let advance = |page_count: &mut usize,
                       column: &mut usize,
                       cursor_y: &mut f64,
                       has_content: &mut bool| {
            if *column + 1 < columns {
                *column += 1;
                *cursor_y = margin_top;
            } else {
                *page_count += 1;
                *column = 0;
                *cursor_y = margin_top;
                *has_content = false;
            }
        };
        for block in &source_page.blocks {
            match &block.kind {
                BlockKind::Text(text) if block.lines.is_empty() => {
                    let cleaned = render_text_placeholders(text.trim());
                    let trimmed = cleaned.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let font_size = 12.0;
                    let step = font_size * 1.2;
                    let max_width = widths.get(column).copied().unwrap_or(451.0);
                    let line_count = estimate_wrapped_line_count(trimmed, font_size, max_width);
                    for _ in 0..line_count {
                        if cursor_y + step > bottom_limit && has_content {
                            advance(
                                &mut page_count,
                                &mut column,
                                &mut cursor_y,
                                &mut has_content,
                            );
                        }
                        cursor_y += step;
                        has_content = true;
                    }
                }
                BlockKind::Text(_) => {
                    for line in &block.lines {
                        let cleaned = render_text_placeholders(line.text.trim());
                        let trimmed = cleaned.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let font_size =
                            if line.style.font_size.is_finite() && line.style.font_size > 0.0 {
                                line.style.font_size
                            } else {
                                12.0
                            };
                        let line_height =
                            if line.style.line_height.is_finite() && line.style.line_height > 0.0 {
                                line.style.line_height
                            } else {
                                1.2
                            };
                        let step = font_size * line_height;
                        let max_width = widths.get(column).copied().unwrap_or(451.0);
                        let line_count = estimate_wrapped_line_count(trimmed, font_size, max_width);
                        for _ in 0..line_count {
                            if cursor_y + step > bottom_limit && has_content {
                                advance(
                                    &mut page_count,
                                    &mut column,
                                    &mut cursor_y,
                                    &mut has_content,
                                );
                            }
                            cursor_y += step;
                            has_content = true;
                        }
                    }
                }
                BlockKind::Image { .. } => {
                    let image_height = if block.bbox.height.is_finite() && block.bbox.height > 0.0 {
                        block.bbox.height
                    } else {
                        80.0
                    };
                    if cursor_y + image_height > bottom_limit && has_content {
                        advance(
                            &mut page_count,
                            &mut column,
                            &mut cursor_y,
                            &mut has_content,
                        );
                    }
                    cursor_y += image_height + 12.0;
                    has_content = true;
                }
                BlockKind::Formula(_) => {
                    let total_height = 24.0;
                    if cursor_y + total_height > bottom_limit && has_content {
                        advance(
                            &mut page_count,
                            &mut column,
                            &mut cursor_y,
                            &mut has_content,
                        );
                    }
                    cursor_y += total_height + 12.0;
                    has_content = true;
                }
                _ => {}
            }
        }
    }
    page_count
}

/// Estimates non-PDF page-mapping losses for a DOCX-derived document.
///
/// Non-PDF writers emit one slide/chapter/OFD page per output page, while the
/// PDF layout writer can split a section across multiple pages when its
/// content overflows. This returns `docx_page_mapping_approximated` records
/// for output pages whose content is estimated to exceed one PDF page.
#[must_use]
pub fn docx_page_mapping_losses(document: &Document) -> Vec<crate::source::LossRecord> {
    let output_pages = docx_output_pages(document);
    let metas = parse_section_metas(document);
    let mut losses = Vec::new();
    for (index, output_page) in output_pages.iter().enumerate() {
        let estimated = estimate_pdf_pages_for_output(document, output_page, &metas);
        if estimated > 1 {
            losses.push(crate::source::LossRecord {
                kind: "docx_page_mapping_approximated".to_owned(),
                path: Some(format!("docx-output-page:{}", index + 1)),
                message: format!(
                    "section content estimated to require {estimated} PDF pages; non-PDF output keeps one page per section (page numbers use output pages)"
                ),
            });
        }
    }
    losses
}

/// Running header/footer text and skipped auxiliary blocks for DOCX-derived
/// IR, shared by non-PDF writers (PPTX/EPUB/OFD).
#[derive(Debug, Clone, Default)]
pub struct DocxRunningAux {
    /// `(IR page index, block index)` pairs for auxiliary header/footer and
    /// referenced note blocks that should not be rendered in normal body flow.
    pub skip_blocks: std::collections::HashSet<(usize, u32)>,
    /// Running header text per output page (empty when none).
    pub headers: Vec<String>,
    /// Running footer text per output page (empty when none).
    pub footers: Vec<String>,
    /// Referenced footnote/endnote/comment texts per output page.
    pub notes: Vec<Vec<String>>,
    /// Inline replacement text for `{{FN:id}}`/`{{EN:id}}`/`{{CM:id}}` markers
    /// per output page (sequential footnote numbers and comment metadata).
    pub inline_notes: Vec<std::collections::HashMap<(String, String), String>>,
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

fn annotation_json_string(contents: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\":\"");
    let start = contents.find(&needle)? + needle.len();
    let mut chars = contents[start..].chars();
    let mut value = String::new();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            return Some(value);
        }
        if ch == '\\' {
            if let Some(escaped) = chars.next() {
                value.push(escaped);
            }
        } else {
            value.push(ch);
        }
    }
    Some(value)
}

#[derive(Debug, Clone, Default)]
struct NoteEntry {
    id: Option<String>,
    number: Option<usize>,
    author: Option<String>,
    date: Option<String>,
    text: String,
}

fn comment_label(entry: &NoteEntry) -> Option<String> {
    let mut metadata = Vec::new();
    if let Some(id) = entry.id.as_deref().filter(|id| !id.is_empty()) {
        metadata.push(format!("Comment {id}"));
    }
    if let Some(author) = entry.author.as_deref().filter(|author| !author.is_empty()) {
        metadata.push(format!("by {author}"));
    }
    if let Some(date) = entry.date.as_deref().filter(|date| !date.is_empty()) {
        metadata.push(format!("({date})"));
    }
    if metadata.is_empty() {
        None
    } else {
        Some(format!("[{}]", metadata.join(" ")))
    }
}

fn format_note(kind: &str, entry: &NoteEntry) -> String {
    match kind {
        "FN" | "EN" => {
            let label = entry
                .number
                .map(|number| number.to_string())
                .or_else(|| entry.id.clone())
                .filter(|value| !value.is_empty());
            match label {
                Some(label) => format!("[{label}] {}", entry.text),
                None => entry.text.clone(),
            }
        }
        "CM" => match comment_label(entry) {
            Some(label) => format!("{label} {}", entry.text),
            None => entry.text.clone(),
        },
        _ => entry.text.clone(),
    }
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
/// auxiliary skip blocks for writers that render one output page per slide,
/// chapter, or OFD page.
#[must_use]
pub fn docx_running_aux(document: &Document) -> DocxRunningAux {
    let mut aux = DocxRunningAux::default();
    let output_pages = docx_output_pages(document);
    let metas = parse_section_metas(document);
    let section_count = document.pages.len().max(1);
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
    let mut note_numbers: std::collections::HashMap<(String, String), usize> =
        std::collections::HashMap::new();
    let mut footnote_number = 0usize;
    let mut endnote_number = 0usize;
    for page_refs in &page_note_refs {
        for (kind, id) in page_refs {
            if note_numbers.contains_key(&(kind.clone(), id.clone())) {
                continue;
            }
            let number = match kind.as_str() {
                "FN" => {
                    footnote_number += 1;
                    footnote_number
                }
                "EN" => {
                    endnote_number += 1;
                    endnote_number
                }
                _ => continue,
            };
            note_numbers.insert((kind.clone(), id.clone()), number);
        }
    }
    let mut paragraphs: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    let mut notes: std::collections::HashMap<(String, String), NoteEntry> =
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
        let info_contents = document
            .annotations
            .iter()
            .find(|candidate| {
                candidate.alt.as_deref() == Some(info_alt.as_str())
                    && candidate.page == annotation.page
                    && candidate.block == annotation.block
            })
            .map(|info| info.contents.as_str());
        let id = info_contents.and_then(|contents| annotation_json_string(contents, "id"));
        let author = info_contents.and_then(|contents| annotation_json_string(contents, "author"));
        let date = info_contents.and_then(|contents| annotation_json_string(contents, "date"));
        if let Some(kind) = note_kind_for_part(part) {
            if let Some(id) = id.clone() {
                let entry = notes.entry((kind.to_owned(), id.clone())).or_default();
                if entry.id.is_none() {
                    entry.id = Some(id.clone());
                }
                if entry.number.is_none() {
                    entry.number = note_numbers.get(&(kind.to_owned(), id.clone())).copied();
                }
                if entry.author.is_none() {
                    entry.author = author;
                }
                if entry.date.is_none() {
                    entry.date = date;
                }
                if !entry.text.is_empty() {
                    entry.text.push(' ');
                }
                entry.text.push_str(&annotation.contents);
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
    for (output_index, output_page) in output_pages.iter().enumerate() {
        let page_number = output_index + 1;
        let mut header_texts = Vec::new();
        let mut footer_texts = Vec::new();
        let mut seen_headers = std::collections::HashSet::new();
        let mut seen_footers = std::collections::HashSet::new();
        for (section, first_in_section) in &output_page.sections {
            let meta = metas.get(*section).cloned().unwrap_or_default();
            let section_headers = headers.get(*section).map(Vec::as_slice).unwrap_or(&[]);
            let section_footers = footers.get(*section).map(Vec::as_slice).unwrap_or(&[]);
            if let Some(part) = select_running_part(
                section_headers,
                *first_in_section,
                page_number,
                meta.title_pg,
                meta.even_and_odd_headers,
            ) && seen_headers.insert(part.to_owned())
                && let Some(items) = paragraphs.get(part)
                && !items.is_empty()
            {
                header_texts.push(items.join(" "));
            }
            if let Some(part) = select_running_part(
                section_footers,
                *first_in_section,
                page_number,
                meta.title_pg,
                meta.even_and_odd_headers,
            ) && seen_footers.insert(part.to_owned())
                && let Some(items) = paragraphs.get(part)
                && !items.is_empty()
            {
                footer_texts.push(items.join(" "));
            }
        }
        aux.headers.push(header_texts.join(" "));
        aux.footers.push(footer_texts.join(" "));
        let mut page_notes = Vec::new();
        let mut seen_notes = std::collections::HashSet::new();
        let mut inline_notes = std::collections::HashMap::new();
        for source in &output_page.sources {
            let refs = page_note_refs
                .get(*source)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            for (kind, id) in refs {
                if !seen_notes.insert((kind.clone(), id.clone())) {
                    continue;
                }
                if let Some(entry) = notes.get(&(kind.clone(), id.clone())) {
                    page_notes.push(format_note(kind, entry));
                    let inline = match kind.as_str() {
                        "FN" | "EN" => entry
                            .number
                            .map(|number| number.to_string())
                            .or_else(|| entry.id.clone())
                            .map(|label| format!("[{label}]"))
                            .unwrap_or_default(),
                        "CM" => comment_label(entry).unwrap_or_default(),
                        _ => String::new(),
                    };
                    if !inline.is_empty() {
                        inline_notes.insert((kind.clone(), id.clone()), inline);
                    }
                }
            }
        }
        aux.notes.push(page_notes);
        aux.inline_notes.push(inline_notes);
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

/// Like [`render_text_placeholders_for_page`], but expands footnote, endnote
/// and comment citation markers with the output page's inline note anchors
/// (sequential footnote numbers and comment author/date labels).
#[must_use]
pub fn render_text_placeholders_for_page_with_aux(
    text: &str,
    page_number: usize,
    total_pages: usize,
    aux: &DocxRunningAux,
    output_index: usize,
) -> String {
    let inline = aux.inline_notes.get(output_index);
    let mut rendered = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(position) = rest.find("{{") {
        rendered.push_str(&rest[..position]);
        let after = &rest[position..];
        let mut replaced = false;
        for (prefix, kind) in [("{{FN:", "FN"), ("{{EN:", "EN"), ("{{CM:", "CM")] {
            if let Some(body) = after.strip_prefix(prefix)
                && let Some(end) = body.find("}}")
            {
                let id = body[..end].trim();
                if let Some(marker) =
                    inline.and_then(|map| map.get(&(kind.to_owned(), id.to_owned())))
                {
                    rendered.push_str(marker);
                }
                rest = &body[end + 2..];
                replaced = true;
                break;
            }
        }
        if replaced {
            continue;
        }
        rendered.push('{');
        rest = &after[1..];
    }
    rendered.push_str(rest);
    render_text_placeholders_for_page(&rendered, page_number, total_pages)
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
            ..Default::default()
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
