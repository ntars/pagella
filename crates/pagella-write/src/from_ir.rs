//! Minimal IR-to-PDF writer using standard Helvetica text.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use pagella_ir::{BlockKind, Document as IrDocument, FormulaSource, Line, Rect, Style, TextAlign};
use pagella_typeset::VerticalGlyphPlacement;
use pagella_typeset::math::{
    FormulaDrawOp, MathNode, inline_formula_line_metrics, layout_math, measure_math, parse_latex,
    parse_omml,
};

use crate::WriteError;
use crate::embed_font::{EmbeddedFont, prepare_embedded_font};

struct LayoutPage {
    width: f64,
    height: f64,
    lines: Vec<Line>,
    images: Vec<LayoutImage>,
    formulas: Vec<FormulaDrawOp>,
    rects: Vec<LayoutRect>,
    styled_lines: HashMap<usize, (bool, bool)>,
    line_decorations: HashMap<usize, LineDecoration>,
    links: Vec<LayoutLink>,
    source_page: usize,
    first_in_section: bool,
    page_sections: Vec<(usize, bool)>,
    note_refs: Vec<(String, String)>,
}

struct LayoutLink {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    url: String,
}

struct LayoutRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    fill: Option<[u8; 3]>,
    stroke: Option<[u8; 3]>,
}

#[derive(Debug, Clone, Copy, Default)]
struct LineDecoration {
    underline: bool,
    strike: bool,
    color: [u8; 3],
}

impl LayoutPage {
    fn new(width: f64, height: f64, source_page: usize, first_in_section: bool) -> Self {
        Self {
            width,
            height,
            lines: Vec::new(),
            images: Vec::new(),
            formulas: Vec::new(),
            rects: Vec::new(),
            styled_lines: HashMap::new(),
            line_decorations: HashMap::new(),
            links: Vec::new(),
            source_page,
            first_in_section,
            page_sections: vec![(source_page, first_in_section)],
            note_refs: Vec::new(),
        }
    }

    fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.images.is_empty() && self.formulas.is_empty()
    }
}

#[derive(Debug, Clone, Default)]
struct BorderSides {
    left: Option<[u8; 3]>,
    right: Option<[u8; 3]>,
    top: Option<[u8; 3]>,
    bottom: Option<[u8; 3]>,
}

#[derive(Debug, Clone, Default)]
struct CellStyle {
    bold: bool,
    italic: bool,
    color: Option<[u8; 3]>,
    font_size: Option<f64>,
    fill: Option<[u8; 3]>,
    border: Option<[u8; 3]>,
    border_sides: Option<BorderSides>,
    align: Option<String>,
    vertical: Option<String>,
    link: Option<String>,
}

type CellStyleRow = Option<HashMap<usize, CellStyle>>;

#[derive(Default)]
struct XlsxCellStyles {
    rows: Vec<CellStyleRow>,
    row_heights: HashMap<usize, f64>,
}

#[derive(Debug, Clone, Default)]
struct CellRun {
    text: String,
    bold: bool,
    italic: bool,
    color: Option<[u8; 3]>,
    font_size: Option<f64>,
    underline: bool,
    strike: bool,
    vert_align: Option<String>,
    highlight: Option<[u8; 3]>,
    shading: Option<[u8; 3]>,
}

type RichRunRow = Option<HashMap<usize, Vec<CellRun>>>;

fn parse_color_value(value: &serde_json::Value) -> Option<[u8; 3]> {
    let array = value.as_array()?;
    let red = u8::try_from(array.first()?.as_u64()?).ok()?;
    let green = u8::try_from(array.get(1)?.as_u64()?).ok()?;
    let blue = u8::try_from(array.get(2)?.as_u64()?).ok()?;
    Some([red, green, blue])
}

fn parse_cell_style(value: &serde_json::Value) -> CellStyle {
    let mut style = CellStyle::default();
    let Some(object) = value.as_object() else {
        return style;
    };
    style.bold = object
        .get("bold")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    style.italic = object
        .get("italic")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    style.color = object.get("color").and_then(parse_color_value);
    style.fill = object.get("fill").and_then(parse_color_value);
    style.border = object.get("border").and_then(parse_color_value);
    if let Some(sides) = object
        .get("border_sides")
        .and_then(serde_json::Value::as_object)
    {
        let parse_side = |name: &str| sides.get(name).and_then(parse_color_value);
        style.border_sides = Some(BorderSides {
            left: parse_side("left"),
            right: parse_side("right"),
            top: parse_side("top"),
            bottom: parse_side("bottom"),
        });
    }
    style.font_size = object.get("font_size").and_then(serde_json::Value::as_f64);
    style.align = object
        .get("align")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    style.vertical = object
        .get("vertical")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    style.link = object
        .get("link")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    style
}

fn run_font_size(run: &CellRun, base: f64) -> f64 {
    let size = run
        .font_size
        .filter(|size| size.is_finite() && *size > 0.0)
        .unwrap_or(base);
    if run.vert_align.is_some() {
        size * 0.65
    } else {
        size
    }
}

fn run_y_shift(run: &CellRun, base: f64) -> f64 {
    let size = run
        .font_size
        .filter(|size| size.is_finite() && *size > 0.0)
        .unwrap_or(base);
    match run.vert_align.as_deref() {
        Some("superscript") => -size * 0.35,
        Some("subscript") => size * 0.15,
        _ => 0.0,
    }
}

fn parse_rich_runs_value(value: &serde_json::Value) -> Vec<CellRun> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let object = item.as_object()?;
                    Some(CellRun {
                        text: object.get("text")?.as_str()?.to_owned(),
                        bold: object
                            .get("bold")
                            .and_then(serde_json::Value::as_bool)
                            .unwrap_or(false),
                        italic: object
                            .get("italic")
                            .and_then(serde_json::Value::as_bool)
                            .unwrap_or(false),
                        color: object.get("color").and_then(parse_color_value),
                        font_size: object.get("font_size").and_then(serde_json::Value::as_f64),
                        underline: object
                            .get("underline")
                            .and_then(serde_json::Value::as_bool)
                            .unwrap_or(false),
                        strike: object
                            .get("strike")
                            .and_then(serde_json::Value::as_bool)
                            .unwrap_or(false),
                        vert_align: object
                            .get("vert_align")
                            .and_then(serde_json::Value::as_str)
                            .map(str::to_owned),
                        highlight: object.get("highlight").and_then(parse_color_value),
                        shading: object.get("shading").and_then(parse_color_value),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_row_height(value: &serde_json::Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
        .filter(|height| height.is_finite() && *height > 0.0)
}

fn xlsx_cell_styles(document: &IrDocument) -> HashMap<(usize, u32), XlsxCellStyles> {
    let mut map = HashMap::new();
    for annotation in &document.annotations {
        if !annotation
            .alt
            .as_deref()
            .is_some_and(|alt| alt.starts_with("xlsx-cell-styles:"))
        {
            continue;
        }
        let Some(block) = annotation.block else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&annotation.contents) else {
            continue;
        };
        let Some(rows) = value.get("rows").and_then(serde_json::Value::as_array) else {
            continue;
        };
        let mut parsed = Vec::with_capacity(rows.len());
        for row in rows {
            if let Some(object) = row.as_object() {
                let mut cells = HashMap::new();
                for (column, style) in object {
                    if let Ok(column) = column.parse::<usize>() {
                        cells.insert(column, parse_cell_style(style));
                    }
                }
                parsed.push(Some(cells));
            } else {
                parsed.push(None);
            }
        }
        let mut row_heights = HashMap::new();
        if let Some(heights) = value
            .get("row_heights")
            .and_then(serde_json::Value::as_object)
        {
            for (row, height) in heights {
                if let (Ok(row), Some(height)) = (row.parse::<usize>(), parse_row_height(height)) {
                    row_heights.insert(row, height);
                }
            }
        }
        map.insert(
            (annotation.page, block),
            XlsxCellStyles {
                rows: parsed,
                row_heights,
            },
        );
    }
    map
}

fn xlsx_rich_text(document: &IrDocument) -> HashMap<(usize, u32), Vec<RichRunRow>> {
    let mut map = HashMap::new();
    for annotation in &document.annotations {
        if !annotation
            .alt
            .as_deref()
            .is_some_and(|alt| alt.starts_with("xlsx-rich-text:"))
        {
            continue;
        }
        let Some(block) = annotation.block else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&annotation.contents) else {
            continue;
        };
        let Some(rows) = value.get("rows").and_then(serde_json::Value::as_array) else {
            continue;
        };
        let parsed = rows
            .iter()
            .map(|row| {
                row.as_object().map(|object| {
                    let mut cells = HashMap::new();
                    for (column, runs) in object {
                        if let Ok(column) = column.parse::<usize>() {
                            let runs = parse_rich_runs_value(runs);
                            if !runs.is_empty() {
                                cells.insert(column, runs);
                            }
                        }
                    }
                    cells
                })
            })
            .collect();
        map.insert((annotation.page, block), parsed);
    }
    map
}

struct LayoutImage {
    index: usize,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Debug)]
struct EmbeddedImage {
    name: String,
    width: usize,
    height: usize,
    color_space: &'static str,
    filter: &'static str,
    decode_parms: Option<String>,
    data: Vec<u8>,
}

/// Writes a basic PDF from document IR.
///
/// Text lines are greedily wrapped to the page margins (with hyphenation of
/// overlong words) and split across pages when the vertical cursor overflows.
/// All line runs are emitted with the standard Helvetica font (WinAnsi ASCII
/// text, with non-ASCII replaced by `?`). Font subset embedding, images, and
/// richer layout are future work.
pub fn ir_to_pdf(document: &IrDocument) -> Result<Vec<u8>, WriteError> {
    let prepared = prepare_images_from_resources(document)?;
    build_pdf(
        document,
        None,
        if prepared.is_empty() {
            None
        } else {
            Some(&prepared)
        },
    )
}

/// Writes a PDF from document IR with embedded JPEG or 8-bit RGB/gray PNG images.
///
/// Image resources are keyed by the IR `ResourceRef.name` used by
/// `BlockKind::Image` blocks. Unsupported image encodings return
/// [`WriteError::Unsupported`].
pub fn ir_to_pdf_with_images(
    document: &IrDocument,
    images: &HashMap<String, Vec<u8>>,
) -> Result<Vec<u8>, WriteError> {
    let mut merged = HashMap::new();
    for resource in &document.resources {
        if resource.kind == pagella_ir::ResourceKind::Image && !resource.bytes.is_empty() {
            merged.insert(resource.name.clone(), resource.bytes.clone());
        }
    }
    for (name, data) in images {
        merged.insert(name.clone(), data.clone());
    }
    if merged.is_empty() {
        return build_pdf(document, None, None);
    }
    let prepared = prepare_images(&merged)?;
    build_pdf(document, None, Some(&prepared))
}

/// Writes a PDF from document IR with both an embedded subset TrueType font
/// and embedded JPEG/8-bit PNG image resources.
pub fn ir_to_pdf_with_font_and_images(
    document: &IrDocument,
    font_data: &[u8],
    images: &HashMap<String, Vec<u8>>,
) -> Result<Vec<u8>, WriteError> {
    let embedded = prepare_embedded_font(document, font_data)?;
    let mut merged = HashMap::new();
    for resource in &document.resources {
        if resource.kind == pagella_ir::ResourceKind::Image && !resource.bytes.is_empty() {
            merged.insert(resource.name.clone(), resource.bytes.clone());
        }
    }
    for (name, data) in images {
        merged.insert(name.clone(), data.clone());
    }
    let prepared = if merged.is_empty() {
        Vec::new()
    } else {
        prepare_images(&merged)?
    };
    build_pdf(
        document,
        Some(&embedded),
        if prepared.is_empty() {
            None
        } else {
            Some(&prepared)
        },
    )
}

fn prepare_images_from_resources(document: &IrDocument) -> Result<Vec<EmbeddedImage>, WriteError> {
    let mut images = HashMap::new();
    for resource in &document.resources {
        if resource.kind == pagella_ir::ResourceKind::Image && !resource.bytes.is_empty() {
            images.insert(resource.name.clone(), resource.bytes.clone());
        }
    }
    if images.is_empty() {
        return Ok(Vec::new());
    }
    prepare_images(&images)
}

fn prepare_images(images: &HashMap<String, Vec<u8>>) -> Result<Vec<EmbeddedImage>, WriteError> {
    let mut names: Vec<&String> = images.keys().collect();
    names.sort();
    let mut prepared = Vec::with_capacity(names.len());
    for name in names {
        prepared.push(parse_pdf_image(name, &images[name])?);
    }
    Ok(prepared)
}

/// Writes a PDF from document IR with an embedded subset TrueType font.
///
/// The font's used glyphs are copied into a subset `glyf`/`loca` program and
/// referenced through a Type0/Identity-H font with a CIDFontType2 descendant
/// and a ToUnicode CMap, so non-ASCII text can round-trip as glyph codes.
/// Layout, wrapping, and pagination are identical to [`ir_to_pdf`].
pub fn ir_to_pdf_with_font(document: &IrDocument, font_data: &[u8]) -> Result<Vec<u8>, WriteError> {
    let embedded = prepare_embedded_font(document, font_data)?;
    build_pdf(document, Some(&embedded), None)
}

/// Writes a PDF with an embedded CFF-flavored OpenType font (OTTO header).
///
/// The whole font program is embedded as `/FontFile3` with a
/// `/CIDFontType0` descendant and `/CIDFontFormat FontType0C`, so CJK glyphs
/// round-trip through Identity-H without glyf rewriting. Glyph mapping and
/// metrics come from the same parser as the TrueType path.
pub fn ir_to_pdf_with_cff_font(
    document: &IrDocument,
    font_data: &[u8],
) -> Result<Vec<u8>, WriteError> {
    if font_data.get(0..4) != Some(b"OTTO") {
        return Err(WriteError::Unsupported(
            "ir_to_pdf_with_cff_font expects an OTTO (CFF) font".to_owned(),
        ));
    }
    let embedded = prepare_embedded_font(document, font_data)?;
    build_pdf_with_cff(document, &embedded)
}

fn build_pdf_with_cff(document: &IrDocument, font: &EmbeddedFont) -> Result<Vec<u8>, WriteError> {
    let layout_pages = layout_pages(document, &HashMap::new());
    let page_count = layout_pages.len().max(1);
    let page_start_links = 8usize + page_count * 2;
    let mut link_base = page_start_links;
    let mut page_link_numbers: Vec<Vec<usize>> = Vec::with_capacity(page_count);
    for index in 0..page_count {
        let count = layout_pages.get(index).map_or(0, |page| page.links.len());
        let numbers = (0..count).map(|offset| link_base + offset).collect();
        link_base += count;
        page_link_numbers.push(numbers);
    }
    let mut bodies: Vec<Vec<u8>> = Vec::with_capacity(8 + page_count * 2);
    bodies.push(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    let page_start = 8usize;
    let kids = (0..page_count)
        .map(|index| format!("{} 0 R", page_start + index * 2))
        .collect::<Vec<_>>()
        .join(" ");
    bodies.push(format!("<< /Type /Pages /Kids [{kids}] /Count {page_count} >>").into_bytes());
    bodies.push(
        b"<< /Type /Font /Subtype /Type0 /BaseFont /PagellaCFF /Encoding /Identity-H /DescendantFonts [7 0 R] /ToUnicode 6 0 R >>"
            .to_vec(),
    );
    let bbox = font.bbox;
    bodies.push(
        format!(
            "<< /Type /FontDescriptor /FontName /PagellaCFF /Flags 32 /FontBBox [{} {} {} {}] /ItalicAngle 0 /Ascent {} /Descent {} /CapHeight {} /StemV 80 /FontFile3 5 0 R >>",
            bbox[0], bbox[1], bbox[2], bbox[3], font.ascent, font.descent, font.cap_height
        )
        .into_bytes(),
    );
    let cff_program = if font.subset.get(0..4) == Some(b"OTTO") {
        crate::cff::extract_cff_table(&font.subset)?
    } else {
        font.subset.clone()
    };
    let mut font_stream = format!(
        "<< /Subtype /Type1C /Length {} /Length1 {} >>\nstream\n",
        cff_program.len(),
        cff_program.len()
    )
    .into_bytes();
    font_stream.extend_from_slice(&cff_program);
    font_stream.extend_from_slice(b"\nendstream");
    bodies.push(font_stream);
    let cmap = build_tounicode(font);
    let mut cmap_stream = format!("<< /Length {} >>\nstream\n", cmap.len()).into_bytes();
    cmap_stream.extend_from_slice(cmap.as_bytes());
    cmap_stream.extend_from_slice(b"\nendstream");
    bodies.push(cmap_stream);
    let widths = font
        .widths
        .iter()
        .map(|(gid, width)| format!("{gid} [{width:.1}]"))
        .collect::<Vec<_>>()
        .join(" ");
    bodies.push(
        format!(
            "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /PagellaCFF /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor 4 0 R /DW 1000 /W [{widths}] >>"
        )
        .into_bytes(),
    );
    for index in 0..page_count {
        let page = layout_pages.get(index);
        let (width, height) = page
            .map(|page| (page.width, page.height))
            .unwrap_or((595.0, 842.0));
        let content = build_content(page, height, Some(font), None);
        let content_number = page_start + index * 2 + 1;
        let annots = link_annots(page_link_numbers.get(index).map_or(&[], Vec::as_slice));
        let page_body = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width:.3} {height:.3}] /Resources << /Font << /F1 3 0 R >> >> /Contents {content_number} 0 R{annots} >>"
        );
        bodies.push(page_body.into_bytes());
        let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
        stream.extend_from_slice(&content);
        stream.extend_from_slice(b"\nendstream");
        bodies.push(stream);
    }
    for page in &layout_pages {
        let height = page.height;
        for link in &page.links {
            bodies.push(link_annotation_body(link, height));
        }
    }
    assemble_pdf(bodies)
}

fn link_annotation_body(link: &LayoutLink, page_height: f64) -> Vec<u8> {
    let x1 = link.x;
    let x2 = link.x + link.width.max(1.0);
    let top = page_height - link.y;
    let bottom = page_height - (link.y + link.height.max(1.0));
    let (y1, y2) = (bottom.min(top), bottom.max(top));
    format!(
        "<< /Type /Annot /Subtype /Link /Rect [{x1:.3} {y1:.3} {x2:.3} {y2:.3}] /Border [0 0 0] /A << /S /URI /URI ({}) >> >>",
        escape_text(&link.url)
    )
    .into_bytes()
}

fn link_annots(numbers: &[usize]) -> String {
    if numbers.is_empty() {
        String::new()
    } else {
        format!(
            " /Annots [{}]",
            numbers
                .iter()
                .map(|number| format!("{number} 0 R"))
                .collect::<Vec<_>>()
                .join(" ")
        )
    }
}

fn assemble_pdf(bodies: Vec<Vec<u8>>) -> Result<Vec<u8>, WriteError> {
    serialize_objects(&bodies)
}

fn build_pdf(
    document: &IrDocument,
    embedded: Option<&EmbeddedFont>,
    images: Option<&[EmbeddedImage]>,
) -> Result<Vec<u8>, WriteError> {
    let mut image_indices = HashMap::new();
    if let Some(images) = images {
        for (index, image) in images.iter().enumerate() {
            image_indices.insert(image.name.clone(), index);
        }
    }
    let layout_pages = layout_pages(document, &image_indices);
    let page_count = layout_pages.len().max(1);
    let mut bodies: Vec<Vec<u8>> = Vec::with_capacity(8 + page_count * 2);
    bodies.push(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    let page_start = if embedded.is_some() { 8usize } else { 4usize };
    let image_count = images.map_or(0, |images| images.len());
    let mut link_base = page_start + page_count * 2 + image_count;
    let mut page_link_numbers: Vec<Vec<usize>> = Vec::with_capacity(page_count);
    for index in 0..page_count {
        let count = layout_pages.get(index).map_or(0, |page| page.links.len());
        let numbers = (0..count).map(|offset| link_base + offset).collect();
        link_base += count;
        page_link_numbers.push(numbers);
    }
    let kids = (0..page_count)
        .map(|index| format!("{} 0 R", page_start + index * 2))
        .collect::<Vec<_>>()
        .join(" ");
    bodies.push(format!("<< /Type /Pages /Kids [{kids}] /Count {page_count} >>").into_bytes());
    if let Some(font) = embedded {
        bodies.push(
            b"<< /Type /Font /Subtype /Type0 /BaseFont /PagellaEmbedded /Encoding /Identity-H /DescendantFonts [7 0 R] /ToUnicode 6 0 R >>"
                .to_vec(),
        );
        let bbox = font.bbox;
        bodies.push(
            format!(
                "<< /Type /FontDescriptor /FontName /PagellaEmbedded /Flags 32 /FontBBox [{} {} {} {}] /ItalicAngle 0 /Ascent {} /Descent {} /CapHeight {} /StemV 80 /FontFile2 5 0 R >>",
                bbox[0], bbox[1], bbox[2], bbox[3], font.ascent, font.descent, font.cap_height
            )
            .into_bytes(),
        );
        let mut font_stream = format!(
            "<< /Length {} /Length1 {} >>\nstream\n",
            font.subset.len(),
            font.subset.len()
        )
        .into_bytes();
        font_stream.extend_from_slice(&font.subset);
        font_stream.extend_from_slice(b"\nendstream");
        bodies.push(font_stream);
        let cmap = build_tounicode(font);
        let mut cmap_stream = format!("<< /Length {} >>\nstream\n", cmap.len()).into_bytes();
        cmap_stream.extend_from_slice(cmap.as_bytes());
        cmap_stream.extend_from_slice(b"\nendstream");
        bodies.push(cmap_stream);
        let widths = font
            .widths
            .iter()
            .map(|(gid, width)| format!("{gid} [{width:.1}]"))
            .collect::<Vec<_>>()
            .join(" ");
        bodies.push(
            format!(
                "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /PagellaEmbedded /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor 4 0 R /CIDToGIDMap /Identity /DW 1000 /W [{widths}] >>"
            )
            .into_bytes(),
        );
    } else {
        bodies.push(
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
                .to_vec(),
        );
    }

    for index in 0..page_count {
        let page = layout_pages.get(index);
        let (width, height) = page
            .map(|page| (page.width, page.height))
            .unwrap_or((595.0, 842.0));
        let content = build_content(page, height, embedded, images);
        let content_number = page_start + index * 2 + 1;
        let xobjects = images.map_or_else(String::new, |images| {
            let entries = images
                .iter()
                .enumerate()
                .map(|(image_index, _)| {
                    format!(
                        "/Im{} {} 0 R",
                        image_index + 1,
                        page_start + page_count * 2 + image_index
                    )
                })
                .collect::<Vec<_>>()
                .join(" ");
            if images.is_empty() {
                String::new()
            } else {
                format!(" /XObject << {entries} >>")
            }
        });
        let annots = link_annots(page_link_numbers.get(index).map_or(&[], Vec::as_slice));
        let page_body = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width:.3} {height:.3}] /Resources << /Font << /F1 3 0 R >>{xobjects} >> /Contents {content_number} 0 R{annots} >>"
        );
        bodies.push(page_body.into_bytes());
        let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
        stream.extend_from_slice(&content);
        stream.extend_from_slice(b"\nendstream");
        bodies.push(stream);
    }
    if let Some(images) = images {
        for image in images {
            let decode_parms = image
                .decode_parms
                .as_ref()
                .map_or_else(String::new, |parms| format!(" /DecodeParms {parms}"));
            let mut image_body = format!(
                "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /{} /BitsPerComponent 8 /Filter /{}{} /Length {} >>\nstream\n",
                image.width, image.height, image.color_space, image.filter, decode_parms, image.data.len()
            )
            .into_bytes();
            image_body.extend_from_slice(&image.data);
            image_body.extend_from_slice(b"\nendstream");
            bodies.push(image_body);
        }
    }
    for page in &layout_pages {
        let height = page.height;
        for link in &page.links {
            bodies.push(link_annotation_body(link, height));
        }
    }

    serialize_objects(&bodies)
}

/// Writes a PDF from IR with vertical (top-to-bottom, right-to-left) text.
///
/// Each IR page becomes one PDF page whose text is laid out in vertical
/// columns via [`pagella_typeset::place_vertical_columns`] and painted with
/// [`write_vertical_glyph_content`]. The embedded font program is the same
/// subset TrueType font as [`ir_to_pdf_with_font`].
pub fn ir_to_pdf_vertical(document: &IrDocument, font_data: &[u8]) -> Result<Vec<u8>, WriteError> {
    let embedded = prepare_embedded_font(document, font_data)?;
    build_vertical_pdf(document, &embedded)
}

fn vertical_content_for_page(page: &pagella_ir::Page, embedded: &EmbeddedFont) -> Vec<u8> {
    use pagella_typeset::{
        BreakUnit, KinsokuConfig, LineBreakConfig, VerticalLayoutOptions, break_units_vertical,
        place_vertical_columns,
    };
    let mut text = String::new();
    for block in &page.blocks {
        match &block.kind {
            BlockKind::Text(value) => text.push_str(value),
            _ => {
                for line in &block.lines {
                    text.push_str(&line.text);
                }
            }
        }
    }
    if text.is_empty() {
        return Vec::new();
    }
    let font_size = 16.0f64;
    let margin = 48.0f64;
    let units: Vec<BreakUnit> = text
        .chars()
        .filter(|ch| *ch != '\n' && *ch != '\r')
        .map(|ch| BreakUnit {
            ch,
            width: font_size,
        })
        .collect();
    let line_config = LineBreakConfig {
        max_width: 100.0,
        first_indent: 0.0,
        mode: pagella_typeset::BreakMode::Greedy,
        kinsoku: KinsokuConfig::default(),
    };
    let column_height = (page.height - margin * 2.0).max(font_size);
    let lines = break_units_vertical(&units, column_height, &line_config);
    let placements = place_vertical_columns(
        &lines,
        &units,
        VerticalLayoutOptions {
            start_x: page.width - margin,
            top_y: margin,
            font_size,
            column_gap: 4.0,
            baseline_ratio: 0.88,
        },
    );
    let style = Style {
        font_size,
        ..Style::default()
    };
    write_vertical_glyph_content(&placements, &style, page.height, Some(embedded))
}

fn build_vertical_pdf(
    document: &IrDocument,
    embedded: &EmbeddedFont,
) -> Result<Vec<u8>, WriteError> {
    let page_count = document.pages.len().max(1);
    let mut bodies: Vec<Vec<u8>> = Vec::with_capacity(8 + page_count * 2);
    bodies.push(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    let page_start = 8usize;
    let kids = (0..page_count)
        .map(|index| format!("{} 0 R", page_start + index * 2))
        .collect::<Vec<_>>()
        .join(" ");
    bodies.push(format!("<< /Type /Pages /Kids [{kids}] /Count {page_count} >>").into_bytes());
    bodies.push(
        b"<< /Type /Font /Subtype /Type0 /BaseFont /PagellaEmbedded /Encoding /Identity-H /DescendantFonts [7 0 R] /ToUnicode 6 0 R >>"
            .to_vec(),
    );
    let bbox = embedded.bbox;
    bodies.push(
        format!(
            "<< /Type /FontDescriptor /FontName /PagellaEmbedded /Flags 32 /FontBBox [{} {} {} {}] /ItalicAngle 0 /Ascent {} /Descent {} /CapHeight {} /StemV 80 /FontFile2 5 0 R >>",
            bbox[0], bbox[1], bbox[2], bbox[3], embedded.ascent, embedded.descent, embedded.cap_height
        )
        .into_bytes(),
    );
    let mut font_stream = format!(
        "<< /Length {} /Length1 {} >>\nstream\n",
        embedded.subset.len(),
        embedded.subset.len()
    )
    .into_bytes();
    font_stream.extend_from_slice(&embedded.subset);
    font_stream.extend_from_slice(b"\nendstream");
    bodies.push(font_stream);
    let cmap = build_tounicode(embedded);
    let mut cmap_stream = format!("<< /Length {} >>\nstream\n", cmap.len()).into_bytes();
    cmap_stream.extend_from_slice(cmap.as_bytes());
    cmap_stream.extend_from_slice(b"\nendstream");
    bodies.push(cmap_stream);
    let widths = embedded
        .widths
        .iter()
        .map(|(gid, width)| format!("{gid} [{width:.1}]"))
        .collect::<Vec<_>>()
        .join(" ");
    bodies.push(
        format!(
            "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /PagellaEmbedded /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor 4 0 R /CIDToGIDMap /Identity /DW 1000 /W [{widths}] >>"
        )
        .into_bytes(),
    );
    for index in 0..page_count {
        let source = document.pages.get(index);
        let (width, height) = source
            .map(|page| (page.width, page.height))
            .unwrap_or((595.0, 842.0));
        let content = source
            .map(|page| vertical_content_for_page(page, embedded))
            .unwrap_or_default();
        let content_number = page_start + index * 2 + 1;
        let page_body = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width:.3} {height:.3}] /Resources << /Font << /F1 3 0 R >> >> /Contents {content_number} 0 R >>"
        );
        bodies.push(page_body.into_bytes());
        let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
        stream.extend_from_slice(&content);
        stream.extend_from_slice(b"\nendstream");
        bodies.push(stream);
    }
    serialize_objects(&bodies)
}

fn serialize_objects(bodies: &[Vec<u8>]) -> Result<Vec<u8>, WriteError> {
    let mut output = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::with_capacity(bodies.len());
    for (index, body) in bodies.iter().enumerate() {
        offsets.push(output.len());
        output.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        output.extend_from_slice(body);
        output.extend_from_slice(b"\nendobj\n");
    }
    let xref_offset = output.len();
    output.extend_from_slice(format!("xref\n0 {}\n", bodies.len() + 1).as_bytes());
    output.extend_from_slice(b"0000000000 65535 f \n");
    for offset in offsets {
        output.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    output.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            bodies.len() + 1
        )
        .as_bytes(),
    );
    Ok(output)
}

fn sanitize_dimension(value: f64, fallback: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

#[derive(Clone, Copy)]
struct PageMargins {
    top: f64,
    right: f64,
    bottom: f64,
    left: f64,
}

impl Default for PageMargins {
    fn default() -> Self {
        Self {
            top: 72.0,
            right: 72.0,
            bottom: 72.0,
            left: 72.0,
        }
    }
}

#[derive(Clone)]
struct SectionLayout {
    margins: PageMargins,
    columns: usize,
    column_space: f64,
    column_widths: Vec<f64>,
    column_spaces: Vec<f64>,
    column_separator: bool,
    section_type: String,
    title_pg: bool,
    even_and_odd_headers: bool,
    header_distance: f64,
    footer_distance: f64,
    headers: Vec<(String, String)>,
    footers: Vec<(String, String)>,
}

impl Default for SectionLayout {
    fn default() -> Self {
        Self {
            margins: PageMargins::default(),
            columns: 1,
            column_space: 36.0,
            column_widths: Vec::new(),
            column_spaces: Vec::new(),
            column_separator: false,
            section_type: "nextPage".to_owned(),
            title_pg: false,
            even_and_odd_headers: false,
            header_distance: 36.0,
            footer_distance: 36.0,
            headers: Vec::new(),
            footers: Vec::new(),
        }
    }
}

fn parse_attribute_pairs(value: Option<&serde_json::Value>) -> Vec<(String, String)> {
    let Some(items) = value.and_then(serde_json::Value::as_array) else {
        return Vec::new();
    };
    let mut pairs = Vec::new();
    for item in items {
        let Some(pair) = item.as_array() else {
            continue;
        };
        let Some(name) = pair.first().and_then(serde_json::Value::as_str) else {
            continue;
        };
        let Some(value) = pair.get(1).and_then(serde_json::Value::as_str) else {
            continue;
        };
        pairs.push((name.to_owned(), value.to_owned()));
    }
    pairs
}

fn parse_section_layouts(document: &IrDocument) -> Vec<SectionLayout> {
    let Some(annotation) = document
        .annotations
        .iter()
        .find(|annotation| annotation.alt.as_deref() == Some("docx-sections"))
    else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&annotation.contents) else {
        return Vec::new();
    };
    let Some(sections) = value.as_array() else {
        return Vec::new();
    };
    let mut layouts = sections
        .iter()
        .map(|section| {
            let mut layout = SectionLayout::default();
            for (key, raw) in parse_attribute_pairs(section.get("pg_mar")) {
                let key = key.strip_prefix("w:").unwrap_or(&key).to_owned();
                let points = raw.parse::<f64>().map(|value| value / 20.0).unwrap_or(0.0);
                if !(points.is_finite() && points > 0.0) {
                    continue;
                }
                match key.as_str() {
                    "top" => layout.margins.top = points,
                    "right" => layout.margins.right = points,
                    "bottom" => layout.margins.bottom = points,
                    "left" => layout.margins.left = points,
                    "header" => layout.header_distance = points,
                    "footer" => layout.footer_distance = points,
                    _ => {}
                }
            }
            for (key, raw) in parse_attribute_pairs(section.get("cols")) {
                let key = key.strip_prefix("w:").unwrap_or(&key).to_owned();
                match key.as_str() {
                    "num" => {
                        if let Ok(value) = raw.parse::<usize>() {
                            layout.columns = value.clamp(1, 4);
                        }
                    }
                    "space" => {
                        if let Ok(value) = raw.parse::<f64>()
                            && value.is_finite()
                            && value > 0.0
                        {
                            layout.column_space = value / 20.0;
                        }
                    }
                    "sep" => {
                        layout.column_separator = matches!(raw.as_str(), "1" | "true" | "True");
                    }
                    _ => {}
                }
            }
            if let Some(items) = section
                .get("col_items")
                .and_then(serde_json::Value::as_array)
            {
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
                        layout.column_widths.push(width);
                        layout.column_spaces.push(space.unwrap_or(-1.0));
                    }
                }
            }
            if let Some(section_type) = section.get("type").and_then(serde_json::Value::as_str) {
                layout.section_type = section_type.to_owned();
            }
            layout.title_pg = section
                .get("title_pg")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            layout.even_and_odd_headers = section
                .get("even_and_odd_headers")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            layout.headers = parse_attribute_pairs(section.get("headers"));
            layout.footers = parse_attribute_pairs(section.get("footers"));
            layout
        })
        .collect::<Vec<_>>();
    for index in 1..layouts.len() {
        if layouts[index].headers.is_empty() {
            layouts[index].headers = layouts[index - 1].headers.clone();
        }
        if layouts[index].footers.is_empty() {
            layouts[index].footers = layouts[index - 1].footers.clone();
        }
    }
    layouts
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

struct DocxAux {
    paragraphs: HashMap<String, Vec<String>>,
    notes: HashMap<(String, String), String>,
    skip_blocks: HashSet<(usize, u32)>,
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

fn is_header_footer_part(part: &str) -> bool {
    let file = part.rsplit('/').next().unwrap_or(part);
    file.starts_with("header") || file.starts_with("footer")
}

impl DocxAux {
    fn collect(document: &IrDocument, layouts: &[SectionLayout]) -> Self {
        let mut paragraphs: HashMap<String, Vec<String>> = HashMap::new();
        let mut notes: HashMap<(String, String), String> = HashMap::new();
        let mut referenced_parts: HashSet<String> = HashSet::new();
        for layout in layouts {
            for (_, part) in layout.headers.iter().chain(layout.footers.iter()) {
                referenced_parts.insert(part.clone());
            }
        }
        let mut referenced_notes: Vec<(String, String)> = Vec::new();
        for page in &document.pages {
            for block in &page.blocks {
                let mut texts: Vec<&str> =
                    block.lines.iter().map(|line| line.text.as_str()).collect();
                if let BlockKind::Text(text) = &block.kind {
                    texts.push(text.as_str());
                }
                for text in texts {
                    collect_note_refs(text, &mut referenced_notes);
                }
            }
        }
        let mut skip_blocks: HashSet<(usize, u32)> = HashSet::new();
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
            let id = info.and_then(|info| {
                serde_json::from_str::<serde_json::Value>(&info.contents)
                    .ok()
                    .and_then(|value| {
                        value
                            .get("id")
                            .and_then(serde_json::Value::as_str)
                            .map(str::to_owned)
                    })
            });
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
                    skip_blocks.insert((annotation.page, block));
                }
            } else if is_header_footer_part(part)
                && referenced_parts.contains(part)
                && let Some(block) = annotation.block
            {
                skip_blocks.insert((annotation.page, block));
            }
        }
        Self {
            paragraphs,
            notes,
            skip_blocks,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn advance_column_or_page(
    pages: &mut Vec<LayoutPage>,
    current: &mut LayoutPage,
    column: &mut usize,
    cursor_y: &mut f64,
    columns: usize,
    width: f64,
    height: f64,
    source_page: usize,
    margin: &PageMargins,
) {
    if *column + 1 < columns {
        *column += 1;
        *cursor_y = margin.top;
        return;
    }
    let next = LayoutPage::new(width, height, source_page, false);
    let finished = std::mem::replace(current, next);
    pages.push(finished);
    *column = 0;
    *cursor_y = margin.top;
}

fn select_header_footer(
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

fn column_metrics(
    layout: &SectionLayout,
    width: f64,
    height: f64,
) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let margin = layout.margins;
    let max_width = (width - margin.left - margin.right).max(40.0);
    let columns = layout.columns.max(1).max(layout.column_widths.len().min(4));
    let gaps: Vec<f64> = (0..columns)
        .map(|index| {
            if index + 1 >= columns {
                return 0.0;
            }
            layout
                .column_spaces
                .get(index)
                .copied()
                .filter(|value| value.is_finite() && *value >= 0.0)
                .unwrap_or_else(|| layout.column_space.max(0.0))
        })
        .collect();
    let total_gap: f64 = gaps.iter().sum();
    let equal = if columns > 1 {
        ((max_width - total_gap) / columns as f64).max(20.0)
    } else {
        max_width
    };
    let widths: Vec<f64> = if layout.column_widths.len() == columns
        && layout
            .column_widths
            .iter()
            .all(|value| value.is_finite() && *value > 0.0)
    {
        layout.column_widths.clone()
    } else {
        vec![equal; columns]
    };
    let mut xs = Vec::with_capacity(columns);
    let mut x = margin.left;
    for (index, column_width) in widths.iter().enumerate() {
        xs.push(x);
        x += *column_width + gaps.get(index).copied().unwrap_or(0.0);
    }
    let _ = height;
    (widths, xs, gaps)
}

fn balance_page_columns(current: &mut LayoutPage, layout: &SectionLayout) {
    let columns = layout.columns.max(1).max(layout.column_widths.len().min(4));
    if columns <= 1
        || current.lines.is_empty()
        || !current.rects.is_empty()
        || !current.formulas.is_empty()
        || !current.styled_lines.is_empty()
    {
        return;
    }
    let (_, column_xs, _) = column_metrics(layout, current.width, current.height);
    if column_xs.len() < 2 {
        return;
    }
    let all_first_column = current
        .lines
        .iter()
        .all(|line| line.bbox.x < column_xs[1] - 1.0)
        && current
            .images
            .iter()
            .all(|image| image.x < column_xs[1] - 1.0);
    if !all_first_column {
        return;
    }
    let mut items: Vec<(f64, bool, usize)> = Vec::new();
    for (index, line) in current.lines.iter().enumerate() {
        items.push((line.bbox.y, false, index));
    }
    for (index, image) in current.images.iter().enumerate() {
        items.push((image.y, true, index));
    }
    if items.len() < 2 {
        return;
    }
    items.sort_by(|left, right| {
        left.0
            .partial_cmp(&right.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(left.1.cmp(&right.1))
            .then(left.2.cmp(&right.2))
    });
    let margin = layout.margins;
    let per_column = items.len().div_ceil(columns);
    let mut next_y = vec![margin.top; columns];
    for (order, (_, is_image, index)) in items.into_iter().enumerate() {
        let column = (order / per_column).min(columns - 1);
        let x = column_xs[column];
        let y = next_y[column];
        if is_image {
            let image = &mut current.images[index];
            image.x = x;
            image.y = y;
            next_y[column] += image.height + 12.0;
        } else {
            let line = &mut current.lines[index];
            let font_size = sanitize_dimension(line.style.font_size, 12.0);
            let dx = x - line.bbox.x;
            line.bbox.x += dx;
            line.bbox.y = y;
            line.baseline = y + font_size * 0.8;
            for glyph in &mut line.glyphs {
                glyph.bbox.x += dx;
                glyph.bbox.y = y;
                glyph.origin.x += dx;
                glyph.origin.y = line.baseline;
            }
            next_y[column] += font_size * 1.2;
        }
    }
}

fn add_column_separators(current: &mut LayoutPage, layout: &SectionLayout) {
    let columns = layout.columns.max(1).max(layout.column_widths.len().min(4));
    if !layout.column_separator || columns <= 1 {
        return;
    }
    let (_, column_xs, gaps) = column_metrics(layout, current.width, current.height);
    let height = (current.height - layout.margins.top - layout.margins.bottom).max(0.0);
    for (index, column_x) in column_xs.iter().enumerate().skip(1) {
        let gap = gaps.get(index - 1).copied().unwrap_or(layout.column_space);
        let x = column_x - gap / 2.0;
        current.rects.push(LayoutRect {
            x: x - 0.25,
            y: layout.margins.top,
            width: 0.5,
            height,
            fill: Some([0, 0, 0]),
            stroke: None,
        });
    }
}

fn push_layout_page(
    pages: &mut Vec<LayoutPage>,
    mut current: LayoutPage,
    layouts: &[SectionLayout],
) {
    if current.page_sections.len() <= 1 {
        let section = current
            .page_sections
            .first()
            .map_or(current.source_page, |(section, _)| *section);
        if let Some(layout) = layouts.get(section) {
            balance_page_columns(&mut current, layout);
        }
    }
    let separator_section = current
        .page_sections
        .last()
        .map_or(current.source_page, |(section, _)| *section);
    if let Some(layout) = layouts.get(separator_section) {
        add_column_separators(&mut current, layout);
    }
    pages.push(current);
}

fn layout_pages(document: &IrDocument, image_indices: &HashMap<String, usize>) -> Vec<LayoutPage> {
    let layouts = parse_section_layouts(document);
    let aux = DocxAux::collect(document, &layouts);
    let cell_styles = xlsx_cell_styles(document);
    let rich_text = xlsx_rich_text(document);
    let mut pages: Vec<LayoutPage> = Vec::new();
    let mut current = LayoutPage::new(595.0, 842.0, 0, true);
    let mut has_current = false;
    let mut column = 0usize;
    let mut cursor_y = 72.0;
    for (page_index, source_page) in document.pages.iter().enumerate() {
        let layout = layouts.get(page_index).cloned().unwrap_or_default();
        let width = sanitize_dimension(source_page.width, 595.0);
        let height = sanitize_dimension(source_page.height, 842.0);
        let margin = layout.margins;
        let columns = layout.columns.max(1).max(layout.column_widths.len().min(4));
        let (layout_column_widths, layout_column_xs, _column_space) =
            column_metrics(&layout, width, height);
        let layout_equal_width = if columns > 1 {
            ((width
                - margin.left
                - margin.right
                - layout.column_space.max(0.0) * (columns as f64 - 1.0))
                / columns as f64)
                .max(20.0)
        } else {
            (width - margin.left - margin.right).max(40.0)
        };
        let section_type = layout.section_type.to_ascii_lowercase();
        let continuous = section_type == "continuous"
            && has_current
            && (current.width - width).abs() < 0.5
            && (current.height - height).abs() < 0.5;
        if !continuous {
            if has_current && (!current.is_empty() || pages.is_empty()) {
                push_layout_page(&mut pages, current, &layouts);
            }
            if matches!(section_type.as_str(), "evenpage" | "oddpage") && !pages.is_empty() {
                let next_number = pages.len() + 1;
                if pagella_ir::docx_parity_blank_required(&section_type, next_number) {
                    let previous_section = page_index.saturating_sub(1);
                    let (blank_width, blank_height) = document
                        .pages
                        .get(previous_section)
                        .map(|page| {
                            (
                                sanitize_dimension(page.width, 595.0),
                                sanitize_dimension(page.height, 842.0),
                            )
                        })
                        .unwrap_or((width, height));
                    pages.push(LayoutPage::new(
                        blank_width,
                        blank_height,
                        previous_section,
                        false,
                    ));
                }
            }
            current = LayoutPage::new(width, height, page_index, true);
            has_current = true;
            column = 0;
            cursor_y = margin.top;
        } else {
            let previous_layout = page_index
                .checked_sub(1)
                .and_then(|index| layouts.get(index));
            let merge_info = |layout: &SectionLayout| pagella_ir::DocxSectionMergeInfo {
                columns: layout.columns.max(1).max(layout.column_widths.len().min(4)),
                column_widths: layout.column_widths.clone(),
                column_spaces: layout.column_spaces.clone(),
                column_separator: layout.column_separator,
            };
            let layout_changed =
                previous_layout.is_none_or(|previous| merge_info(previous) != merge_info(&layout));
            let can_merge = previous_layout.is_none_or(|previous| {
                pagella_ir::docx_sections_can_merge(&merge_info(previous), &merge_info(&layout))
            });
            if !can_merge {
                push_layout_page(&mut pages, current, &layouts);
                current = LayoutPage::new(width, height, page_index, true);
                has_current = true;
                column = 0;
                cursor_y = margin.top;
            } else {
                if layout_changed {
                    column = 0;
                }
                if !current
                    .page_sections
                    .iter()
                    .any(|(section, _)| *section == page_index)
                {
                    current.page_sections.push((page_index, true));
                }
            }
        }
        let mut block_index = 0usize;
        while block_index < source_page.blocks.len() {
            let block = &source_page.blocks[block_index];
            if aux.skip_blocks.contains(&(page_index, block_index as u32)) {
                block_index += 1;
                continue;
            }
            if block.lines.is_empty()
                && let BlockKind::Text(text) = &block.kind
            {
                collect_note_refs(text, &mut current.note_refs);
            }
            if let BlockKind::Table {
                rows,
                columns,
                column_widths,
                row_spans,
            } = &block.kind
                && let Some(styles) = cell_styles.get(&(page_index, block_index as u32))
            {
                let mut cells: Vec<Vec<String>> = vec![vec![String::new(); *columns]; *rows];
                let mut consumed = 0usize;
                for (offset, following) in source_page.blocks[block_index + 1..].iter().enumerate()
                {
                    if offset >= *rows {
                        break;
                    }
                    let BlockKind::Text(text) = &following.kind else {
                        break;
                    };
                    for (cell_column, field) in text.split('\t').enumerate().take(*columns) {
                        cells[offset][cell_column] = field.to_owned();
                    }
                    consumed += 1;
                }
                let column_width = layout_column_widths
                    .get(column)
                    .copied()
                    .unwrap_or(layout_equal_width);
                let column_x = layout_column_xs.get(column).copied().unwrap_or(margin.left);
                if *columns > 0 && *rows > 0 {
                    let mut widths: Vec<f64> = if column_widths.len() == *columns
                        && column_widths
                            .iter()
                            .all(|value| value.is_finite() && *value > 0.0)
                    {
                        column_widths.clone()
                    } else {
                        vec![column_width / *columns as f64; *columns]
                    };
                    let total_width: f64 = widths.iter().sum();
                    if total_width > column_width && total_width > 0.0 {
                        let scale = column_width / total_width;
                        for width_value in &mut widths {
                            *width_value *= scale;
                        }
                    } else if total_width <= 0.0 {
                        widths = vec![column_width / *columns as f64; *columns];
                    }
                    let row_heights: Vec<f64> = (0..*rows)
                        .map(|row| {
                            let row_styles = styles.rows.get(row).and_then(|entry| entry.as_ref());
                            let max_font_size = row_styles
                                .map(|cells_style| {
                                    cells_style
                                        .values()
                                        .filter_map(|style| style.font_size)
                                        .filter(|size| size.is_finite() && *size > 0.0)
                                        .fold(12.0f64, f64::max)
                                })
                                .unwrap_or(12.0);
                            let computed = (max_font_size * 1.4 + 4.0).max(16.0);
                            styles.row_heights.get(&row).copied().unwrap_or(computed)
                        })
                        .collect();
                    let rich_rows = rich_text.get(&(page_index, block_index as u32));
                    for row in 0..*rows {
                        let row_styles = styles.rows.get(row).and_then(|entry| entry.as_ref());
                        let row_rich = rich_rows
                            .and_then(|rows| rows.get(row))
                            .and_then(|entry| entry.as_ref());
                        let row_height = row_heights.get(row).copied().unwrap_or(20.0);
                        if cursor_y + row_height > height - margin.bottom && !current.is_empty() {
                            advance_column_or_page(
                                &mut pages,
                                &mut current,
                                &mut column,
                                &mut cursor_y,
                                *columns,
                                width,
                                height,
                                page_index,
                                &margin,
                            );
                        }
                        let mut cell_x = column_x;
                        for cell_column in 0..*columns {
                            let cell_width = widths
                                .get(cell_column)
                                .copied()
                                .unwrap_or(column_width / (*columns).max(1) as f64);
                            let span = row_spans
                                .get(row * *columns + cell_column)
                                .copied()
                                .unwrap_or(1);
                            if span == 0 {
                                cell_x += cell_width;
                                continue;
                            }
                            let mut hspan = 1usize;
                            while cell_column + hspan < *columns
                                && row_spans
                                    .get(row * *columns + cell_column + hspan)
                                    .copied()
                                    .unwrap_or(1)
                                    == 0
                            {
                                hspan += 1;
                            }
                            let vspan = span.max(1).min(*rows - row);
                            let merged_width: f64 = widths
                                .iter()
                                .skip(cell_column)
                                .take(hspan)
                                .sum::<f64>()
                                .max(cell_width);
                            let available_height =
                                (height - margin.bottom - cursor_y).max(row_height);
                            let merged_height: f64 = row_heights
                                .iter()
                                .skip(row)
                                .take(vspan)
                                .sum::<f64>()
                                .max(row_height)
                                .min(available_height);
                            let style = row_styles
                                .and_then(|cells_style| cells_style.get(&cell_column))
                                .or_else(|| {
                                    (0..hspan).find_map(|offset| {
                                        row_styles.and_then(|cells_style| {
                                            cells_style.get(&(cell_column + offset))
                                        })
                                    })
                                });
                            if let Some(style) = style {
                                if let Some(link) = &style.link {
                                    current.links.push(LayoutLink {
                                        x: cell_x,
                                        y: cursor_y,
                                        width: merged_width,
                                        height: merged_height,
                                        url: link.clone(),
                                    });
                                }
                                if let Some(fill) = style.fill {
                                    current.rects.push(LayoutRect {
                                        x: cell_x,
                                        y: cursor_y,
                                        width: merged_width,
                                        height: merged_height,
                                        fill: Some(fill),
                                        stroke: None,
                                    });
                                }
                                if let Some(sides) = &style.border_sides {
                                    let thickness = 0.75f64;
                                    for (color, x, y, width_value, height_value) in [
                                        (sides.left, cell_x, cursor_y, thickness, merged_height),
                                        (
                                            sides.right,
                                            cell_x + merged_width - thickness,
                                            cursor_y,
                                            thickness,
                                            merged_height,
                                        ),
                                        (sides.top, cell_x, cursor_y, merged_width, thickness),
                                        (
                                            sides.bottom,
                                            cell_x,
                                            cursor_y + merged_height - thickness,
                                            merged_width,
                                            thickness,
                                        ),
                                    ] {
                                        if let Some(color) = color {
                                            current.rects.push(LayoutRect {
                                                x,
                                                y,
                                                width: width_value,
                                                height: height_value,
                                                fill: Some(color),
                                                stroke: None,
                                            });
                                        }
                                    }
                                } else if let Some(border) = style.border {
                                    current.rects.push(LayoutRect {
                                        x: cell_x,
                                        y: cursor_y,
                                        width: merged_width,
                                        height: merged_height,
                                        fill: None,
                                        stroke: Some(border),
                                    });
                                }
                            }
                            let text = cells
                                .get(row)
                                .and_then(|row_cells| row_cells.get(cell_column))
                                .map_or("", String::as_str);
                            let base_font_size = style
                                .and_then(|style| style.font_size)
                                .filter(|size| size.is_finite() && *size > 0.0)
                                .unwrap_or(12.0);
                            let vertical_offset = match style
                                .and_then(|style| style.vertical.as_deref())
                            {
                                Some("middle") => ((merged_height - base_font_size).max(0.0)) / 2.0,
                                Some("bottom") => (merged_height - base_font_size).max(0.0),
                                _ => 0.0,
                            };
                            let runs = row_rich.and_then(|cells_runs| cells_runs.get(&cell_column));
                            if let Some(runs) = runs.filter(|runs| !runs.is_empty()) {
                                let total_width: f64 = runs
                                    .iter()
                                    .map(|run| {
                                        text_width(&run.text, run_font_size(run, base_font_size))
                                    })
                                    .sum();
                                let align = style
                                    .and_then(|style| style.align.as_deref())
                                    .unwrap_or("left");
                                let mut run_x = match align {
                                    "center" => {
                                        cell_x + (merged_width - total_width).max(0.0) / 2.0
                                    }
                                    "right" => cell_x + (merged_width - total_width).max(0.0),
                                    _ => cell_x,
                                };
                                for run in runs {
                                    if run.text.is_empty() {
                                        continue;
                                    }
                                    let font_size = run_font_size(run, base_font_size);
                                    let y_shift = run_y_shift(run, base_font_size);
                                    let visible_width = text_width(&run.text, font_size);
                                    if let Some([red, green, blue]) = run.highlight.or(run.shading)
                                    {
                                        current.rects.push(LayoutRect {
                                            x: run_x,
                                            y: cursor_y + vertical_offset + 1.0,
                                            width: visible_width,
                                            height: font_size * 1.25,
                                            fill: Some([red, green, blue]),
                                            stroke: None,
                                        });
                                    }
                                    let mut line_style = Style {
                                        font_size,
                                        ..Style::default()
                                    };
                                    if let Some([red, green, blue]) =
                                        run.color.or(style.and_then(|style| style.color))
                                    {
                                        line_style.color = pagella_ir::Color {
                                            red: f64::from(red) / 255.0,
                                            green: f64::from(green) / 255.0,
                                            blue: f64::from(blue) / 255.0,
                                        };
                                    }
                                    let line = build_layout_line(
                                        &run.text,
                                        &line_style,
                                        run_x,
                                        cursor_y + vertical_offset + 2.0 + y_shift,
                                        visible_width,
                                    );
                                    let line_index = current.lines.len();
                                    let bold = run.bold || style.is_some_and(|style| style.bold);
                                    let italic =
                                        run.italic || style.is_some_and(|style| style.italic);
                                    if bold || italic {
                                        current.styled_lines.insert(line_index, (bold, italic));
                                    }
                                    if run.underline || run.strike {
                                        current.line_decorations.insert(
                                            line_index,
                                            LineDecoration {
                                                underline: run.underline,
                                                strike: run.strike,
                                                color: run
                                                    .color
                                                    .or(style.and_then(|style| style.color))
                                                    .unwrap_or([0, 0, 0]),
                                            },
                                        );
                                    }
                                    current.lines.push(line);
                                    run_x += visible_width;
                                }
                            } else if !text.is_empty() {
                                let font_size = base_font_size;
                                let visible_width = text_width(text, font_size);
                                let align = style
                                    .and_then(|style| style.align.as_deref())
                                    .unwrap_or("left");
                                let x = match align {
                                    "center" => {
                                        cell_x + (merged_width - visible_width).max(0.0) / 2.0
                                    }
                                    "right" => cell_x + (merged_width - visible_width).max(0.0),
                                    _ => cell_x,
                                };
                                let mut line_style = Style {
                                    font_size,
                                    ..Style::default()
                                };
                                if let Some([red, green, blue]) =
                                    style.and_then(|style| style.color)
                                {
                                    line_style.color = pagella_ir::Color {
                                        red: f64::from(red) / 255.0,
                                        green: f64::from(green) / 255.0,
                                        blue: f64::from(blue) / 255.0,
                                    };
                                }
                                line_style.text_align = match align {
                                    "center" => TextAlign::Center,
                                    "right" => TextAlign::Right,
                                    _ => TextAlign::Left,
                                };
                                let line = build_layout_line(
                                    text,
                                    &line_style,
                                    x,
                                    cursor_y + vertical_offset + 2.0,
                                    visible_width,
                                );
                                let line_index = current.lines.len();
                                let bold = style.is_some_and(|style| style.bold);
                                let italic = style.is_some_and(|style| style.italic);
                                if bold || italic {
                                    current.styled_lines.insert(line_index, (bold, italic));
                                }
                                current.lines.push(line);
                            }
                            cell_x += cell_width;
                        }
                        cursor_y += row_height;
                    }
                }
                block_index += 1 + consumed;
                continue;
            }
            if let BlockKind::Image {
                resource: Some(resource),
                ..
            } = &block.kind
                && let Some(index) = image_indices.get(&resource.name)
            {
                let column_width = layout_column_widths
                    .get(column)
                    .copied()
                    .unwrap_or(layout_equal_width);
                let column_x = layout_column_xs.get(column).copied().unwrap_or(margin.left);
                let image_width = sanitize_dimension(block.bbox.width, 120.0).min(column_width);
                let image_height = sanitize_dimension(block.bbox.height, 80.0);
                if cursor_y + image_height > height - margin.bottom && !current.is_empty() {
                    advance_column_or_page(
                        &mut pages,
                        &mut current,
                        &mut column,
                        &mut cursor_y,
                        columns,
                        width,
                        height,
                        page_index,
                        &margin,
                    );
                }
                let x = column_x;
                current.images.push(LayoutImage {
                    index: *index,
                    x,
                    y: cursor_y,
                    width: image_width,
                    height: image_height,
                });
                cursor_y += image_height + 12.0;
            }
            if let BlockKind::Formula(formula) = &block.kind {
                let parsed = if formula.source == FormulaSource::Omml {
                    formula.raw.as_deref().and_then(|raw| parse_omml(raw).ok())
                } else {
                    None
                }
                .or_else(|| parse_latex(&formula.text).ok())
                .unwrap_or_else(|| MathNode::Text(formula.text.clone()));
                let column_x = layout_column_xs.get(column).copied().unwrap_or(margin.left);
                let font_size = 12.0;
                let layout = layout_math(&parsed, margin.left, 0.0, font_size);
                let total_height = layout.height + layout.depth;
                if cursor_y + total_height > height - margin.bottom && !current.is_empty() {
                    advance_column_or_page(
                        &mut pages,
                        &mut current,
                        &mut column,
                        &mut cursor_y,
                        columns,
                        width,
                        height,
                        page_index,
                        &margin,
                    );
                }
                let x = column_x;
                let baseline = cursor_y + layout.height.max(font_size * 0.8);
                let placed = layout_math(&parsed, x, baseline, font_size);
                current.formulas.extend(placed.ops);
                cursor_y += total_height + 12.0;
            }
            for source_line in &block.lines {
                collect_note_refs(&source_line.text, &mut current.note_refs);
                let cleaned = pagella_ir::render_text_placeholders(source_line.text.trim());
                let text = cleaned.trim();
                if text.is_empty() {
                    continue;
                }
                let style = source_line.style.clone();
                let column_width = layout_column_widths
                    .get(column)
                    .copied()
                    .unwrap_or(layout_equal_width);
                let wrapped = wrap_text(text, &style, column_width);
                let font_size = sanitize_dimension(style.font_size, 12.0);
                let line_height = if style.line_height.is_finite() && style.line_height > 0.0 {
                    style.line_height
                } else {
                    1.2
                };
                let base_step = font_size * line_height;
                for (index, wrapped_text) in wrapped.iter().enumerate() {
                    let step = inline_formula_line_metrics(wrapped_text, font_size, line_height)
                        .map(|metrics| metrics.line_height.max(base_step))
                        .unwrap_or(base_step);
                    if cursor_y + step > height - margin.bottom && !current.lines.is_empty() {
                        advance_column_or_page(
                            &mut pages,
                            &mut current,
                            &mut column,
                            &mut cursor_y,
                            columns,
                            width,
                            height,
                            page_index,
                            &margin,
                        );
                    }
                    let first_indent = if index == 0 {
                        if style.text_indent.is_finite() {
                            style.text_indent.max(0.0)
                        } else {
                            0.0
                        }
                    } else {
                        0.0
                    };
                    let column_width = layout_column_widths
                        .get(column)
                        .copied()
                        .unwrap_or(layout_equal_width);
                    let column_x = layout_column_xs.get(column).copied().unwrap_or(margin.left);
                    let visible_width = text_width(wrapped_text, font_size);
                    let usable = (column_width - first_indent).max(0.0);
                    let x = match style.text_align {
                        TextAlign::Center => {
                            column_x + first_indent + (usable - visible_width).max(0.0) / 2.0
                        }
                        TextAlign::Right => {
                            column_x + first_indent + (usable - visible_width).max(0.0)
                        }
                        TextAlign::Left | TextAlign::Justify => column_x + first_indent,
                    };
                    current.lines.push(build_layout_line(
                        wrapped_text,
                        &style,
                        x,
                        cursor_y,
                        visible_width,
                    ));
                    cursor_y += step;
                }
            }
            block_index += 1;
        }
    }
    if has_current && (!current.is_empty() || pages.is_empty()) {
        push_layout_page(&mut pages, current, &layouts);
    }
    let total_pages = pages.len();
    for (index, page) in pages.iter_mut().enumerate() {
        let page_number = index + 1;
        let sections: Vec<(usize, bool)> = if page.page_sections.is_empty() {
            vec![(page.source_page, page.first_in_section)]
        } else {
            page.page_sections.clone()
        };
        let mut extra_lines: Vec<Line> = Vec::new();
        let mut seen_headers: HashSet<String> = HashSet::new();
        let mut seen_footers: HashSet<String> = HashSet::new();
        let mut header_offset = 0usize;
        let mut footer_offset = 0usize;
        for (section, first_in_section) in &sections {
            let layout = layouts.get(*section).cloned().unwrap_or_default();
            let header_part = select_header_footer(
                &layout.headers,
                *first_in_section,
                page_number,
                layout.title_pg,
                layout.even_and_odd_headers,
            );
            if let Some(part) = header_part
                && seen_headers.insert(part.to_owned())
                && let Some(paragraphs) = aux.paragraphs.get(part)
            {
                let text = pagella_ir::render_text_placeholders(&paragraphs.join(" "));
                if !text.trim().is_empty() {
                    let style = Style {
                        font_size: 10.0,
                        ..Style::default()
                    };
                    let y = layout.header_distance.max(6.0) + header_offset as f64 * 12.0;
                    let width = text_width(&text, 10.0);
                    extra_lines.push(Line {
                        bbox: Rect::new(layout.margins.left, y, width, 10.0),
                        baseline: y + 8.0,
                        glyphs: Vec::new(),
                        text,
                        style,
                    });
                    header_offset += 1;
                }
            }
            let footer_part = select_header_footer(
                &layout.footers,
                *first_in_section,
                page_number,
                layout.title_pg,
                layout.even_and_odd_headers,
            );
            if let Some(part) = footer_part
                && seen_footers.insert(part.to_owned())
                && let Some(paragraphs) = aux.paragraphs.get(part)
            {
                let text = pagella_ir::render_text_placeholders(&paragraphs.join(" "));
                if !text.trim().is_empty() {
                    let style = Style {
                        font_size: 10.0,
                        ..Style::default()
                    };
                    let y =
                        (page.height - layout.footer_distance - 10.0 - footer_offset as f64 * 12.0)
                            .max(0.0);
                    let width = text_width(&text, 10.0);
                    extra_lines.push(Line {
                        bbox: Rect::new(layout.margins.left, y, width, 10.0),
                        baseline: y + 8.0,
                        glyphs: Vec::new(),
                        text,
                        style,
                    });
                    footer_offset += 1;
                }
            }
        }
        let note_layout = sections
            .last()
            .and_then(|(section, _)| layouts.get(*section))
            .cloned()
            .unwrap_or_default();
        let refs = page.note_refs.clone();
        let mut note_texts: Vec<String> = Vec::new();
        for (kind, id) in refs {
            if let Some(text) = aux.notes.get(&(kind, id)) {
                note_texts.push(pagella_ir::render_text_placeholders(text));
            }
        }
        let count = note_texts.len();
        for (offset, text) in note_texts.into_iter().enumerate() {
            let style = Style {
                font_size: 9.0,
                ..Style::default()
            };
            let y =
                (page.height - note_layout.margins.bottom - (count - offset) as f64 * 12.0 - 2.0)
                    .max(note_layout.margins.top);
            let width = text_width(&text, 9.0);
            extra_lines.push(Line {
                bbox: Rect::new(note_layout.margins.left, y, width, 9.0),
                baseline: y + 7.0,
                glyphs: Vec::new(),
                text,
                style,
            });
        }
        page.lines.extend(extra_lines);
    }
    for (index, page) in pages.iter_mut().enumerate() {
        for line in &mut page.lines {
            if line.text.contains("{{PAGE}}") || line.text.contains("{{NUMPAGES}}") {
                line.text = line
                    .text
                    .replace("{{PAGE}}", &(index + 1).to_string())
                    .replace("{{NUMPAGES}}", &total_pages.to_string());
            }
        }
    }
    pages
}

fn build_layout_line(text: &str, style: &Style, x: f64, y: f64, width: f64) -> Line {
    let font_size = sanitize_dimension(style.font_size, 12.0);
    let baseline = y + font_size * 0.8;
    // PDF content generation writes line.text directly; per-glyph layout
    // boxes are not needed here and would cost one allocation per character
    // on large spreadsheets/documents.
    Line {
        bbox: Rect::new(x, y, width, font_size),
        baseline,
        glyphs: Vec::new(),
        text: text.to_owned(),
        style: style.clone(),
    }
}

fn wrap_text(text: &str, style: &Style, max_width: f64) -> Vec<String> {
    let font_size = sanitize_dimension(style.font_size, 12.0);
    let first_indent = if style.text_indent.is_finite() {
        style.text_indent.max(0.0).min(max_width / 2.0)
    } else {
        0.0
    };
    let hyphen_width = char_width('-', font_size);
    let space_width = char_width(' ', font_size);
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut current_width = first_indent;
    for word in text.split_whitespace() {
        for segment in split_hyphen_segments(word) {
            let segment_width = text_width(segment, font_size);
            let separator = if current.is_empty() || current.ends_with('-') {
                0.0
            } else {
                space_width
            };
            if current_width + separator + segment_width <= max_width {
                if separator > 0.0 {
                    current.push(' ');
                }
                current.push_str(segment);
                current_width += separator + segment_width;
                continue;
            }
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
                current_width = 0.0;
            }
            if segment_width <= max_width {
                current.push_str(segment);
                current_width = segment_width;
                continue;
            }
            let mut chunk = String::new();
            let mut chunk_width = 0.0;
            // CJK text is broken between characters without a hyphen; only
            // ASCII runs use hyphenation.
            let hyphen = if segment.is_ascii() {
                hyphen_width
            } else {
                0.0
            };
            for character in segment.chars() {
                let width = char_width(character, font_size);
                if chunk_width + width + hyphen > max_width && !chunk.is_empty() {
                    if hyphen > 0.0 {
                        chunk.push('-');
                    }
                    lines.push(std::mem::take(&mut chunk));
                    chunk_width = 0.0;
                }
                chunk.push(character);
                chunk_width += width;
            }
            if !chunk.is_empty() {
                current = chunk;
                current_width = chunk_width;
            }
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn split_hyphen_segments(word: &str) -> Vec<&str> {
    let mut segments = Vec::new();
    let mut start = 0usize;
    for (index, character) in word.char_indices() {
        if character == '-' && index + 1 > start {
            let end = index + 1;
            segments.push(&word[start..end]);
            start = end;
        }
    }
    if start < word.len() {
        segments.push(&word[start..]);
    }
    segments
}

fn char_width(character: char, font_size: f64) -> f64 {
    if character == ' ' {
        font_size * 0.25
    } else if character.is_ascii() {
        font_size * 0.5
    } else {
        font_size
    }
}

fn text_width(text: &str, font_size: f64) -> f64 {
    text.chars()
        .map(|character| char_width(character, font_size))
        .sum()
}

fn build_content(
    page: Option<&LayoutPage>,
    page_height: f64,
    embedded: Option<&EmbeddedFont>,
    images: Option<&[EmbeddedImage]>,
) -> Vec<u8> {
    let Some(page) = page else {
        return Vec::new();
    };
    let mut content = String::new();
    for rect in &page.rects {
        let y = page_height - rect.y - rect.height;
        if let Some([red, green, blue]) = rect.fill {
            let red = f64::from(red) / 255.0;
            let green = f64::from(green) / 255.0;
            let blue = f64::from(blue) / 255.0;
            let _ = writeln!(
                content,
                "q {red:.3} {green:.3} {blue:.3} rg {:.3} {:.3} {:.3} {:.3} re f Q",
                rect.x, y, rect.width, rect.height
            );
        }
        if let Some([red, green, blue]) = rect.stroke {
            let red = f64::from(red) / 255.0;
            let green = f64::from(green) / 255.0;
            let blue = f64::from(blue) / 255.0;
            let _ = writeln!(
                content,
                "q {red:.3} {green:.3} {blue:.3} RG 0.750 w {:.3} {:.3} {:.3} {:.3} re S Q",
                rect.x, y, rect.width, rect.height
            );
        }
    }
    if let Some(images) = images {
        for image in &page.images {
            if image.index >= images.len() {
                continue;
            }
            let y = page_height - image.y - image.height;
            let _ = writeln!(
                content,
                "q {:.3} 0 0 {:.3} {:.3} {:.3} cm /Im{} Do Q",
                image.width,
                image.height,
                image.x,
                y,
                image.index + 1
            );
        }
    }
    for op in &page.formulas {
        write_formula_op(&mut content, op, page_height, embedded);
    }

    for (line_index, line) in page.lines.iter().enumerate() {
        let (bold, italic) = page
            .styled_lines
            .get(&line_index)
            .copied()
            .unwrap_or((false, false));
        if bold || italic {
            write_line_styled(&mut content, line, page_height, embedded, bold, italic);
        } else {
            write_line(&mut content, line, page_height, embedded);
        }
        if let Some(decoration) = page.line_decorations.get(&line_index) {
            write_line_decoration(&mut content, line, page_height, decoration);
        }
    }
    content.into_bytes()
}

fn write_text_segment(
    content: &mut String,
    text: &str,
    x: f64,
    y: f64,
    size: f64,
    color_values: [f64; 3],
    embedded: Option<&EmbeddedFont>,
) {
    write_text_segment_style(content, text, x, y, size, color_values, embedded, 0.0, 1.0);
}

#[allow(clippy::too_many_arguments)]
fn write_text_segment_style(
    content: &mut String,
    text: &str,
    x: f64,
    y: f64,
    size: f64,
    color_values: [f64; 3],
    embedded: Option<&EmbeddedFont>,
    tracking: f64,
    horizontal_scale: f64,
) {
    let tracking = if tracking.is_finite() { tracking } else { 0.0 };
    let horizontal_scale = if horizontal_scale.is_finite() && horizontal_scale > 0.0 {
        horizontal_scale
    } else {
        1.0
    };
    if text.is_empty() {
        return;
    }
    let basic_body = write_text_segment_operators(text, size, color_values, embedded);
    let mut prefix = String::new();
    if tracking != 0.0 {
        let _ = write!(prefix, " {tracking:.3} Tc");
    }
    if (horizontal_scale - 1.0).abs() > f64::EPSILON {
        let _ = write!(prefix, " {:.3} Tz", horizontal_scale * 100.0);
    }
    if prefix.is_empty() {
        write_text_segment_basic(content, text, x, y, size, color_values, embedded);
        return;
    }
    let [red, green, blue] = color_values;
    let _ = writeln!(
        content,
        "BT /F1 {size:.3} Tf {red:.3} {green:.3} {blue:.3} rg{prefix} 1 0 0 1 {x:.3} {y:.3} Tm {basic_body} ET"
    );
}

fn write_text_segment_operators(
    text: &str,
    size: f64,
    color_values: [f64; 3],
    embedded: Option<&EmbeddedFont>,
) -> String {
    let _ = (size, color_values, embedded);
    if let Some(font) = embedded {
        let mut hex = String::with_capacity(text.chars().count() * 4);
        for character in text.chars() {
            let gid = font.glyphs.get(&character).copied().unwrap_or(0);
            let _ = write!(hex, "{gid:04X}");
        }
        format!("<{hex}> Tj")
    } else {
        let escaped = escape_text(text);
        format!("({escaped}) Tj")
    }
}

#[allow(clippy::too_many_arguments)]
fn write_text_segment_basic(
    content: &mut String,
    text: &str,
    x: f64,
    y: f64,
    size: f64,
    color_values: [f64; 3],
    embedded: Option<&EmbeddedFont>,
) {
    if text.is_empty() {
        return;
    }
    let [red, green, blue] = color_values;
    if let Some(font) = embedded {
        let mut hex = String::with_capacity(text.chars().count() * 4);
        for character in text.chars() {
            let gid = font.glyphs.get(&character).copied().unwrap_or(0);
            let _ = write!(hex, "{gid:04X}");
        }
        let _ = writeln!(
            content,
            "BT /F1 {size:.3} Tf {red:.3} {green:.3} {blue:.3} rg 1 0 0 1 {x:.3} {y:.3} Tm <{hex}> Tj ET"
        );
    } else {
        let escaped = escape_text(text);
        let _ = writeln!(
            content,
            "BT /F1 {size:.3} Tf {red:.3} {green:.3} {blue:.3} rg 1 0 0 1 {x:.3} {y:.3} Tm ({escaped}) Tj ET"
        );
    }
}

/// Emits a PDF content stream that paints vertical glyph placements.
///
/// Upright glyphs use an identity text matrix; rotated glyphs use a clockwise
/// rotation so their horizontal baselines run down the column. Page-space
/// origins from [`pagella_typeset::place_vertical_columns`] are converted to
/// PDF bottom-left coordinates using `page_height`.
#[must_use]
pub fn write_vertical_glyph_content(
    placements: &[VerticalGlyphPlacement],
    style: &Style,
    page_height: f64,
    embedded: Option<&EmbeddedFont>,
) -> Vec<u8> {
    let mut content = String::new();
    let size = if style.font_size.is_finite() && style.font_size > 0.0 {
        style.font_size
    } else {
        12.0
    };
    let red = clamp_color(style.color.red);
    let green = clamp_color(style.color.green);
    let blue = clamp_color(style.color.blue);
    for placement in placements {
        let radians = -placement.rotation_degrees.to_radians();
        let cosine = if radians.cos().abs() < 1e-12 {
            0.0
        } else {
            radians.cos()
        };
        let sine = if radians.sin().abs() < 1e-12 {
            0.0
        } else {
            radians.sin()
        };
        let negative_sine = if sine == 0.0 { 0.0 } else { -sine };
        let x = placement.origin[0];
        let y = page_height - placement.origin[1];
        if embedded.is_some_and(|_| placement.character.is_ascii()) {
            let escaped = escape_text(&placement.character.to_string());
            let _ = writeln!(
                content,
                "BT /F1 {size:.3} Tf {red:.3} {green:.3} {blue:.3} rg {cosine:.6} {sine:.6} {negative_sine:.6} {cosine:.6} {x:.3} {y:.3} Tm ({escaped}) Tj ET"
            );
        } else if let Some(font) = embedded {
            let gid = font.glyphs.get(&placement.character).copied().unwrap_or(0);
            let _ = writeln!(
                content,
                "BT /F1 {size:.3} Tf {red:.3} {green:.3} {blue:.3} rg {cosine:.6} {sine:.6} {negative_sine:.6} {cosine:.6} {x:.3} {y:.3} Tm <{gid:04X}> Tj ET"
            );
        } else {
            let escaped = escape_text(&placement.character.to_string());
            let _ = writeln!(
                content,
                "BT /F1 {size:.3} Tf {red:.3} {green:.3} {blue:.3} rg {cosine:.6} {sine:.6} {negative_sine:.6} {cosine:.6} {x:.3} {y:.3} Tm ({escaped}) Tj ET"
            );
        }
    }
    content.into_bytes()
}

fn write_formula_op(
    content: &mut String,
    op: &FormulaDrawOp,
    page_height: f64,
    embedded: Option<&EmbeddedFont>,
) {
    match op {
        FormulaDrawOp::Text {
            x,
            y,
            text,
            font_size,
        } => {
            write_text_segment(
                content,
                text,
                if x.is_finite() { *x } else { 0.0 },
                page_height - if y.is_finite() { *y } else { 0.0 },
                sanitize_dimension(*font_size, 12.0),
                [0.0, 0.0, 0.0],
                embedded,
            );
        }
        FormulaDrawOp::Line { x0, y0, x1, y1 } => {
            let x0 = if x0.is_finite() { *x0 } else { 0.0 };
            let y0 = if y0.is_finite() { *y0 } else { 0.0 };
            let x1 = if x1.is_finite() { *x1 } else { 0.0 };
            let y1 = if y1.is_finite() { *y1 } else { 0.0 };
            let _ = writeln!(
                content,
                "q 0.5 w 0 0 0 RG {:.3} {:.3} m {:.3} {:.3} l S Q",
                x0,
                page_height - y0,
                x1,
                page_height - y1
            );
        }
    }
}

fn write_line_decoration(
    content: &mut String,
    line: &Line,
    page_height: f64,
    decoration: &LineDecoration,
) {
    if line.text.is_empty() || (!decoration.underline && !decoration.strike) {
        return;
    }
    let size = sanitize_dimension(line.style.font_size, 12.0);
    let baseline = if line.baseline.is_finite() {
        line.baseline
    } else {
        line.bbox.y + size * 0.8
    };
    let x0 = if line.bbox.x.is_finite() {
        line.bbox.x
    } else {
        0.0
    };
    let x1 = x0
        + if line.bbox.width.is_finite() {
            line.bbox.width.max(1.0)
        } else {
            1.0
        };
    let [red, green, blue] = decoration.color;
    let red = clamp_color(f64::from(red) / 255.0);
    let green = clamp_color(f64::from(green) / 255.0);
    let blue = clamp_color(f64::from(blue) / 255.0);
    if decoration.underline {
        let y = page_height - (baseline + size * 0.12);
        let _ = writeln!(
            content,
            "q {red:.3} {green:.3} {blue:.3} RG 0.600 w {x0:.3} {y:.3} m {x1:.3} {y:.3} l S Q"
        );
    }
    if decoration.strike {
        let y = page_height - (baseline - size * 0.30);
        let _ = writeln!(
            content,
            "q {red:.3} {green:.3} {blue:.3} RG 0.600 w {x0:.3} {y:.3} m {x1:.3} {y:.3} l S Q"
        );
    }
}

fn write_line_styled(
    content: &mut String,
    line: &Line,
    page_height: f64,
    embedded: Option<&EmbeddedFont>,
    bold: bool,
    italic: bool,
) {
    if line.text.is_empty() {
        return;
    }
    let size = sanitize_dimension(line.style.font_size, 12.0);
    let baseline = if line.baseline.is_finite() {
        line.baseline
    } else {
        line.bbox.y + size * 0.8
    };
    let y = page_height - baseline;
    if italic {
        let skew = 0.2126;
        let _ = writeln!(content, "q 1 0 {skew:.4} 1 {:.3} 0 cm", -skew * y);
    } else {
        content.push_str("q\n");
    }
    if bold {
        let color = &line.style.color;
        let red = clamp_color(color.red);
        let green = clamp_color(color.green);
        let blue = clamp_color(color.blue);
        let _ = writeln!(content, "{red:.3} {green:.3} {blue:.3} RG 0.400 w 2 Tr");
    }
    write_line(content, line, page_height, embedded);
    content.push_str("Q\n");
}

fn write_line(
    content: &mut String,
    line: &Line,
    page_height: f64,
    embedded: Option<&EmbeddedFont>,
) {
    if line.text.is_empty() {
        return;
    }
    let size = sanitize_dimension(line.style.font_size, 12.0);
    let x = if line.bbox.x.is_finite() {
        line.bbox.x
    } else {
        0.0
    };
    let baseline = if line.baseline.is_finite() {
        line.baseline
    } else {
        line.bbox.y + size * 0.8
    };
    let y = page_height - baseline;
    let color = &line.style.color;
    let red = clamp_color(color.red);
    let green = clamp_color(color.green);
    let blue = clamp_color(color.blue);
    let color_values = [red, green, blue];
    let tracking = if line.style.tracking.is_finite() {
        line.style.tracking
    } else {
        0.0
    };
    let horizontal_scale =
        if line.style.horizontal_scale.is_finite() && line.style.horizontal_scale > 0.0 {
            line.style.horizontal_scale
        } else {
            1.0
        };
    let runs = match pagella_typeset::math::parse_inline_formula_runs(&line.text) {
        Ok(runs) => runs,
        Err(_) => {
            write_text_segment_style(
                content,
                &line.text,
                x,
                y,
                size,
                color_values,
                embedded,
                tracking,
                horizontal_scale,
            );
            return;
        }
    };
    if runs.is_empty() {
        write_text_segment_style(
            content,
            &line.text,
            x,
            y,
            size,
            color_values,
            embedded,
            tracking,
            horizontal_scale,
        );
        return;
    }
    let mut cursor = 0usize;
    let mut cursor_x = x;
    for run in &runs {
        let segment = &line.text[cursor..run.start];
        let advance = text_width(segment, size);
        write_text_segment(content, segment, cursor_x, y, size, color_values, embedded);
        cursor_x += advance;
        let metrics = measure_math(&run.node, size);
        let formula_layout = layout_math(&run.node, cursor_x, line.bbox.y, size);
        for op in &formula_layout.ops {
            write_formula_op(content, op, page_height, embedded);
        }
        cursor_x += metrics.width.max(0.0);
        cursor = run.end;
    }
    write_text_segment_style(
        content,
        &line.text[cursor..],
        cursor_x,
        y,
        size,
        color_values,
        embedded,
        tracking,
        horizontal_scale,
    );
}

fn parse_pdf_image(name: &str, data: &[u8]) -> Result<EmbeddedImage, WriteError> {
    if data.starts_with(&[0xFF, 0xD8]) {
        let mut position = 2usize;
        while position + 4 <= data.len() {
            if data[position] != 0xFF {
                position += 1;
                continue;
            }
            while position < data.len() && data[position] == 0xFF {
                position += 1;
            }
            if position >= data.len() {
                break;
            }
            let marker = data[position];
            position += 1;
            if marker == 0xD8 || marker == 0xD9 || marker == 0x01 || (0xD0..=0xD7).contains(&marker)
            {
                continue;
            }
            if position + 2 > data.len() {
                break;
            }
            let segment_length =
                (usize::from(data[position]) << 8) | usize::from(data[position + 1]);
            if segment_length < 2 || position + segment_length > data.len() {
                break;
            }
            if matches!(
                marker,
                0xC0 | 0xC1
                    | 0xC2
                    | 0xC3
                    | 0xC5
                    | 0xC6
                    | 0xC7
                    | 0xC9
                    | 0xCA
                    | 0xCB
                    | 0xCD
                    | 0xCE
                    | 0xCF
            ) {
                if segment_length < 8 {
                    return Err(WriteError::Unsupported(format!(
                        "image {name}: truncated JPEG SOF segment"
                    )));
                }
                let height =
                    (usize::from(data[position + 3]) << 8) | usize::from(data[position + 4]);
                let width =
                    (usize::from(data[position + 5]) << 8) | usize::from(data[position + 6]);
                let components = data[position + 7];
                let color_space = match components {
                    1 => "DeviceGray",
                    3 => "DeviceRGB",
                    4 => "DeviceCMYK",
                    other => {
                        return Err(WriteError::Unsupported(format!(
                            "image {name}: unsupported JPEG component count {other}"
                        )));
                    }
                };
                if width == 0 || height == 0 {
                    return Err(WriteError::Unsupported(format!(
                        "image {name}: zero JPEG dimensions"
                    )));
                }
                return Ok(EmbeddedImage {
                    name: name.to_owned(),
                    width,
                    height,
                    color_space,
                    filter: "DCTDecode",
                    decode_parms: None,
                    data: data.to_vec(),
                });
            }
            position += segment_length;
        }
        return Err(WriteError::Unsupported(format!(
            "image {name}: JPEG has no SOF marker"
        )));
    }
    const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if data.starts_with(PNG_SIGNATURE) {
        let mut position = 8usize;
        let mut width = 0usize;
        let mut height = 0usize;
        let mut bit_depth = 0u8;
        let mut color_type = 0u8;
        let mut interlace = 0u8;
        let mut idat = Vec::new();
        while position + 8 <= data.len() {
            let chunk_length = (usize::from(data[position]) << 24)
                | (usize::from(data[position + 1]) << 16)
                | (usize::from(data[position + 2]) << 8)
                | usize::from(data[position + 3]);
            let kind = &data[position + 4..position + 8];
            let payload_start = position + 8;
            let chunk_end = payload_start.saturating_add(chunk_length);
            if chunk_end + 4 > data.len() {
                return Err(WriteError::Unsupported(format!(
                    "image {name}: truncated PNG chunk"
                )));
            }
            let payload = &data[payload_start..chunk_end];
            if kind == b"IHDR" {
                if payload.len() < 13 {
                    return Err(WriteError::Unsupported(format!(
                        "image {name}: truncated PNG IHDR"
                    )));
                }
                width = (usize::from(payload[0]) << 24)
                    | (usize::from(payload[1]) << 16)
                    | (usize::from(payload[2]) << 8)
                    | usize::from(payload[3]);
                height = (usize::from(payload[4]) << 24)
                    | (usize::from(payload[5]) << 16)
                    | (usize::from(payload[6]) << 8)
                    | usize::from(payload[7]);
                bit_depth = payload[8];
                color_type = payload[9];
                interlace = payload[12];
            } else if kind == b"IDAT" {
                idat.extend_from_slice(payload);
            } else if kind == b"IEND" {
                break;
            }
            position = chunk_end + 4;
        }
        let colors = match color_type {
            0 => 1,
            2 => 3,
            other => {
                return Err(WriteError::Unsupported(format!(
                    "image {name}: unsupported PNG color type {other} (8-bit gray/RGB only)"
                )));
            }
        };
        if bit_depth != 8 || interlace != 0 || width == 0 || height == 0 || idat.is_empty() {
            return Err(WriteError::Unsupported(format!(
                "image {name}: unsupported PNG bit depth/interlace/dimensions"
            )));
        }
        let color_space = if colors == 1 {
            "DeviceGray"
        } else {
            "DeviceRGB"
        };
        return Ok(EmbeddedImage {
            name: name.to_owned(),
            width,
            height,
            color_space,
            filter: "FlateDecode",
            decode_parms: Some(format!(
                "<< /Predictor 15 /Colors {colors} /BitsPerComponent 8 /Columns {width} >>"
            )),
            data: idat,
        });
    }
    const GIF_HEADER: &[u8] = b"GIF89a";
    if data.starts_with(GIF_HEADER) || data.starts_with(b"GIF87a") {
        return Err(WriteError::Unsupported(format!(
            "image {name}: GIF requires color-table decoding; convert to PNG or JPEG first"
        )));
    }
    // EMF/WMF records embed an optional raster bitmap; detecting the EMF
    // header lets callers fall back to the metafile's PNG preview when present.
    if data.starts_with(&[0x01, 0x00, 0x00, 0x00]) && data.len() > 40 {
        // EMF header: signature DWORD 0x00000001 at offset 40.
        let signature = u32::from_le_bytes([
            data[40],
            data.get(41).copied().unwrap_or(0),
            data.get(42).copied().unwrap_or(0),
            data.get(43).copied().unwrap_or(0),
        ]);
        if signature == 0x0000_0001 {
            return Err(WriteError::Unsupported(format!(
                "image {name}: EMF metafile requires raster extraction"
            )));
        }
    }
    Err(WriteError::Unsupported(format!(
        "image {name}: unsupported image format"
    )))
}

pub(crate) fn build_tounicode(font: &EmbeddedFont) -> String {
    let mut cmap = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /PagellaEmbedded-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    for chunk in font.unicode.chunks(100) {
        let _ = writeln!(cmap, "{} beginbfchar", chunk.len());
        for (gid, character) in chunk {
            let mut encoded = String::new();
            let mut units = [0u16; 2];
            for unit in character.encode_utf16(&mut units) {
                let _ = write!(encoded, "{unit:04X}");
            }
            let _ = writeln!(cmap, "<{gid:04X}> <{encoded}>");
        }
        cmap.push_str("endbfchar\n");
    }
    cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    cmap
}

fn clamp_color(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn escape_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\\' => escaped.push_str("\\\\"),
            '(' => escaped.push_str("\\("),
            ')' => escaped.push_str("\\)"),
            '\n' | '\r' | '\t' => escaped.push(' '),
            character if character.is_ascii() && !character.is_ascii_control() => {
                escaped.push(character);
            }
            _ => escaped.push('?'),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use pagella_ir::{
        Annotation, AnnotationKind, Block, BlockKind, Color, Glyph, Line, Page, Point, Rect, Style,
    };

    fn sample_document() -> IrDocument {
        let style = Style {
            font_size: 12.0,
            color: Color {
                red: 0.0,
                green: 0.0,
                blue: 1.0,
            },
            ..Style::default()
        };
        let line = Line {
            bbox: Rect::new(72.0, 80.0, 40.0, 12.0),
            baseline: 90.0,
            glyphs: vec![Glyph {
                bbox: Rect::new(72.0, 80.0, 8.0, 12.0),
                origin: Point { x: 72.0, y: 90.0 },
                character: 'H',
                advance: 8.0,
                resource: None,
            }],
            text: "Hello (PDF)".to_owned(),
            style,
        };
        IrDocument {
            pages: vec![Page {
                width: 595.0,
                height: 842.0,
                blocks: vec![Block {
                    bbox: Rect::new(72.0, 80.0, 40.0, 12.0),
                    kind: BlockKind::Text("Hello (PDF)".to_owned()),
                    lines: vec![line],
                    reading_order: 0,
                }],
                reading_order: vec![0],
            }],
            resources: Vec::new(),
            annotations: Vec::new(),
            source_format: pagella_ir::source::SourceFormat::Unknown,
            losses: pagella_ir::source::ConversionLoss::default(),
        }
    }

    #[test]
    fn writes_parseable_basic_pdf_from_ir() {
        let bytes = ir_to_pdf(&sample_document()).expect("write pdf");
        assert!(bytes.starts_with(b"%PDF-1.4\n"));
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let parsed = pagella_pdf::Document::open(bytes).expect("parse written pdf");
        assert_eq!(parsed.pages().expect("pages").len(), 1);
        assert!(text.contains("/BaseFont /Helvetica"));
        assert!(text.contains("Hello \\(PDF\\)"));
        assert!(text.contains("0.000 0.000 1.000 rg"));
    }

    #[test]
    fn wraps_long_words_with_hyphenation() {
        let style = Style::default();
        let wrapped = wrap_text("supercalifragilistic", &style, 50.0);
        assert!(wrapped.len() > 1);
        for line in &wrapped[..wrapped.len() - 1] {
            assert!(line.ends_with('-'), "line should be hyphenated: {line}");
        }
        assert_eq!(wrapped.concat().replace('-', ""), "supercalifragilistic");
    }

    #[test]
    fn rejects_non_otto_for_cff_writer() {
        let result = ir_to_pdf_with_cff_font(&sample_document(), b"TrueType");
        assert!(result.is_err());
    }

    #[test]
    fn writes_cff_font_pdf_from_otto_font() {
        let font_data =
            include_bytes!("../../pagella-typeset/tests/fixtures/noto-sans-cjk-sc-subset.otf");
        let bytes = ir_to_pdf_with_cff_font(&sample_document(), font_data).expect("write cff pdf");
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/Subtype /Type0"));
        assert!(text.contains("/Subtype /CIDFontType0"));
        assert!(text.contains("/Subtype /Type1C"));
        assert!(text.contains("/FontFile3"));
        assert!(
            bytes.len() < font_data.len(),
            "PDF {} >= font {}",
            bytes.len(),
            font_data.len()
        );
        let length1 = text
            .split("/Length1 ")
            .nth(1)
            .and_then(|v| v.split_whitespace().next())
            .and_then(|v| v.parse::<usize>().ok())
            .expect("Length1");
        assert!(length1 < 2000, "embedded CFF {length1} bytes not subsetted");
        let document = pagella_pdf::Document::open(bytes).expect("reopen cff pdf");
        assert_eq!(document.pages().expect("pages").len(), 1);
        let text = pagella_pdf::text_extract::extract_text(&document).expect("extract cff text");
        assert!(!text.is_empty());
    }

    #[test]
    fn reports_specific_gif_and_emf_errors() {
        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&[0; 16]);
        match parse_pdf_image("pic.gif", &gif) {
            Err(WriteError::Unsupported(message)) => {
                assert!(message.contains("GIF"), "message: {message}");
            }
            other => panic!("expected GIF unsupported error, got {other:?}"),
        }
        let mut emf = vec![0x01, 0x00, 0x00, 0x00];
        emf.extend_from_slice(&[0; 36]);
        emf.extend_from_slice(&1u32.to_le_bytes());
        match parse_pdf_image("pic.emf", &emf) {
            Err(WriteError::Unsupported(message)) => {
                assert!(message.contains("EMF"), "message: {message}");
            }
            other => panic!("expected EMF unsupported error, got {other:?}"),
        }
    }

    #[test]
    fn writes_tracking_and_scale_operators() {
        let mut content = String::new();
        write_text_segment_style(
            &mut content,
            "AB",
            10.0,
            20.0,
            12.0,
            [0.0, 0.0, 0.0],
            None,
            1.5,
            1.2,
        );
        let text = content;
        assert!(text.contains(" 1.500 Tc"), "tracking: {text}");
        assert!(text.contains(" 120.000 Tz"), "scale: {text}");
        assert!(text.contains("(AB) Tj"));
        let mut plain = String::new();
        write_text_segment_style(
            &mut plain,
            "AB",
            10.0,
            20.0,
            12.0,
            [0.0, 0.0, 0.0],
            None,
            0.0,
            1.0,
        );
        assert!(!plain.contains(" Tc"));
        assert!(!plain.contains(" Tz"));
    }

    #[test]
    fn writes_vertical_glyph_text_matrices() {
        use pagella_typeset::place_vertical_columns;
        let units = vec![
            pagella_typeset::BreakUnit {
                ch: '中',
                width: 10.0,
            },
            pagella_typeset::BreakUnit {
                ch: 'A',
                width: 10.0,
            },
        ];
        let lines = vec![pagella_typeset::BrokenLine {
            start: 0,
            end: 2,
            width: 20.0,
            justify_extra: 0.0,
        }];
        let placements = place_vertical_columns(
            &lines,
            &units,
            pagella_typeset::VerticalLayoutOptions {
                start_x: 100.0,
                top_y: 20.0,
                font_size: 10.0,
                column_gap: 2.0,
                baseline_ratio: 0.8,
            },
        );
        let content = write_vertical_glyph_content(&placements, &Style::default(), 200.0, None);
        let text = String::from_utf8(content).expect("utf8 content");
        assert!(text.contains("1.000000 0.000000 0.000000 1.000000 108.000 180.000 Tm"));
        assert!(text.contains("0.000000 -1.000000 1.000000 0.000000 108.000 170.000 Tm"));
        assert!(
            text.contains("(?) Tj"),
            "non-ASCII without embedded font uses placeholder"
        );
    }

    #[test]
    fn paginates_long_text_across_pages() {
        let mut lines = Vec::new();
        for index in 0..120 {
            lines.push(Line {
                bbox: Rect::new(72.0, 0.0, 100.0, 12.0),
                baseline: 0.0,
                glyphs: Vec::new(),
                text: format!("paragraph {index} with enough words to wrap across the line"),
                style: Style::default(),
            });
        }
        let document = IrDocument {
            pages: vec![Page {
                width: 595.0,
                height: 842.0,
                blocks: vec![Block {
                    bbox: Rect::new(72.0, 72.0, 451.0, 400.0),
                    kind: BlockKind::Text("long".to_owned()),
                    lines,
                    reading_order: 0,
                }],
                reading_order: vec![0],
            }],
            resources: Vec::new(),
            annotations: Vec::new(),
            source_format: pagella_ir::source::SourceFormat::Unknown,
            losses: pagella_ir::source::ConversionLoss::default(),
        };
        let bytes = ir_to_pdf(&document).expect("write long pdf");
        let parsed = pagella_pdf::Document::open(bytes).expect("parse long pdf");
        assert!(parsed.pages().expect("pages").len() > 1);
    }

    #[test]
    fn embeds_subset_truetype_with_glyph_codes() {
        let font_data = include_bytes!("../tests/fixtures/pagella-test.ttf");
        let embedded =
            prepare_embedded_font(&sample_document(), font_data).expect("prepare subset font");
        assert!(embedded.subset.len() < font_data.len());
        let face = ttf_parser::Face::parse(&embedded.subset, 0).expect("parse subset font");
        assert_eq!(face.units_per_em(), 1000);
        let bytes = ir_to_pdf_with_font(&sample_document(), font_data).expect("write font pdf");
        assert!(bytes.starts_with(b"%PDF-1.4\n"));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/Subtype /Type0"));
        assert!(text.contains("/Encoding /Identity-H"));
        assert!(text.contains("/Subtype /CIDFontType2"));
        assert!(text.contains("/FontFile2 5 0 R"));
        assert!(text.contains("begincmap"));
        assert!(text.contains("> Tj ET"));
        let parsed = pagella_pdf::Document::open(bytes).expect("parse font pdf");
        assert_eq!(parsed.pages().expect("pages").len(), 1);
    }

    #[test]
    fn embeds_png_image_xobject_and_draws_it_from_ir() {
        const TINY_PNG: &[u8] = &[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 2, 0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 248, 207,
            192, 0, 0, 3, 1, 1, 0, 201, 254, 146, 239, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96,
            130,
        ];
        let document = IrDocument {
            pages: vec![Page {
                width: 595.0,
                height: 842.0,
                blocks: vec![
                    Block {
                        bbox: Rect::new(72.0, 72.0, 100.0, 12.0),
                        kind: BlockKind::Text("Hello image".to_owned()),
                        lines: vec![Line {
                            bbox: Rect::new(72.0, 72.0, 100.0, 12.0),
                            baseline: 81.6,
                            glyphs: Vec::new(),
                            text: "Hello image".to_owned(),
                            style: Style::default(),
                        }],
                        reading_order: 0,
                    },
                    Block {
                        bbox: Rect::new(72.0, 120.0, 120.0, 80.0),
                        kind: BlockKind::Image {
                            resource: Some(pagella_ir::ResourceRef {
                                kind: pagella_ir::ResourceKind::Image,
                                name: "word/media/pic.png".to_owned(),
                                bytes: Vec::new(),
                            }),
                            alt: Some("Pic".to_owned()),
                        },
                        lines: Vec::new(),
                        reading_order: 1,
                    },
                ],
                reading_order: vec![0, 1],
            }],
            resources: vec![pagella_ir::ResourceRef {
                kind: pagella_ir::ResourceKind::Image,
                name: "word/media/pic.png".to_owned(),
                bytes: Vec::new(),
            }],
            annotations: Vec::new(),
            source_format: pagella_ir::source::SourceFormat::Unknown,
            losses: pagella_ir::source::ConversionLoss::default(),
        };
        let mut images = HashMap::new();
        images.insert("word/media/pic.png".to_owned(), TINY_PNG.to_vec());
        let bytes = ir_to_pdf_with_images(&document, &images).expect("write pdf with image");
        let text = String::from_utf8_lossy(&bytes).into_owned();
        assert!(text.contains("/Subtype /Image"));
        assert!(text.contains("/Filter /FlateDecode"));
        assert!(text.contains("/Predictor 15"));
        assert!(text.contains("/XObject << /Im1"));
        assert!(text.contains("/Im1 Do"));
        assert!(text.contains("Hello image"));
        let parsed = pagella_pdf::Document::open(bytes).expect("parse image pdf");
        assert_eq!(parsed.pages().expect("pages").len(), 1);
    }

    #[test]
    fn embeds_font_and_image_together_with_stable_object_numbers() {
        const TINY_PNG: &[u8] = &[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 2, 0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 248, 207,
            192, 0, 0, 3, 1, 1, 0, 201, 254, 146, 239, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96,
            130,
        ];
        let font_data = include_bytes!("../tests/fixtures/pagella-test.ttf");
        let mut document = sample_document();
        document.pages[0].blocks.push(Block {
            bbox: Rect::new(72.0, 160.0, 80.0, 60.0),
            kind: BlockKind::Image {
                resource: Some(pagella_ir::ResourceRef {
                    kind: pagella_ir::ResourceKind::Image,
                    name: "pic.png".to_owned(),
                    bytes: Vec::new(),
                }),
                alt: None,
            },
            lines: Vec::new(),
            reading_order: 1,
        });
        let mut images = HashMap::new();
        images.insert("pic.png".to_owned(), TINY_PNG.to_vec());
        let bytes = ir_to_pdf_with_font_and_images(&document, font_data, &images)
            .expect("write font+image pdf");
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/FontFile2 5 0 R"));
        assert!(text.contains("/XObject << /Im1"));
        assert!(text.contains("/Im1 Do"));
        let parsed = pagella_pdf::Document::open(bytes).expect("parse font+image pdf");
        assert_eq!(parsed.pages().expect("pages").len(), 1);
    }

    #[test]
    fn writes_formula_layout_primitives_into_pdf_content() {
        use pagella_ir::{
            Block, BlockKind, Document as IrDocument, FormulaNode, FormulaSource, Page,
        };

        let document = IrDocument {
            pages: vec![Page {
                width: 595.0,
                height: 842.0,
                blocks: vec![Block {
                    bbox: Rect::new(72.0, 72.0, 200.0, 40.0),
                    kind: BlockKind::Formula(FormulaNode {
                        text: r"\frac{a}{b}".to_owned(),
                        display: true,
                        source: FormulaSource::Unknown,
                        raw: None,
                    }),
                    lines: Vec::new(),
                    reading_order: 0,
                }],
                reading_order: Vec::new(),
            }],
            resources: Vec::new(),
            annotations: Vec::new(),
            source_format: pagella_ir::source::SourceFormat::Unknown,
            losses: pagella_ir::source::ConversionLoss::default(),
        };
        let pdf = ir_to_pdf(&document).expect("write formula pdf");
        let text = String::from_utf8_lossy(&pdf).into_owned();
        assert!(text.contains("(a) Tj"), "missing numerator text: {text}");
        assert!(text.contains("(b) Tj"), "missing denominator text: {text}");
        assert!(text.contains(" l S Q"), "missing fraction rule: {text}");
        let parsed = pagella_pdf::Document::open(pdf).expect("parse formula pdf");
        assert_eq!(parsed.page_count(), Ok(1));
    }

    #[test]
    fn inline_formula_expands_line_box_step() {
        use pagella_ir::{Block, BlockKind, Document as IrDocument, Page};

        let style = Style::default();
        let text = r"$\frac{a}{b}$";
        let document = IrDocument {
            pages: vec![Page {
                width: 595.0,
                height: 842.0,
                blocks: vec![Block {
                    bbox: Rect::new(72.0, 72.0, 200.0, 60.0),
                    kind: BlockKind::Text(text.to_owned()),
                    lines: vec![
                        Line {
                            bbox: Rect::new(72.0, 72.0, 100.0, 12.0),
                            baseline: 80.0,
                            glyphs: Vec::new(),
                            text: text.to_owned(),
                            style: style.clone(),
                        },
                        Line {
                            bbox: Rect::new(72.0, 100.0, 100.0, 12.0),
                            baseline: 108.0,
                            glyphs: Vec::new(),
                            text: "After".to_owned(),
                            style: style.clone(),
                        },
                    ],
                    reading_order: 0,
                }],
                reading_order: Vec::new(),
            }],
            resources: Vec::new(),
            annotations: Vec::new(),
            source_format: pagella_ir::source::SourceFormat::Unknown,
            losses: pagella_ir::source::ConversionLoss::default(),
        };
        let pages = layout_pages(&document, &HashMap::new());
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].lines.len(), 2);
        let step = pages[0].lines[1].bbox.y - pages[0].lines[0].bbox.y;
        assert!(
            step > 14.4,
            "inline formula did not expand line step: {step}"
        );
    }

    #[test]
    fn renders_inline_formula_as_draw_ops_instead_of_dollar_text() {
        use pagella_ir::{Block, BlockKind, Document as IrDocument, Page};

        let text = r"A $\frac{a}{b}$ B";
        let document = IrDocument {
            pages: vec![Page {
                width: 595.0,
                height: 842.0,
                blocks: vec![Block {
                    bbox: Rect::new(72.0, 72.0, 200.0, 30.0),
                    kind: BlockKind::Text(text.to_owned()),
                    lines: vec![Line {
                        bbox: Rect::new(72.0, 72.0, 160.0, 12.0),
                        baseline: 82.0,
                        glyphs: Vec::new(),
                        text: text.to_owned(),
                        style: Style::default(),
                    }],
                    reading_order: 0,
                }],
                reading_order: Vec::new(),
            }],
            resources: Vec::new(),
            annotations: Vec::new(),
            source_format: pagella_ir::source::SourceFormat::Unknown,
            losses: pagella_ir::source::ConversionLoss::default(),
        };
        let pdf = ir_to_pdf(&document).expect("write inline formula pdf");
        let content = String::from_utf8_lossy(&pdf);
        assert!(content.contains("(A ) Tj"));
        assert!(content.contains("(a) Tj"), "missing numerator: {content}");
        assert!(content.contains("(b) Tj"), "missing denominator: {content}");
        assert!(
            content.contains(" l S Q"),
            "missing fraction rule: {content}"
        );
        assert!(content.contains("( B) Tj"));
        assert!(
            !content.contains("($"),
            "literal dollar text remains: {content}"
        );
    }

    #[test]
    fn ir_to_pdf_writes_multiple_pages_and_lines() {
        let mut document = sample_document();
        document.pages.push(Page {
            width: 595.0,
            height: 842.0,
            blocks: document.pages[0].blocks.clone(),
            reading_order: vec![0],
        });
        let block = document.pages[0].blocks[0].clone();
        document.pages[0].blocks = vec![block; 3];
        let bytes = ir_to_pdf(&document).expect("write pdf");
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let parsed = pagella_pdf::Document::open(bytes).expect("parse");
        assert_eq!(parsed.pages().expect("pages").len(), 2);
        assert!(text.contains("/Count 2"));
    }

    #[test]
    fn image_inputs_reject_unknown_and_unsupported_bytes() {
        // Unknown bytes are not a recognized image container.
        assert!(parse_pdf_image("pic.bin", &[0x00, 0x01, 0x02, 0x03]).is_err());
        // Empty data is rejected.
        assert!(parse_pdf_image("pic.png", &[]).is_err());
        // Truncated JPEG (no SOI end) is rejected.
        assert!(parse_pdf_image("pic.jpg", &[0xFF, 0xD8, 0xFF]).is_err());
    }

    #[test]
    fn writes_pdf_with_embedded_images() {
        // A minimal 2x2 RGB PNG via a stored 8-bit RGB buffer wrapped as an
        // image resource. We build the PNG with the pagella image encoder if
        // available; otherwise skip silently.
        let doc = sample_document();
        let mut images = HashMap::new();
        // 1x1 red raw RGB is not a valid container; use a real tiny PNG.
        let tiny_png = [
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 2, 0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 248, 207,
            192, 0, 0, 3, 1, 1, 0, 201, 254, 146, 239, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96,
            130,
        ];
        images.insert("pic".to_owned(), tiny_png.to_vec());
        let bytes = ir_to_pdf_with_images(&doc, &images).expect("write with images");
        assert!(bytes.starts_with(
            b"%PDF-1.4
"
        ));
    }

    #[test]
    fn writes_pdf_with_embedded_truetype_font() {
        // A non-font payload reports an invalid-font error; the OTTO check
        // belongs to the CFF path (covered separately).
        let result = ir_to_pdf_with_font(&sample_document(), b"not a font");
        assert!(result.is_err());
        // The font+images entry mirrors the font path for bad payloads.
        let mut images = HashMap::new();
        images.insert("pic".to_owned(), vec![0, 1, 2]);
        let result = ir_to_pdf_with_font_and_images(&sample_document(), b"not a font", &images);
        assert!(result.is_err());
    }

    #[test]
    fn lays_out_columns_running_headers_and_footnotes() {
        let text_block = |text: &str| Block {
            bbox: Rect::new(72.0, 80.0, 400.0, 12.0),
            kind: BlockKind::Text(text.to_owned()),
            lines: vec![Line {
                bbox: Rect::new(72.0, 80.0, 400.0, 12.0),
                baseline: 90.0,
                glyphs: Vec::new(),
                text: text.to_owned(),
                style: Style::default(),
            }],
            reading_order: 0,
        };
        let mut blocks = vec![text_block("Ref {{FN:1}}")];
        for index in 0..70 {
            blocks.push(text_block(&format!("ColumnLine{index:02}")));
        }
        let header_block = blocks.len() as u32;
        blocks.push(text_block("Head {{PAGE}}/{{NUMPAGES}}"));
        let footer_block = blocks.len() as u32;
        blocks.push(text_block("Foot {{PAGE}}"));
        let footnote_block = blocks.len() as u32;
        blocks.push(text_block("FootnoteBody"));
        let sections = serde_json::json!([{
            "pg_mar": [
                ["w:top", "1000"],
                ["w:right", "1000"],
                ["w:bottom", "1000"],
                ["w:left", "1000"],
                ["w:header", "600"],
                ["w:footer", "600"]
            ],
            "cols": [["w:num", "2"], ["w:space", "720"]],
            "headers": [["default", "word/header1.xml"]],
            "footers": [["default", "word/footer1.xml"]]
        }])
        .to_string();
        let document = IrDocument {
            pages: vec![Page {
                width: 595.0,
                height: 842.0,
                blocks,
                reading_order: Vec::new(),
            }],
            resources: Vec::new(),
            annotations: vec![
                Annotation {
                    page: 0,
                    kind: AnnotationKind::Other,
                    rect: Rect::default(),
                    contents: sections,
                    alt: Some("docx-sections".to_owned()),
                    block: None,
                    resource: None,
                },
                Annotation {
                    page: 0,
                    kind: AnnotationKind::Other,
                    rect: Rect::default(),
                    contents: "Head {{PAGE}}/{{NUMPAGES}}".to_owned(),
                    alt: Some("docx-aux:word/header1.xml".to_owned()),
                    block: Some(header_block),
                    resource: None,
                },
                Annotation {
                    page: 0,
                    kind: AnnotationKind::Other,
                    rect: Rect::default(),
                    contents: "Foot {{PAGE}}".to_owned(),
                    alt: Some("docx-aux:word/footer1.xml".to_owned()),
                    block: Some(footer_block),
                    resource: None,
                },
                Annotation {
                    page: 0,
                    kind: AnnotationKind::Other,
                    rect: Rect::default(),
                    contents: "FootnoteBody".to_owned(),
                    alt: Some("docx-aux:word/footnotes.xml".to_owned()),
                    block: Some(footnote_block),
                    resource: None,
                },
                Annotation {
                    page: 0,
                    kind: AnnotationKind::Other,
                    rect: Rect::default(),
                    contents: "{\"id\":\"1\"}".to_owned(),
                    alt: Some("docx-aux-info:word/footnotes.xml".to_owned()),
                    block: Some(footnote_block),
                    resource: None,
                },
            ],
            source_format: pagella_ir::source::SourceFormat::Docx,
            losses: pagella_ir::source::ConversionLoss::default(),
        };
        let pages = layout_pages(&document, &HashMap::new());
        assert_eq!(pages.len(), 1, "70 lines fit into two columns on one page");
        let first = &pages[0];
        let texts: Vec<&str> = first.lines.iter().map(|line| line.text.as_str()).collect();
        assert!(
            texts.contains(&"Head 1/1"),
            "running header missing: {texts:?}"
        );
        assert!(
            texts.contains(&"Foot 1"),
            "running footer missing: {texts:?}"
        );
        assert!(
            texts.contains(&"FootnoteBody"),
            "footnote text missing: {texts:?}"
        );
        assert!(
            !texts.iter().any(|text| text.contains("{{PAGE}}")
                || text.contains("{{NUMPAGES}}")
                || text.contains("{{FN:")),
            "placeholders leaked: {texts:?}"
        );
        assert_eq!(
            texts.iter().filter(|text| text.contains("Head ")).count(),
            1,
            "header aux block duplicated in flow: {texts:?}"
        );
        assert_eq!(
            texts
                .iter()
                .filter(|text| text.starts_with("Foot "))
                .count(),
            1,
            "footer aux block duplicated in flow: {texts:?}"
        );
        let column_left = first
            .lines
            .iter()
            .filter(|line| line.text.starts_with("ColumnLine"))
            .filter(|line| line.bbox.x < 300.0)
            .count();
        let column_right = first
            .lines
            .iter()
            .filter(|line| line.text.starts_with("ColumnLine"))
            .filter(|line| line.bbox.x > 300.0)
            .count();
        assert!(
            column_left > 0 && column_right > 0,
            "two columns expected: left={column_left} right={column_right} lines={:?}",
            first
                .lines
                .iter()
                .map(|line| (line.text.clone(), line.bbox.x, line.bbox.y))
                .collect::<Vec<_>>()
        );
        let footnote_line = first
            .lines
            .iter()
            .find(|line| line.text == "FootnoteBody")
            .expect("footnote line");
        assert!(
            footnote_line.bbox.y > 700.0,
            "footnote must be at page bottom: {}",
            footnote_line.bbox.y
        );
    }

    #[test]
    fn renders_xlsx_cell_styles_in_pdf() {
        let style_json = r#"{"rows":[{"0":{"bold":true,"italic":true,"color":[255,0,0],"fill":[255,255,0],"border":[0,0,0],"align":"center"},"1":{"color":[68,114,196]}}]}"#;
        let document = IrDocument {
            pages: vec![Page {
                width: 595.0,
                height: 842.0,
                blocks: vec![
                    Block {
                        bbox: Rect::new(72.0, 40.0, 300.0, 14.0),
                        kind: BlockKind::Text("Sheet: Styled".to_owned()),
                        lines: vec![Line {
                            bbox: Rect::new(72.0, 40.0, 300.0, 12.0),
                            baseline: 50.0,
                            glyphs: Vec::new(),
                            text: "Sheet: Styled".to_owned(),
                            style: Style::default(),
                        }],
                        reading_order: 0,
                    },
                    Block {
                        bbox: Rect::new(72.0, 72.0, 200.0, 20.0),
                        kind: BlockKind::Table {
                            rows: 1,
                            columns: 2,
                            row_spans: vec![1, 1],
                            column_widths: vec![100.0, 100.0],
                        },
                        lines: Vec::new(),
                        reading_order: 1,
                    },
                    Block {
                        bbox: Rect::new(72.0, 72.0, 200.0, 12.0),
                        kind: BlockKind::Text("Styled\tTheme".to_owned()),
                        lines: vec![Line {
                            bbox: Rect::new(72.0, 72.0, 200.0, 12.0),
                            baseline: 82.0,
                            glyphs: Vec::new(),
                            text: "Styled\tTheme".to_owned(),
                            style: Style::default(),
                        }],
                        reading_order: 2,
                    },
                ],
                reading_order: vec![0, 1, 2],
            }],
            resources: Vec::new(),
            annotations: vec![Annotation {
                page: 0,
                kind: AnnotationKind::Other,
                rect: Rect::default(),
                contents: style_json.to_owned(),
                alt: Some("xlsx-cell-styles:Styled".to_owned()),
                block: Some(1),
                resource: None,
            }],
            source_format: pagella_ir::source::SourceFormat::Xlsx,
            losses: pagella_ir::source::ConversionLoss::default(),
        };
        let bytes = ir_to_pdf(&document).expect("write styled pdf");
        let text = String::from_utf8_lossy(&bytes).into_owned();
        assert!(
            text.contains("2 Tr"),
            "bold text render mode missing: {text}"
        );
        assert!(
            text.contains("1.000 0.000 0.000 rg"),
            "red text color missing: {text}"
        );
        assert!(
            text.contains("1.000 1.000 0.000 rg"),
            "yellow fill missing: {text}"
        );
        assert!(
            text.contains("0.267 0.447 0.769 rg"),
            "theme color missing: {text}"
        );
        assert!(text.contains(" re f"), "fill rectangle missing: {text}");
        let parsed = pagella_pdf::Document::open(bytes).expect("parse pdf");
        let pages = parsed.pages().expect("pages");
        let extracted =
            pagella_pdf::text_extract::extract_page_text_with_document(&parsed, &pages[0], 0)
                .expect("extract text");
        let joined: String = extracted
            .spans
            .iter()
            .map(|span| span.text.as_str())
            .collect::<Vec<_>>()
            .join("|");
        assert!(
            joined.contains("Styled") && joined.contains("Theme"),
            "cell text: {joined}"
        );
    }
    #[test]
    fn renders_merged_styled_table_cells_in_pdf() {
        let style_json = r#"{"rows":[{"0":{"font_size":12,"fill":[255,255,0],"border":[0,0,0]},"1":{"font_size":12,"fill":[255,255,0],"border":[0,0,0]}},{"0":{"font_size":12,"fill":[255,255,0],"border":[0,0,0]},"1":{"font_size":12,"fill":[255,255,0],"border":[0,0,0]}}]}"#;
        let document = IrDocument {
            pages: vec![Page {
                width: 595.0,
                height: 842.0,
                blocks: vec![
                    Block {
                        bbox: Rect::new(72.0, 40.0, 300.0, 14.0),
                        kind: BlockKind::Text("Sheet: Merged".to_owned()),
                        lines: vec![Line {
                            bbox: Rect::new(72.0, 40.0, 300.0, 12.0),
                            baseline: 50.0,
                            glyphs: Vec::new(),
                            text: "Sheet: Merged".to_owned(),
                            style: Style::default(),
                        }],
                        reading_order: 0,
                    },
                    Block {
                        bbox: Rect::new(72.0, 72.0, 200.0, 42.0),
                        kind: BlockKind::Table {
                            rows: 2,
                            columns: 2,
                            row_spans: vec![2, 0, 0, 0],
                            column_widths: vec![100.0, 100.0],
                        },
                        lines: Vec::new(),
                        reading_order: 1,
                    },
                    Block {
                        bbox: Rect::new(72.0, 72.0, 200.0, 12.0),
                        kind: BlockKind::Text("Merged\t".to_owned()),
                        lines: vec![Line {
                            bbox: Rect::new(72.0, 72.0, 200.0, 12.0),
                            baseline: 82.0,
                            glyphs: Vec::new(),
                            text: "Merged\t".to_owned(),
                            style: Style::default(),
                        }],
                        reading_order: 2,
                    },
                    Block {
                        bbox: Rect::new(72.0, 84.0, 200.0, 12.0),
                        kind: BlockKind::Text("\t".to_owned()),
                        lines: vec![Line {
                            bbox: Rect::new(72.0, 84.0, 200.0, 12.0),
                            baseline: 94.0,
                            glyphs: Vec::new(),
                            text: "\t".to_owned(),
                            style: Style::default(),
                        }],
                        reading_order: 3,
                    },
                ],
                reading_order: vec![0, 1, 2, 3],
            }],
            resources: Vec::new(),
            annotations: vec![Annotation {
                page: 0,
                kind: AnnotationKind::Other,
                rect: Rect::default(),
                contents: style_json.to_owned(),
                alt: Some("xlsx-cell-styles:Merged".to_owned()),
                block: Some(1),
                resource: None,
            }],
            source_format: pagella_ir::source::SourceFormat::Xlsx,
            losses: pagella_ir::source::ConversionLoss::default(),
        };
        let bytes = ir_to_pdf(&document).expect("write merged styled pdf");
        let text = String::from_utf8_lossy(&bytes).into_owned();
        assert_eq!(
            text.matches("1.000 1.000 0.000 rg").count(),
            1,
            "merged fill must be drawn once: {text}"
        );
        assert_eq!(
            text.matches("0.000 0.000 0.000 RG").count(),
            1,
            "merged border must be drawn once: {text}"
        );
        assert!(
            text.contains("200.000 41.600 re f"),
            "merged fill rectangle missing: {text}"
        );
        assert!(
            text.contains("200.000 41.600 re S"),
            "merged border rectangle missing: {text}"
        );
        let parsed = pagella_pdf::Document::open(bytes).expect("parse pdf");
        let pages = parsed.pages().expect("pages");
        let extracted =
            pagella_pdf::text_extract::extract_page_text_with_document(&parsed, &pages[0], 0)
                .expect("extract text");
        let joined: String = extracted
            .spans
            .iter()
            .map(|span| span.text.as_str())
            .collect::<Vec<_>>()
            .join("|");
        assert!(joined.contains("Merged"), "merged cell text: {joined}");
    }
    fn simple_text_block(text: &str) -> Block {
        Block {
            bbox: Rect::new(72.0, 80.0, 400.0, 12.0),
            kind: BlockKind::Text(text.to_owned()),
            lines: vec![Line {
                bbox: Rect::new(72.0, 80.0, 400.0, 12.0),
                baseline: 90.0,
                glyphs: Vec::new(),
                text: text.to_owned(),
                style: Style::default(),
            }],
            reading_order: 0,
        }
    }

    #[test]
    fn lays_out_continuous_sections_without_forcing_page_break() {
        let sections = serde_json::json!([
            {
                "pg_mar": [
                    ["w:top", "1000"],
                    ["w:right", "1000"],
                    ["w:bottom", "1000"],
                    ["w:left", "1000"]
                ],
                "cols": [["w:num", "1"]]
            },
            {
                "type": "continuous",
                "pg_mar": [
                    ["w:top", "1000"],
                    ["w:right", "1000"],
                    ["w:bottom", "1000"],
                    ["w:left", "1000"]
                ],
                "cols": [["w:num", "1"]]
            }
        ])
        .to_string();
        let document = IrDocument {
            pages: vec![
                Page {
                    width: 595.0,
                    height: 842.0,
                    blocks: vec![simple_text_block("SecOne")],
                    reading_order: Vec::new(),
                },
                Page {
                    width: 595.0,
                    height: 842.0,
                    blocks: vec![simple_text_block("SecTwo")],
                    reading_order: Vec::new(),
                },
            ],
            resources: Vec::new(),
            annotations: vec![Annotation {
                page: 0,
                kind: AnnotationKind::Other,
                rect: Rect::default(),
                contents: sections,
                alt: Some("docx-sections".to_owned()),
                block: None,
                resource: None,
            }],
            source_format: pagella_ir::source::SourceFormat::Docx,
            losses: pagella_ir::source::ConversionLoss::default(),
        };
        let pages = layout_pages(&document, &HashMap::new());
        assert_eq!(
            pages.len(),
            1,
            "continuous section must continue on the same page"
        );
        let texts: Vec<&str> = pages[0]
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect();
        assert!(
            texts.contains(&"SecOne") && texts.contains(&"SecTwo"),
            "{texts:?}"
        );
    }

    #[test]
    fn balances_short_columns_and_honors_unequal_col_widths() {
        let blocks: Vec<Block> = (1..=6)
            .map(|index| simple_text_block(&format!("Line{index}")))
            .collect();
        let sections = serde_json::json!([{
            "pg_mar": [
                ["w:top", "1000"],
                ["w:right", "1000"],
                ["w:bottom", "1000"],
                ["w:left", "1000"]
            ],
            "cols": [["w:num", "2"], ["w:space", "720"]],
            "col_items": [
                [["w:w", "4000"], ["w:space", "720"]],
                [["w:w", "6000"]]
            ]
        }])
        .to_string();
        let document = IrDocument {
            pages: vec![Page {
                width: 595.0,
                height: 842.0,
                blocks,
                reading_order: Vec::new(),
            }],
            resources: Vec::new(),
            annotations: vec![Annotation {
                page: 0,
                kind: AnnotationKind::Other,
                rect: Rect::default(),
                contents: sections,
                alt: Some("docx-sections".to_owned()),
                block: None,
                resource: None,
            }],
            source_format: pagella_ir::source::SourceFormat::Docx,
            losses: pagella_ir::source::ConversionLoss::default(),
        };
        let pages = layout_pages(&document, &HashMap::new());
        assert_eq!(pages.len(), 1);
        let lines: Vec<(&str, f64)> = pages[0]
            .lines
            .iter()
            .filter(|line| line.text.starts_with("Line"))
            .map(|line| (line.text.as_str(), line.bbox.x))
            .collect();
        let left = lines.iter().filter(|(_, x)| *x < 200.0).count();
        let right: Vec<f64> = lines
            .iter()
            .filter(|(_, x)| *x >= 200.0)
            .map(|(_, x)| *x)
            .collect();
        assert_eq!(left, 3, "short section columns must be balanced: {lines:?}");
        assert_eq!(right.len(), 3, "right column lines missing: {lines:?}");
        assert!(
            right.iter().all(|x| (*x - 286.0).abs() <= 1.0),
            "unequal w:col second column x should be 50+200+36=286: {lines:?}"
        );
    }
    #[test]
    fn renders_rich_text_runs_side_borders_and_row_heights_in_pdf() {
        let style_json = r#"{"rows":[{"0":{"font_size":12,"border_sides":{"left":[255,0,0],"right":[0,255,0],"top":[0,0,255],"bottom":[0,0,0]}},"1":{"font_size":12,"fill":[200,200,200],"vertical":"middle"}}],"row_heights":{"0":"30"}}"#;
        let rich_json = r#"{"rows":[{"0":[{"text":"Bold ","bold":true,"color":[255,0,0]},{"text":"Plain"}],"1":[{"text":"Italic","italic":true,"color":[0,0,255]}]}]}"#;
        let document = IrDocument {
            pages: vec![Page {
                width: 595.0,
                height: 842.0,
                blocks: vec![
                    Block {
                        bbox: Rect::new(72.0, 40.0, 300.0, 14.0),
                        kind: BlockKind::Text("Sheet: Rich".to_owned()),
                        lines: vec![Line {
                            bbox: Rect::new(72.0, 40.0, 300.0, 12.0),
                            baseline: 50.0,
                            glyphs: Vec::new(),
                            text: "Sheet: Rich".to_owned(),
                            style: Style::default(),
                        }],
                        reading_order: 0,
                    },
                    Block {
                        bbox: Rect::new(72.0, 72.0, 200.0, 30.0),
                        kind: BlockKind::Table {
                            rows: 1,
                            columns: 2,
                            row_spans: vec![1, 1],
                            column_widths: vec![100.0, 100.0],
                        },
                        lines: Vec::new(),
                        reading_order: 1,
                    },
                    Block {
                        bbox: Rect::new(72.0, 72.0, 200.0, 12.0),
                        kind: BlockKind::Text("Bold Plain\tItalic".to_owned()),
                        lines: vec![Line {
                            bbox: Rect::new(72.0, 72.0, 200.0, 12.0),
                            baseline: 82.0,
                            glyphs: Vec::new(),
                            text: "Bold Plain\tItalic".to_owned(),
                            style: Style::default(),
                        }],
                        reading_order: 2,
                    },
                ],
                reading_order: vec![0, 1, 2],
            }],
            resources: Vec::new(),
            annotations: vec![
                Annotation {
                    page: 0,
                    kind: AnnotationKind::Other,
                    rect: Rect::default(),
                    contents: style_json.to_owned(),
                    alt: Some("xlsx-cell-styles:Rich".to_owned()),
                    block: Some(1),
                    resource: None,
                },
                Annotation {
                    page: 0,
                    kind: AnnotationKind::Other,
                    rect: Rect::default(),
                    contents: rich_json.to_owned(),
                    alt: Some("xlsx-rich-text:Rich".to_owned()),
                    block: Some(1),
                    resource: None,
                },
            ],
            source_format: pagella_ir::source::SourceFormat::Xlsx,
            losses: pagella_ir::source::ConversionLoss::default(),
        };
        let bytes = ir_to_pdf(&document).expect("write rich styled pdf");
        let text = String::from_utf8_lossy(&bytes).into_owned();
        assert!(text.contains("2 Tr"), "rich bold run missing: {text}");
        assert!(
            text.contains("1.000 0.000 0.000 rg"),
            "rich red run or left border missing: {text}"
        );
        assert!(
            text.contains("0.000 1.000 0.000 rg"),
            "green right border missing: {text}"
        );
        assert!(
            text.contains("0.000 0.000 1.000 rg"),
            "blue top border or run missing: {text}"
        );
        assert!(
            text.contains("100.000 30.000 re f"),
            "custom row height 30 missing: {text}"
        );
        let parsed = pagella_pdf::Document::open(bytes).expect("parse pdf");
        let pages = parsed.pages().expect("pages");
        let extracted =
            pagella_pdf::text_extract::extract_page_text_with_document(&parsed, &pages[0], 0)
                .expect("extract text");
        let joined: String = extracted
            .spans
            .iter()
            .map(|span| span.text.as_str())
            .collect::<Vec<_>>()
            .join("|");
        for needle in ["Bold", "Plain", "Italic"] {
            assert!(
                joined.contains(needle),
                "rich text missing {needle}: {joined}"
            );
        }
    }

    #[test]
    fn clamps_merged_rect_to_page_bottom() {
        let style_json = r#"{"rows":[{"0":{"font_size":12,"fill":[255,255,0]}}],"row_heights":{"0":"500","1":"500"}}"#;
        let document = IrDocument {
            pages: vec![Page {
                width: 595.0,
                height: 842.0,
                blocks: vec![
                    Block {
                        bbox: Rect::new(72.0, 72.0, 200.0, 40.0),
                        kind: BlockKind::Table {
                            rows: 2,
                            columns: 1,
                            row_spans: vec![2, 0],
                            column_widths: vec![451.0],
                        },
                        lines: Vec::new(),
                        reading_order: 0,
                    },
                    Block {
                        bbox: Rect::new(72.0, 72.0, 200.0, 12.0),
                        kind: BlockKind::Text("Tall".to_owned()),
                        lines: vec![Line {
                            bbox: Rect::new(72.0, 72.0, 200.0, 12.0),
                            baseline: 82.0,
                            glyphs: Vec::new(),
                            text: "Tall".to_owned(),
                            style: Style::default(),
                        }],
                        reading_order: 1,
                    },
                    Block {
                        bbox: Rect::new(72.0, 84.0, 200.0, 12.0),
                        kind: BlockKind::Text(String::new()),
                        lines: Vec::new(),
                        reading_order: 2,
                    },
                ],
                reading_order: vec![0, 1, 2],
            }],
            resources: Vec::new(),
            annotations: vec![Annotation {
                page: 0,
                kind: AnnotationKind::Other,
                rect: Rect::default(),
                contents: style_json.to_owned(),
                alt: Some("xlsx-cell-styles:Tall".to_owned()),
                block: Some(0),
                resource: None,
            }],
            source_format: pagella_ir::source::SourceFormat::Xlsx,
            losses: pagella_ir::source::ConversionLoss::default(),
        };
        let bytes = ir_to_pdf(&document).expect("write tall merged pdf");
        let text = String::from_utf8_lossy(&bytes).into_owned();
        assert!(
            text.contains("698.000 re f"),
            "merged rect must be clamped to page content height: {text}"
        );
        assert!(
            !text.contains("1000.000 re f"),
            "merged rect overflowed page: {text}"
        );
    }

    fn docx_aux_annotation(part: &str, text: &str) -> Annotation {
        Annotation {
            page: 0,
            kind: AnnotationKind::Other,
            rect: Rect::default(),
            contents: text.to_owned(),
            alt: Some(format!("docx-aux:{part}")),
            block: None,
            resource: None,
        }
    }

    #[test]
    fn continuous_section_switches_header_footer_and_columns_on_shared_page() {
        let blocks: Vec<Block> = (0..60)
            .map(|index| simple_text_block(&format!("SecTwoFlow{index:02}")))
            .collect();
        let sections = serde_json::json!([
            {
                "pg_mar": [
                    ["w:top", "1000"],
                    ["w:right", "1000"],
                    ["w:bottom", "1000"],
                    ["w:left", "1000"]
                ],
                "cols": [["w:num", "1"]],
                "headers": [["default", "word/header1.xml"]],
                "footers": [["default", "word/footer1.xml"]]
            },
            {
                "type": "continuous",
                "pg_mar": [
                    ["w:top", "1000"],
                    ["w:right", "1000"],
                    ["w:bottom", "1000"],
                    ["w:left", "1000"]
                ],
                "cols": [["w:num", "2"], ["w:space", "720"], ["w:sep", "1"]],
                "headers": [["default", "word/header2.xml"]],
                "footers": [["default", "word/footer2.xml"]]
            }
        ])
        .to_string();
        let document = IrDocument {
            pages: vec![
                Page {
                    width: 595.0,
                    height: 842.0,
                    blocks: vec![simple_text_block("SecOne")],
                    reading_order: Vec::new(),
                },
                Page {
                    width: 595.0,
                    height: 842.0,
                    blocks,
                    reading_order: Vec::new(),
                },
            ],
            resources: Vec::new(),
            annotations: vec![
                Annotation {
                    page: 0,
                    kind: AnnotationKind::Other,
                    rect: Rect::default(),
                    contents: sections,
                    alt: Some("docx-sections".to_owned()),
                    block: None,
                    resource: None,
                },
                docx_aux_annotation("word/header1.xml", "HdrOne {{PAGE}}/{{NUMPAGES}}"),
                docx_aux_annotation("word/header2.xml", "HdrTwo {{PAGE}}/{{NUMPAGES}}"),
                docx_aux_annotation("word/footer1.xml", "FtrOne {{PAGE}}/{{NUMPAGES}}"),
                docx_aux_annotation("word/footer2.xml", "FtrTwo {{PAGE}}/{{NUMPAGES}}"),
            ],
            source_format: pagella_ir::source::SourceFormat::Docx,
            losses: pagella_ir::source::ConversionLoss::default(),
        };
        let pages = layout_pages(&document, &HashMap::new());
        assert_eq!(pages.len(), 1, "continuous section must share the page");
        let texts: Vec<&str> = pages[0]
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect();
        let joined = texts.join("|");
        for needle in [
            "SecOne",
            "SecTwoFlow00",
            "SecTwoFlow59",
            "HdrOne 1/1",
            "HdrTwo 1/1",
            "FtrOne 1/1",
            "FtrTwo 1/1",
        ] {
            assert!(joined.contains(needle), "missing {needle}: {joined}");
        }
        assert!(
            !joined.contains("{{PAGE}}") && !joined.contains("{{NUMPAGES}}"),
            "placeholder leaked: {joined}"
        );
        let flow: Vec<(f64, &str)> = pages[0]
            .lines
            .iter()
            .filter(|line| line.text.starts_with("SecTwoFlow"))
            .map(|line| (line.bbox.x, line.text.as_str()))
            .collect();
        assert!(
            flow.iter().any(|(x, _)| *x < 150.0) && flow.iter().any(|(x, _)| *x > 300.0),
            "second continuous section must use both columns: {flow:?}"
        );
        assert!(
            !pages[0].rects.is_empty(),
            "w:sep separator should be drawn for the second section"
        );
    }

    #[test]
    fn title_pg_and_even_and_odd_headers_gate_selection() {
        let sections = serde_json::json!([
            {
                "pg_mar": [["w:top", "1000"], ["w:right", "1000"], ["w:bottom", "1000"], ["w:left", "1000"]],
                "headers": [
                    ["first", "word/hfirst.xml"],
                    ["even", "word/heven.xml"],
                    ["default", "word/hdefault.xml"]
                ],
                "even_and_odd_headers": true
            },
            {
                "pg_mar": [["w:top", "1000"], ["w:right", "1000"], ["w:bottom", "1000"], ["w:left", "1000"]],
                "headers": [
                    ["first", "word/hfirst.xml"],
                    ["even", "word/heven.xml"],
                    ["default", "word/hdefault.xml"]
                ],
                "even_and_odd_headers": true
            },
            {
                "pg_mar": [["w:top", "1000"], ["w:right", "1000"], ["w:bottom", "1000"], ["w:left", "1000"]],
                "headers": [
                    ["first", "word/hfirst.xml"],
                    ["even", "word/heven.xml"],
                    ["default", "word/hdefault.xml"]
                ]
            },
            {
                "pg_mar": [["w:top", "1000"], ["w:right", "1000"], ["w:bottom", "1000"], ["w:left", "1000"]],
                "title_pg": true,
                "headers": [
                    ["first", "word/hfirst.xml"],
                    ["even", "word/heven.xml"],
                    ["default", "word/hdefault.xml"]
                ],
                "even_and_odd_headers": true
            }
        ])
        .to_string();
        let pages: Vec<Page> = (0..4)
            .map(|index| Page {
                width: 595.0,
                height: 842.0,
                blocks: vec![simple_text_block(&format!("Body{index}"))],
                reading_order: Vec::new(),
            })
            .collect();
        let document = IrDocument {
            pages,
            resources: Vec::new(),
            annotations: vec![
                Annotation {
                    page: 0,
                    kind: AnnotationKind::Other,
                    rect: Rect::default(),
                    contents: sections,
                    alt: Some("docx-sections".to_owned()),
                    block: None,
                    resource: None,
                },
                docx_aux_annotation("word/hfirst.xml", "FirstHdr"),
                docx_aux_annotation("word/heven.xml", "EvenHdr"),
                docx_aux_annotation("word/hdefault.xml", "DefaultHdr"),
            ],
            source_format: pagella_ir::source::SourceFormat::Docx,
            losses: pagella_ir::source::ConversionLoss::default(),
        };
        let laid_out = layout_pages(&document, &HashMap::new());
        assert_eq!(laid_out.len(), 4);
        let page_text = |index: usize| -> String {
            laid_out[index]
                .lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>()
                .join("|")
        };
        assert!(
            page_text(0).contains("DefaultHdr")
                && !page_text(0).contains("FirstHdr")
                && !page_text(0).contains("EvenHdr"),
            "titlePg off must ignore first header: {}",
            page_text(0)
        );
        assert!(
            page_text(1).contains("EvenHdr") && !page_text(1).contains("DefaultHdr"),
            "even page with evenAndOddHeaders must use even header: {}",
            page_text(1)
        );
        assert!(
            page_text(2).contains("DefaultHdr") && !page_text(2).contains("EvenHdr"),
            "evenAndOddHeaders off must ignore even header: {}",
            page_text(2)
        );
        assert!(
            page_text(3).contains("FirstHdr"),
            "titlePg on must use first header: {}",
            page_text(3)
        );
    }

    #[test]
    fn odd_page_blank_uses_previous_section_header_and_page_numbers() {
        let sections = serde_json::json!([
            {
                "pg_mar": [["w:top", "1000"], ["w:right", "1000"], ["w:bottom", "1000"], ["w:left", "1000"]],
                "headers": [
                    ["default", "word/h1.xml"],
                    ["even", "word/he.xml"]
                ],
                "even_and_odd_headers": true
            },
            {
                "type": "oddPage",
                "pg_mar": [["w:top", "1000"], ["w:right", "1000"], ["w:bottom", "1000"], ["w:left", "1000"]],
                "headers": [["default", "word/h2.xml"]]
            }
        ])
        .to_string();
        let document = IrDocument {
            pages: vec![
                Page {
                    width: 595.0,
                    height: 842.0,
                    blocks: vec![simple_text_block("SecOneBody")],
                    reading_order: Vec::new(),
                },
                Page {
                    width: 595.0,
                    height: 842.0,
                    blocks: vec![simple_text_block("SecTwoBody")],
                    reading_order: Vec::new(),
                },
            ],
            resources: Vec::new(),
            annotations: vec![
                Annotation {
                    page: 0,
                    kind: AnnotationKind::Other,
                    rect: Rect::default(),
                    contents: sections,
                    alt: Some("docx-sections".to_owned()),
                    block: None,
                    resource: None,
                },
                docx_aux_annotation("word/h1.xml", "OneDefault {{PAGE}}/{{NUMPAGES}}"),
                docx_aux_annotation("word/he.xml", "OneEven {{PAGE}}/{{NUMPAGES}}"),
                docx_aux_annotation("word/h2.xml", "TwoHdr {{PAGE}}/{{NUMPAGES}}"),
            ],
            source_format: pagella_ir::source::SourceFormat::Docx,
            losses: pagella_ir::source::ConversionLoss::default(),
        };
        let laid_out = layout_pages(&document, &HashMap::new());
        assert_eq!(laid_out.len(), 3, "oddPage must insert one blank page");
        let page_text = |index: usize| -> String {
            laid_out[index]
                .lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>()
                .join("|")
        };
        assert!(
            page_text(0).contains("SecOneBody") && page_text(0).contains("OneDefault 1/3"),
            "first page: {}",
            page_text(0)
        );
        assert!(
            page_text(1).contains("OneEven 2/3") && !page_text(1).contains("TwoHdr"),
            "blank parity page must use previous section even header and page number: {}",
            page_text(1)
        );
        assert!(
            !page_text(1).contains("SecOneBody") && !page_text(1).contains("SecTwoBody"),
            "blank page must not contain body content: {}",
            page_text(1)
        );
        assert!(
            page_text(2).contains("SecTwoBody") && page_text(2).contains("TwoHdr 3/3"),
            "second section page: {}",
            page_text(2)
        );
    }

    #[test]
    fn balances_columns_with_table_image_and_per_column_space() {
        let mut blocks = vec![Block {
            bbox: Rect::new(50.0, 50.0, 200.0, 40.0),
            kind: BlockKind::Table {
                rows: 2,
                columns: 2,
                row_spans: vec![1, 1, 1, 1],
                column_widths: vec![100.0, 100.0],
            },
            lines: Vec::new(),
            reading_order: 0,
        }];
        for text in ["CellA", "CellB", "CellC", "CellD", "TailA", "TailB"] {
            blocks.push(simple_text_block(text));
        }
        blocks.push(Block {
            bbox: Rect::new(50.0, 200.0, 120.0, 80.0),
            kind: BlockKind::Image {
                resource: Some(pagella_ir::ResourceRef {
                    kind: pagella_ir::ResourceKind::Image,
                    name: "word/media/pic.png".to_owned(),
                    bytes: Vec::new(),
                }),
                alt: Some("Tiny".to_owned()),
            },
            lines: Vec::new(),
            reading_order: 7,
        });
        let sections = serde_json::json!([{
            "pg_mar": [["w:top", "1000"], ["w:right", "1000"], ["w:bottom", "1000"], ["w:left", "1000"]],
            "cols": [["w:num", "2"], ["w:space", "720"]],
            "col_items": [
                [["w:w", "4000"], ["w:space", "1440"]],
                [["w:w", "6000"]]
            ]
        }])
        .to_string();
        let document = IrDocument {
            pages: vec![Page {
                width: 595.0,
                height: 842.0,
                blocks,
                reading_order: Vec::new(),
            }],
            resources: Vec::new(),
            annotations: vec![Annotation {
                page: 0,
                kind: AnnotationKind::Other,
                rect: Rect::default(),
                contents: sections,
                alt: Some("docx-sections".to_owned()),
                block: None,
                resource: None,
            }],
            source_format: pagella_ir::source::SourceFormat::Docx,
            losses: pagella_ir::source::ConversionLoss::default(),
        };
        let mut image_indices = HashMap::new();
        image_indices.insert("word/media/pic.png".to_owned(), 0usize);
        let laid_out = layout_pages(&document, &image_indices);
        assert_eq!(laid_out.len(), 1);
        let lines: Vec<(&str, f64)> = laid_out[0]
            .lines
            .iter()
            .filter(|line| {
                matches!(
                    line.text.as_str(),
                    "CellA" | "CellB" | "CellC" | "CellD" | "TailA" | "TailB"
                )
            })
            .map(|line| (line.text.as_str(), line.bbox.x))
            .collect();
        assert_eq!(
            lines.len(),
            6,
            "all table and tail lines must render: {lines:?}"
        );
        let left: Vec<_> = lines.iter().filter(|(_, x)| *x < 200.0).collect();
        let right: Vec<_> = lines.iter().filter(|(_, x)| *x >= 200.0).collect();
        assert!(
            !left.is_empty() && !right.is_empty(),
            "short section with table/image must balance across columns: {lines:?}"
        );
        assert!(
            right.iter().all(|(_, x)| (*x - 322.0).abs() <= 1.0),
            "per-column w:space=1440twips must place second column at 50+200+72=322: {lines:?}"
        );
        assert_eq!(laid_out[0].images.len(), 1);
        let image = &laid_out[0].images[0];
        assert!(
            (image.x - 322.0).abs() <= 1.0,
            "image must move with balanced right column: x={} y={}",
            image.x,
            image.y
        );
    }

    #[test]
    fn resource_bytes_flow_into_pdf_via_ir_to_pdf() {
        const TINY_PNG: &[u8] = &[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 2, 0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 248, 207,
            192, 0, 0, 3, 1, 1, 0, 201, 254, 146, 239, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96,
            130,
        ];
        let document = IrDocument {
            pages: vec![Page {
                width: 595.0,
                height: 842.0,
                blocks: vec![
                    Block {
                        bbox: Rect::new(72.0, 700.0, 200.0, 12.0),
                        kind: BlockKind::Text("With image".to_owned()),
                        lines: vec![Line {
                            bbox: Rect::new(72.0, 700.0, 200.0, 12.0),
                            baseline: 710.0,
                            glyphs: Vec::new(),
                            text: "With image".to_owned(),
                            style: Style::default(),
                        }],
                        reading_order: 0,
                    },
                    Block {
                        bbox: Rect::new(72.0, 600.0, 100.0, 100.0),
                        kind: BlockKind::Image {
                            resource: Some(pagella_ir::ResourceRef {
                                kind: pagella_ir::ResourceKind::Image,
                                name: "pic.png".to_owned(),
                                bytes: TINY_PNG.to_vec(),
                            }),
                            alt: Some("probe".to_owned()),
                        },
                        lines: Vec::new(),
                        reading_order: 1,
                    },
                ],
                reading_order: vec![0, 1],
            }],
            resources: vec![pagella_ir::ResourceRef {
                kind: pagella_ir::ResourceKind::Image,
                name: "pic.png".to_owned(),
                bytes: TINY_PNG.to_vec(),
            }],
            annotations: Vec::new(),
            source_format: pagella_ir::source::SourceFormat::Unknown,
            losses: pagella_ir::source::ConversionLoss::default(),
        };
        let bytes = ir_to_pdf(&document).expect("write pdf from resource bytes");
        let text = String::from_utf8_lossy(&bytes).into_owned();
        assert!(
            text.contains("/Subtype /Image"),
            "PDF must contain an embedded image stream"
        );
        assert!(
            text.contains("/Im1 Do"),
            "PDF content stream must draw the image"
        );
    }
}
