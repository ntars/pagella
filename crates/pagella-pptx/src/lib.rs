//! Minimal PresentationML (PPTX) writer for Pagella document IR.
//!
//! One slide is emitted per IR page. Text blocks become text boxes, formula
//! blocks become text boxes with their linear text, and table blocks become an
//! empty table grid sized from `BlockKind::Table`. Images and advanced
//! presentation features are not emitted yet.

#![forbid(unsafe_code)]

use std::collections::{BTreeSet, HashMap};
use std::io::{Cursor, Write};

use pagella_ir::source::LossRecord;
use pagella_ir::{Block, BlockKind, Document as IrDocument, Line, Style, TextAlign};

/// Errors returned while writing a PPTX package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PptxError {
    /// ZIP packaging failed.
    Zip(String),
    /// A package part could not be written or serialized.
    Write(String),
}

impl core::fmt::Display for PptxError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Zip(error) => write!(f, "PPTX zip error: {error}"),
            Self::Write(error) => write!(f, "PPTX write error: {error}"),
        }
    }
}

impl std::error::Error for PptxError {}

const EMU_PER_POINT: f64 = 12_700.0;

fn emu(value: f64) -> i64 {
    if value.is_finite() {
        (value * EMU_PER_POINT).round() as i64
    } else {
        0
    }
}

fn escape_xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn rgb_hex(style: &Style) -> String {
    let channel = |value: f64| -> u8 {
        if value.is_finite() {
            (value.clamp(0.0, 1.0) * 255.0).round() as u8
        } else {
            0
        }
    };
    format!(
        "{:02X}{:02X}{:02X}",
        channel(style.color.red),
        channel(style.color.green),
        channel(style.color.blue)
    )
}

fn text_shape(
    id: usize,
    text: &str,
    bbox: (f64, f64, f64, f64),
    style: &Style,
    align: TextAlign,
) -> String {
    let (x, y, width, height) = bbox;
    let size = if style.font_size.is_finite() && style.font_size > 0.0 {
        style.font_size
    } else {
        12.0
    };
    let alignment = match align {
        TextAlign::Center => "ctr",
        TextAlign::Right => "r",
        _ => "l",
    };
    let mut paragraphs = String::new();
    for line in text.split('\n') {
        paragraphs.push_str(&format!(
            "<a:p><a:pPr algn=\"{alignment}\"/><a:r><a:rPr lang=\"zh-CN\" sz=\"{}\" dirty=\"0\"><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill></a:rPr><a:t>{}</a:t></a:r></a:p>",
            (size * 100.0).round() as i64,
            rgb_hex(style),
            escape_xml(line)
        ));
    }
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"TextBox {id}\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/><a:ln><a:noFill/></a:ln></p:spPr><p:txBody><a:bodyPr wrap=\"square\"/><a:lstStyle/>{paragraphs}</p:txBody></p:sp>",
        emu(x),
        emu(y),
        emu(width.max(1.0)),
        emu(height.max(size * 1.2)),
    )
}

fn picture_shape(id: usize, bbox: (f64, f64, f64, f64), rid: &str, alt: Option<&str>) -> String {
    let (x, y, width, height) = bbox;
    let description = escape_xml(alt.unwrap_or(""));
    format!(
        "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"Picture {id}\" descr=\"{description}\"/><p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr><a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>",
        emu(x),
        emu(y),
        emu(width.max(1.0)),
        emu(height.max(1.0)),
    )
}

fn image_kind(name: &str, data: &[u8]) -> (&'static str, &'static str) {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        ("png", "image/png")
    } else if data.starts_with(&[0xFF, 0xD8]) {
        ("jpeg", "image/jpeg")
    } else if data.starts_with(b"GIF8") {
        ("gif", "image/gif")
    } else if data.starts_with(b"BM") {
        ("bmp", "image/bmp")
    } else {
        let extension = name
            .rsplit('.')
            .next()
            .unwrap_or("bin")
            .to_ascii_lowercase();
        let extension: &'static str = match extension.as_str() {
            "png" => "png",
            "jpg" | "jpeg" => "jpeg",
            "gif" => "gif",
            "bmp" => "bmp",
            _ => "bin",
        };
        (extension, "application/octet-stream")
    }
}

/// Collects cell texts for a table from the consecutive `Text` blocks that
/// follow it, returning `(cells, consumed_blocks)`.
fn table_cell_texts(
    following: &[Block],
    rows: usize,
    columns: usize,
    row_spans: &[usize],
) -> (Vec<Vec<String>>, usize) {
    let mut cells = vec![vec![String::new(); columns]; rows];
    if rows == 0 || columns == 0 {
        return (cells, 0);
    }
    let available: Vec<&str> = following
        .iter()
        .map_while(|block| match &block.kind {
            BlockKind::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    if available.is_empty() {
        return (cells, 0);
    }
    let tab_rows = if available.len() >= rows
        && rows > 0
        && available[..rows]
            .iter()
            .all(|text| text.split('\t').count() == columns)
    {
        Some(rows)
    } else if available.len() <= rows
        && available
            .iter()
            .all(|text| text.split('\t').count() == columns)
        && (available.len() == rows || available.iter().all(|text| text.contains('\t')))
    {
        Some(available.len())
    } else {
        None
    };
    if let Some(count) = tab_rows {
        let start = rows - count;
        for (offset, text) in available[..count].iter().enumerate() {
            for (column, field) in text.split('\t').enumerate().take(columns) {
                cells[start + offset][column] = field.to_owned();
            }
        }
        return (cells, count);
    }
    let mut consumed = 0usize;
    let mut cell_index = 0usize;
    'outer: for row_cells in &mut cells {
        for cell in row_cells.iter_mut().take(columns) {
            let continuation = row_spans.get(cell_index).copied().unwrap_or(1) == 0;
            cell_index += 1;
            if continuation {
                continue;
            }
            if consumed >= available.len() {
                break 'outer;
            }
            *cell = available[consumed].to_owned();
            consumed += 1;
        }
    }
    (cells, consumed)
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
    font_family: Option<String>,
    highlight: Option<[u8; 3]>,
    shading: Option<[u8; 3]>,
}

type RichRunRow = Option<HashMap<usize, Vec<CellRun>>>;

fn parse_color_value(value: &serde_json::Value) -> Option<[u8; 3]> {
    let array = value.as_array()?;
    Some([
        u8::try_from(array.first()?.as_u64()?).ok()?,
        u8::try_from(array.get(1)?.as_u64()?).ok()?,
        u8::try_from(array.get(2)?.as_u64()?).ok()?,
    ])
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
    style
}

fn parse_row_height(value: &serde_json::Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
        .filter(|height| height.is_finite() && *height > 0.0)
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
                        font_family: object
                            .get("font_family")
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

fn cell_paragraphs(text: &str) -> String {
    if text.is_empty() {
        return "<a:p/>".to_owned();
    }
    let mut paragraphs = String::new();
    for line in text.split('\n') {
        paragraphs.push_str(&format!(
            "<a:p><a:r><a:t>{}</a:t></a:r></a:p>",
            escape_xml(line)
        ));
    }
    paragraphs
}

fn cell_paragraphs_styled(
    text: &str,
    style: Option<&CellStyle>,
    runs: Option<&[CellRun]>,
) -> String {
    if let Some(runs) = runs
        && !runs.is_empty()
    {
        let align = match style.and_then(|style| style.align.as_deref()) {
            Some("center") => " algn=\"ctr\"",
            Some("right") => " algn=\"r\"",
            _ => "",
        };
        let mut paragraph = format!("<a:p><a:pPr{align}/>");
        for run in runs {
            if run.text.is_empty() {
                continue;
            }
            let bold = run.bold || style.is_some_and(|style| style.bold);
            let italic = run.italic || style.is_some_and(|style| style.italic);
            let mut rpr_attrs = String::new();
            if bold {
                rpr_attrs.push_str(" b=\"1\"");
            }
            if italic {
                rpr_attrs.push_str(" i=\"1\"");
            }
            if run.underline {
                rpr_attrs.push_str(" u=\"sng\"");
            }
            if run.strike {
                rpr_attrs.push_str(" strike=\"sngStrike\"");
            }
            match run.vert_align.as_deref() {
                Some("superscript") => rpr_attrs.push_str(" baseline=\"30000\""),
                Some("subscript") => rpr_attrs.push_str(" baseline=\"-25000\""),
                _ => {}
            }
            if let Some(size) = run
                .font_size
                .or_else(|| style.and_then(|style| style.font_size))
                .filter(|size| size.is_finite() && *size > 0.0)
            {
                rpr_attrs.push_str(&format!(" sz=\"{}\"", (size * 100.0).round() as i64));
            }
            let fill = run
                .color
                .or_else(|| style.and_then(|style| style.color))
                .map(|[red, green, blue]| {
                    format!(
                        "<a:solidFill><a:srgbClr val=\"{red:02X}{green:02X}{blue:02X}\"/></a:solidFill>"
                    )
                })
                .unwrap_or_default();
            let highlight = run
                .highlight
                .or(run.shading)
                .map(|[red, green, blue]| {
                    format!(
                        "<a:highlight><a:srgbClr val=\"{red:02X}{green:02X}{blue:02X}\"/></a:highlight>"
                    )
                })
                .unwrap_or_default();
            let latin = run
                .font_family
                .as_deref()
                .map(|family| format!("<a:latin typeface=\"{}\"/>", escape_xml(family)))
                .unwrap_or_default();
            paragraph.push_str(&format!(
                "<a:r><a:rPr lang=\"zh-CN\"{rpr_attrs} dirty=\"0\">{fill}{highlight}{latin}</a:rPr><a:t>{}</a:t></a:r>",
                escape_xml(&run.text)
            ));
        }
        paragraph.push_str("</a:p>");
        return paragraph;
    }
    let Some(style) = style else {
        return cell_paragraphs(text);
    };
    if text.is_empty() {
        return "<a:p/>".to_owned();
    }
    let mut rpr_attrs = String::new();
    if style.bold {
        rpr_attrs.push_str(" b=\"1\"");
    }
    if style.italic {
        rpr_attrs.push_str(" i=\"1\"");
    }
    if let Some(size) = style.font_size
        && size.is_finite()
        && size > 0.0
    {
        rpr_attrs.push_str(&format!(" sz=\"{}\"", (size * 100.0).round() as i64));
    }
    let fill = style
        .color
        .map(|[red, green, blue]| {
            format!(
                "<a:solidFill><a:srgbClr val=\"{red:02X}{green:02X}{blue:02X}\"/></a:solidFill>"
            )
        })
        .unwrap_or_default();
    let align = match style.align.as_deref() {
        Some("center") => " algn=\"ctr\"",
        Some("right") => " algn=\"r\"",
        _ => "",
    };
    let mut paragraphs = String::new();
    for line in text.split('\n') {
        paragraphs.push_str(&format!(
            "<a:p><a:pPr{align}/><a:r><a:rPr lang=\"zh-CN\"{rpr_attrs} dirty=\"0\">{fill}</a:rPr><a:t>{}</a:t></a:r></a:p>",
            escape_xml(line)
        ));
    }
    paragraphs
}

#[expect(clippy::too_many_arguments)]
fn table_frame(
    id: usize,
    rows: usize,
    columns: usize,
    bbox: (f64, f64, f64, f64),
    row_spans: &[usize],
    cells: &[Vec<String>],
    cell_styles: Option<&XlsxCellStyles>,
    rich_rows: Option<&[RichRunRow]>,
) -> String {
    let (x, y, width, height) = bbox;
    if rows == 0 || columns == 0 {
        return String::new();
    }
    let cell_width = emu(width / columns as f64);
    let cell_height = emu(height / rows as f64);
    let style_rows = cell_styles.map(|styles| styles.rows.as_slice());
    let row_heights = cell_styles.map(|styles| &styles.row_heights);
    let total = rows * columns;
    let mut grid_spans = vec![1usize; total];
    let mut row_spans_v = vec![1usize; total];
    let mut hmerges = vec![false; total];
    let mut vmerges = vec![false; total];
    for (r0, c0, r1, c1) in pagella_ir::decode_table_merges(rows, columns, row_spans) {
        grid_spans[r0 * columns + c0] = c1 - c0 + 1;
        row_spans_v[r0 * columns + c0] = r1 - r0 + 1;
        for r in r0..=r1 {
            for c in c0..=c1 {
                let index = r * columns + c;
                if r == r0 && c == c0 {
                    continue;
                }
                if c > c0 {
                    hmerges[index] = true;
                }
                if r > r0 {
                    vmerges[index] = true;
                }
            }
        }
    }
    let mut grid = String::new();
    for row in 0..rows {
        let row_height = row_heights
            .and_then(|heights| heights.get(&row).copied())
            .map(emu)
            .unwrap_or(cell_height);
        grid.push_str("<a:tr h=\"");
        grid.push_str(&row_height.to_string());
        grid.push_str("\">");
        for column in 0..columns {
            let index = row * columns + column;
            let mut attrs = String::new();
            if grid_spans[index] > 1 {
                attrs.push_str(&format!(" gridSpan=\"{}\"", grid_spans[index]));
            }
            if row_spans_v[index] > 1 {
                attrs.push_str(&format!(" rowSpan=\"{}\"", row_spans_v[index]));
            }
            if hmerges[index] {
                attrs.push_str(" hMerge=\"1\"");
            }
            if vmerges[index] {
                attrs.push_str(" vMerge=\"1\"");
            }
            let style = style_rows
                .and_then(|style_rows| style_rows.get(row))
                .and_then(|entry| entry.as_ref())
                .and_then(|cells_style| cells_style.get(&column));
            let runs = rich_rows
                .and_then(|rows| rows.get(row))
                .and_then(|entry| entry.as_ref())
                .and_then(|cells_runs| cells_runs.get(&column))
                .map(Vec::as_slice);
            let text = if hmerges[index] || vmerges[index] {
                ""
            } else {
                cells
                    .get(row)
                    .and_then(|row_cells| row_cells.get(column))
                    .map_or("", String::as_str)
            };
            let mut tcpr_content = String::new();
            if let Some(sides) = style.and_then(|style| style.border_sides.as_ref()) {
                for (side, color) in [
                    ("lnL", sides.left),
                    ("lnR", sides.right),
                    ("lnT", sides.top),
                    ("lnB", sides.bottom),
                ] {
                    if let Some([red, green, blue]) = color {
                        tcpr_content.push_str(&format!(
                            "<a:{side}><a:solidFill><a:srgbClr val=\"{red:02X}{green:02X}{blue:02X}\"/></a:solidFill></a:{side}>"
                        ));
                    }
                }
            } else if let Some([red, green, blue]) = style.and_then(|style| style.border) {
                for side in ["lnL", "lnR", "lnT", "lnB"] {
                    tcpr_content.push_str(&format!(
                        "<a:{side}><a:solidFill><a:srgbClr val=\"{red:02X}{green:02X}{blue:02X}\"/></a:solidFill></a:{side}>"
                    ));
                }
            }
            if let Some([red, green, blue]) = style.and_then(|style| style.fill) {
                tcpr_content.push_str(&format!(
                    "<a:solidFill><a:srgbClr val=\"{red:02X}{green:02X}{blue:02X}\"/></a:solidFill>"
                ));
            }
            let tcpr = if tcpr_content.is_empty() {
                format!("<a:tcPr w=\"{cell_width}\"/>")
            } else {
                format!("<a:tcPr w=\"{cell_width}\">{tcpr_content}</a:tcPr>")
            };
            let anchor = match style.and_then(|style| style.vertical.as_deref()) {
                Some("middle") => " anchor=\"ctr\"",
                Some("bottom") => " anchor=\"b\"",
                _ => "",
            };
            grid.push_str(&format!(
                "<a:tc{attrs}><a:txBody><a:bodyPr{anchor}/><a:lstStyle/>{}</a:txBody>{tcpr}</a:tc>",
                cell_paragraphs_styled(text, style, runs)
            ));
        }
        grid.push_str("</a:tr>");
    }
    format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"Table {id}\"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></p:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr firstRow=\"1\" bandRow=\"1\"/><a:tblGrid>{}</a:tblGrid>{grid}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>",
        emu(x),
        emu(y),
        emu(width.max(1.0)),
        emu(height.max(1.0)),
        (0..columns)
            .map(|_| format!("<a:gridCol w=\"{cell_width}\"/>"))
            .collect::<String>()
    )
}

fn line_style(lines: &[Line], fallback: &Style) -> Style {
    lines
        .first()
        .map_or_else(|| fallback.clone(), |line| line.style.clone())
}

#[allow(clippy::too_many_arguments)]
fn slide_xml(
    document: &IrDocument,
    output_page: &pagella_ir::DocxOutputPage,
    image_rids: &HashMap<String, String>,
    page_number: usize,
    total_pages: usize,
    output_index: usize,
    cell_styles: &HashMap<(usize, u32), XlsxCellStyles>,
    rich_text: &HashMap<(usize, u32), Vec<RichRunRow>>,
    running: &pagella_ir::DocxRunningAux,
) -> String {
    let mut shapes = String::new();
    let mut next_id = 2usize;
    for source_index in &output_page.sources {
        let page = &document.pages[*source_index];
        let blocks = &page.blocks;
        let mut index = 0usize;
        while index < blocks.len() {
            if running.skip_blocks.contains(&(*source_index, index as u32)) {
                index += 1;
                continue;
            }
            let block = &blocks[index];
            let bbox = (
                block.bbox.x,
                block.bbox.y,
                block.bbox.width,
                block.bbox.height,
            );
            match &block.kind {
                BlockKind::Text(text) => {
                    let style = line_style(&block.lines, &Style::default());
                    let align = style.text_align;
                    let content = if block.lines.is_empty() {
                        text.clone()
                    } else {
                        block
                            .lines
                            .iter()
                            .map(|line| line.text.as_str())
                            .collect::<Vec<_>>()
                            .join("\n")
                    };
                    let content = pagella_ir::render_text_placeholders_for_page_with_aux(
                        &content,
                        page_number,
                        total_pages,
                        running,
                        output_index,
                    );
                    shapes.push_str(&text_shape(next_id, &content, bbox, &style, align));
                    next_id += 1;
                    index += 1;
                }
                BlockKind::Formula(node) => {
                    let style = line_style(&block.lines, &Style::default());
                    shapes.push_str(&text_shape(
                        next_id,
                        &node.text,
                        bbox,
                        &style,
                        style.text_align,
                    ));
                    next_id += 1;
                    index += 1;
                }
                BlockKind::Table {
                    rows,
                    columns,
                    row_spans,
                    ..
                } => {
                    let (cells, consumed) =
                        table_cell_texts(&blocks[index + 1..], *rows, *columns, row_spans);
                    let styles = cell_styles.get(&(*source_index, index as u32));
                    let rich = rich_text
                        .get(&(*source_index, index as u32))
                        .map(Vec::as_slice);
                    let frame = table_frame(
                        next_id, *rows, *columns, bbox, row_spans, &cells, styles, rich,
                    );
                    if !frame.is_empty() {
                        shapes.push_str(&frame);
                        next_id += 1;
                    }
                    index += 1 + consumed;
                }
                BlockKind::Image { resource, alt } => {
                    if let Some(resource) = resource
                        && let Some(rid) = image_rids.get(&resource.name)
                    {
                        shapes.push_str(&picture_shape(next_id, bbox, rid, alt.as_deref()));
                        next_id += 1;
                    }
                    index += 1;
                }
                BlockKind::Unknown => {
                    index += 1;
                }
            }
        }
    }
    for (text, top) in [
        (
            running
                .headers
                .get(output_index)
                .map(String::as_str)
                .unwrap_or(""),
            true,
        ),
        (
            running
                .footers
                .get(output_index)
                .map(String::as_str)
                .unwrap_or(""),
            false,
        ),
    ] {
        if text.trim().is_empty() {
            continue;
        }
        let content = pagella_ir::render_text_placeholders_for_page(text, page_number, total_pages);
        let style = Style {
            font_size: 10.0,
            ..Style::default()
        };
        let y = if top {
            16.0
        } else {
            (output_page.height - 32.0).max(0.0)
        };
        let bbox = (36.0, y, (output_page.width - 72.0).max(40.0), 16.0);
        shapes.push_str(&text_shape(
            next_id,
            &content,
            bbox,
            &style,
            style.text_align,
        ));
        next_id += 1;
    }
    if let Some(notes) = running.notes.get(output_index) {
        let mut y = (output_page.height - 52.0).max(0.0);
        for note in notes {
            let content =
                pagella_ir::render_text_placeholders_for_page(note, page_number, total_pages);
            if content.trim().is_empty() {
                continue;
            }
            let style = Style {
                font_size: 9.0,
                ..Style::default()
            };
            let bbox = (36.0, y, (output_page.width - 72.0).max(40.0), 14.0);
            shapes.push_str(&text_shape(
                next_id,
                &content,
                bbox,
                &style,
                style.text_align,
            ));
            next_id += 1;
            y = (y - 12.0).max(0.0);
        }
    }
    let width = emu(output_page.width.max(1.0));
    let height = emu(output_page.height.max(1.0));
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><p:sld xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{width}\" cy=\"{height}\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"{width}\" cy=\"{height}\"/></a:xfrm></p:grpSpPr>{shapes}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"
    )
}

const CONTENT_TYPES_HEADER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/><Override PartName=\"/ppt/slideMasters/slideMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml\"/><Override PartName=\"/ppt/slideLayouts/slideLayout1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml\"/><Override PartName=\"/ppt/theme/theme1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>";
const ROOT_RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"ppt/presentation.xml\"/></Relationships>";
const SLIDE_MASTER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><p:sldMaster xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld><p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/><p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"rId1\"/></p:sldLayoutIdLst></p:sldMaster>";
const SLIDE_MASTER_RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme\" Target=\"../theme/theme1.xml\"/></Relationships>";
const SLIDE_LAYOUT: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><p:sldLayout xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" type=\"blank\"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>";
const SLIDE_LAYOUT_RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster\" Target=\"../slideMasters/slideMaster1.xml\"/></Relationships>";
const THEME: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"Pagella\"><a:themeElements><a:clrScheme name=\"Pagella\"><a:dk1><a:srgbClr val=\"000000\"/></a:dk1><a:lt1><a:srgbClr val=\"FFFFFF\"/></a:lt1><a:dk2><a:srgbClr val=\"1F497D\"/></a:dk2><a:lt2><a:srgbClr val=\"EEECE1\"/></a:lt2><a:accent1><a:srgbClr val=\"4F81BD\"/></a:accent1><a:accent2><a:srgbClr val=\"C0504D\"/></a:accent2><a:accent3><a:srgbClr val=\"9BBB59\"/></a:accent3><a:accent4><a:srgbClr val=\"8064A2\"/></a:accent4><a:accent5><a:srgbClr val=\"4BACC6\"/></a:accent5><a:accent6><a:srgbClr val=\"F79646\"/></a:accent6><a:hlink><a:srgbClr val=\"0000FF\"/></a:hlink><a:folHlink><a:srgbClr val=\"800080\"/></a:folHlink></a:clrScheme><a:fontScheme name=\"Pagella\"><a:majorFont><a:latin typeface=\"Arial\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:majorFont><a:minorFont><a:latin typeface=\"Arial\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:minorFont></a:fontScheme><a:fmtScheme name=\"Pagella\"><a:fillStyleLst><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w=\"9525\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>";

/// Writes an IR document as a minimal PPTX presentation.
pub fn ir_to_pptx(document: &IrDocument) -> Result<Vec<u8>, PptxError> {
    ir_to_pptx_with_images(document, &HashMap::new()).map(|(bytes, _losses)| bytes)
}

/// Writes an IR document as a PPTX presentation and embeds image resources.
///
/// Image bytes resolve from two sources: `document.resources` entries of kind
/// `Image` with non-empty bytes, plus the explicit `images` map, where the
/// explicit map takes precedence when both name the same resource. Resources
/// that resolve to no bytes are reported as conversion losses.
pub fn ir_to_pptx_with_images(
    document: &IrDocument,
    images: &HashMap<String, Vec<u8>>,
) -> Result<(Vec<u8>, Vec<LossRecord>), PptxError> {
    let mut losses = Vec::new();
    let mut resource_media: HashMap<String, (usize, String, String)> = HashMap::new();
    let mut media: Vec<(String, Vec<u8>)> = Vec::new();
    let mut known_images: HashMap<String, Vec<u8>> = document
        .resources
        .iter()
        .filter(|resource| resource.kind == pagella_ir::ResourceKind::Image)
        .filter(|resource| !resource.name.is_empty())
        .map(|resource| (resource.name.clone(), resource.bytes.clone()))
        .collect();
    known_images.extend(
        images
            .iter()
            .map(|(name, bytes)| (name.clone(), bytes.clone())),
    );
    let mut extensions: BTreeSet<(&'static str, &'static str)> = BTreeSet::new();
    let mut next_image = 1usize;
    for page in &document.pages {
        for block in &page.blocks {
            if let BlockKind::Image { resource, .. } = &block.kind {
                let Some(resource) = resource else {
                    losses.push(LossRecord {
                        kind: "image_missing".to_owned(),
                        path: None,
                        message: "image block has no resource reference".to_owned(),
                    });
                    continue;
                };
                if resource_media.contains_key(&resource.name) {
                    continue;
                }
                let Some(data) = known_images.get(&resource.name) else {
                    losses.push(LossRecord {
                        kind: "image_missing".to_owned(),
                        path: Some(format!("image:{}", resource.name)),
                        message: format!(
                            "image resource `{}` not provided; image omitted",
                            resource.name
                        ),
                    });
                    continue;
                };
                let (extension, content_type) = image_kind(&resource.name, data);
                let part = format!("ppt/media/image{next_image}.{extension}");
                let relative = format!("../media/image{next_image}.{extension}");
                resource_media.insert(resource.name.clone(), (next_image, part.clone(), relative));
                media.push((part, data.clone()));
                extensions.insert((extension, content_type));
                next_image += 1;
            }
        }
    }
    let running = pagella_ir::docx_running_aux(document);
    let output_pages = pagella_ir::docx_output_pages(document);
    let slides = output_pages.len().max(1);
    let mut content_types = String::from(CONTENT_TYPES_HEADER);
    for index in 1..=slides {
        content_types.push_str(&format!(
            "<Override PartName=\"/ppt/slides/slide{index}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>"
        ));
    }
    for (extension, content_type) in &extensions {
        content_types.push_str(&format!(
            "<Default Extension=\"{extension}\" ContentType=\"{content_type}\"/>"
        ));
    }
    content_types.push_str("</Types>");

    let (width, height) = output_pages
        .first()
        .map_or((595.0, 842.0), |page| (page.width, page.height));
    let mut presentation = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><p:presentation xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst><p:sldIdLst>",
    );
    for index in 1..=slides {
        presentation.push_str(&format!(
            "<p:sldId id=\"{}\" r:id=\"rId{}\"/>",
            255 + index,
            index + 1
        ));
    }
    presentation.push_str(&format!(
        "</p:sldIdLst><p:sldSz cx=\"{}\" cy=\"{}\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/></p:presentation>",
        emu(width),
        emu(height)
    ));

    let mut presentation_rels = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster\" Target=\"slideMasters/slideMaster1.xml\"/>",
    );
    for index in 1..=slides {
        presentation_rels.push_str(&format!(
            "<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" Target=\"slides/slide{index}.xml\"/>",
            index + 1
        ));
    }
    presentation_rels.push_str("</Relationships>");

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let mut write_part = |name: &str, data: &[u8]| -> Result<(), PptxError> {
            zip.start_file(name, options)
                .map_err(|error| PptxError::Zip(error.to_string()))?;
            zip.write_all(data)
                .map_err(|error| PptxError::Write(error.to_string()))
        };
        write_part("[Content_Types].xml", content_types.as_bytes())?;
        write_part("_rels/.rels", ROOT_RELS.as_bytes())?;
        write_part("ppt/presentation.xml", presentation.as_bytes())?;
        write_part(
            "ppt/_rels/presentation.xml.rels",
            presentation_rels.as_bytes(),
        )?;
        write_part("ppt/slideMasters/slideMaster1.xml", SLIDE_MASTER.as_bytes())?;
        write_part(
            "ppt/slideMasters/_rels/slideMaster1.xml.rels",
            SLIDE_MASTER_RELS.as_bytes(),
        )?;
        write_part("ppt/slideLayouts/slideLayout1.xml", SLIDE_LAYOUT.as_bytes())?;
        write_part(
            "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
            SLIDE_LAYOUT_RELS.as_bytes(),
        )?;
        write_part("ppt/theme/theme1.xml", THEME.as_bytes())?;
        let cell_styles = xlsx_cell_styles(document);
        let rich_text = xlsx_rich_text(document);
        for (index, output_page) in output_pages.iter().enumerate() {
            let number = index + 1;
            let mut slide_rids: HashMap<String, String> = HashMap::new();
            let mut slide_rels: Vec<(String, String)> = Vec::new();
            for source_index in &output_page.sources {
                let page = &document.pages[*source_index];
                for block in &page.blocks {
                    if let BlockKind::Image {
                        resource: Some(resource),
                        ..
                    } = &block.kind
                        && let Some((image_index, _, relative)) = resource_media.get(&resource.name)
                    {
                        let rid = format!("rIdImg{image_index}");
                        slide_rids.insert(resource.name.clone(), rid.clone());
                        if !slide_rels.iter().any(|(existing, _)| existing == &rid) {
                            slide_rels.push((rid, relative.clone()));
                        }
                    }
                }
            }
            write_part(
                &format!("ppt/slides/slide{number}.xml"),
                slide_xml(
                    document,
                    output_page,
                    &slide_rids,
                    number,
                    output_pages.len().max(1),
                    index,
                    &cell_styles,
                    &rich_text,
                    &running,
                )
                .as_bytes(),
            )?;
            let mut rels = String::from(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/>",
            );
            for (rid, target) in &slide_rels {
                rels.push_str(&format!(
                    "<Relationship Id=\"{rid}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"{target}\"/>"
                ));
            }
            rels.push_str("</Relationships>");
            write_part(
                &format!("ppt/slides/_rels/slide{number}.xml.rels"),
                rels.as_bytes(),
            )?;
        }
        for (part, data) in &media {
            write_part(part, data)?;
        }
        zip.finish()
            .map_err(|error| PptxError::Zip(error.to_string()))?;
    }
    Ok((cursor.into_inner(), losses))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pagella_ir::{Block, Color, Document as IrDocument, Page, Rect, Style};

    fn document() -> IrDocument {
        IrDocument {
            pages: vec![Page {
                width: 595.0,
                height: 842.0,
                blocks: vec![
                    Block {
                        bbox: Rect::new(72.0, 72.0, 200.0, 24.0),
                        kind: BlockKind::Text("你好 PPTX <x>".to_owned()),
                        lines: Vec::new(),
                        reading_order: 0,
                    },
                    Block {
                        bbox: Rect::new(72.0, 120.0, 300.0, 60.0),
                        kind: BlockKind::Table {
                            rows: 2,
                            columns: 2,
                            row_spans: Vec::new(),
                            column_widths: Vec::new(),
                        },
                        lines: Vec::new(),
                        reading_order: 1,
                    },
                ],
                reading_order: vec![0, 1],
            }],
            resources: Vec::new(),
            annotations: Vec::new(),
            source_format: pagella_ir::source::SourceFormat::Unknown,
            losses: pagella_ir::source::ConversionLoss::default(),
        }
    }

    #[test]
    fn writes_minimal_pptx_package() {
        let bytes = ir_to_pptx(&document()).expect("write pptx");
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("open zip");
        for name in [
            "[Content_Types].xml",
            "_rels/.rels",
            "ppt/presentation.xml",
            "ppt/_rels/presentation.xml.rels",
            "ppt/slides/slide1.xml",
            "ppt/slides/_rels/slide1.xml.rels",
            "ppt/slideMasters/slideMaster1.xml",
            "ppt/slideLayouts/slideLayout1.xml",
            "ppt/theme/theme1.xml",
        ] {
            assert!(archive.by_name(name).is_ok(), "missing {name}");
        }
        let mut slide = String::new();
        {
            use std::io::Read;
            archive
                .by_name("ppt/slides/slide1.xml")
                .expect("slide")
                .read_to_string(&mut slide)
                .expect("read slide");
        }
        assert!(slide.contains("你好 PPTX &lt;x&gt;"));
        assert!(slide.contains("<a:tbl>"));
    }

    #[test]
    fn styles_and_alignment_reach_runs() {
        let style = Style {
            font_size: 20.0,
            color: Color {
                red: 1.0,
                green: 0.0,
                blue: 0.0,
            },
            text_align: TextAlign::Center,
            ..Style::default()
        };
        let mut doc = document();
        doc.pages[0].blocks[0].kind = BlockKind::Text("Styled".to_owned());
        doc.pages[0].blocks[0].lines = vec![pagella_ir::Line {
            bbox: Rect::new(72.0, 72.0, 200.0, 24.0),
            baseline: 90.0,
            glyphs: Vec::new(),
            text: "Styled".to_owned(),
            style,
        }];
        let bytes = ir_to_pptx(&doc).expect("pptx");
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
        let mut slide = String::new();
        {
            use std::io::Read;
            archive
                .by_name("ppt/slides/slide1.xml")
                .expect("slide")
                .read_to_string(&mut slide)
                .expect("read");
        }
        assert!(slide.contains("algn=\"ctr\""));
        assert!(slide.contains("sz=\"2000\""));
        assert!(slide.contains("val=\"FF0000\""));
    }
    fn table_only_document(following: Vec<&str>, row_spans: Vec<usize>) -> IrDocument {
        use pagella_ir::{BlockKind, Rect};
        let mut blocks = vec![Block {
            bbox: Rect::new(72.0, 120.0, 300.0, 60.0),
            kind: BlockKind::Table {
                rows: 2,
                columns: 2,
                row_spans,
                column_widths: vec![100.0, 200.0],
            },
            lines: Vec::new(),
            reading_order: 0,
        }];
        for (index, text) in following.into_iter().enumerate() {
            blocks.push(Block {
                bbox: Rect::new(72.0, 200.0 + index as f64 * 20.0, 200.0, 18.0),
                kind: BlockKind::Text(text.to_owned()),
                lines: Vec::new(),
                reading_order: index as u32 + 1,
            });
        }
        IrDocument {
            pages: vec![Page {
                width: 595.0,
                height: 842.0,
                blocks,
                reading_order: Vec::new(),
            }],
            resources: Vec::new(),
            annotations: Vec::new(),
            source_format: pagella_ir::source::SourceFormat::Unknown,
            losses: pagella_ir::source::ConversionLoss::default(),
        }
    }

    fn slide1_xml_for(document: &IrDocument) -> String {
        let bytes = ir_to_pptx(document).expect("write pptx");
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("open pptx zip");
        use std::io::Read;
        let mut slide = String::new();
        archive
            .by_name("ppt/slides/slide1.xml")
            .expect("slide1")
            .read_to_string(&mut slide)
            .expect("read slide");
        slide
    }

    #[test]
    fn table_cells_are_filled_from_following_text_blocks() {
        let doc = table_only_document(vec!["\u{7532}", "\u{4E59}", "\u{4E19}"], vec![1, 1, 0, 1]);
        let slide = slide1_xml_for(&doc);
        assert!(!slide.contains("R0C0"), "placeholder leaked: {slide}");
        let table_xml = slide
            .split_once("<a:tbl>")
            .and_then(|(_, rest)| rest.split_once("</a:tbl>"))
            .map(|(table, _)| table)
            .expect("table element");
        for token in ["\u{7532}", "\u{4E59}", "\u{4E19}"] {
            assert!(
                table_xml.contains(&format!("<a:t>{token}</a:t>")),
                "cell text {token} missing from <a:tbl>: {table_xml}"
            );
            assert_eq!(
                slide.matches(token).count(),
                1,
                "cell text {token} duplicated as separate text box: {slide}"
            );
        }
        let outside = &slide[..slide.find("<a:tbl>").expect("tbl start")];
        assert!(!outside.contains("\u{7532}"), "text box leaked: {outside}");
    }

    #[test]
    fn table_cells_support_tab_rows_and_empty_fallback() {
        let doc = table_only_document(vec!["A1\tB1", "A2\tB2"], Vec::new());
        let slide = slide1_xml_for(&doc);
        assert!(!slide.contains("\t"), "tab row text must be split: {slide}");
        for token in ["A1", "B1", "A2", "B2"] {
            assert!(
                slide.contains(&format!("<a:t>{token}</a:t>")),
                "cell text {token} missing: {slide}"
            );
            assert_eq!(
                slide.matches(token).count(),
                1,
                "text {token} duplicated: {slide}"
            );
        }
        let empty = table_only_document(vec![], Vec::new());
        let slide = slide1_xml_for(&empty);
        assert!(!slide.contains("R0C0"), "placeholder leaked: {slide}");
        assert!(slide.contains("<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p/></a:txBody>"));
    }

    #[test]
    fn renders_xlsx_cell_styles_in_table() {
        let style_json = r#"{"rows":[{"0":{"bold":true,"italic":true,"color":[255,0,0],"fill":[255,255,0],"border":[0,0,0],"align":"center"},"1":{"color":[68,114,196]}}]}"#;
        let mut doc = table_only_document(vec!["Styled\tTheme"], vec![1, 1]);
        doc.pages[0].blocks[0].kind = BlockKind::Table {
            rows: 1,
            columns: 2,
            row_spans: vec![1, 1],
            column_widths: vec![100.0, 200.0],
        };
        doc.annotations.push(pagella_ir::Annotation {
            page: 0,
            kind: pagella_ir::AnnotationKind::Other,
            rect: Rect::default(),
            contents: style_json.to_owned(),
            alt: Some("xlsx-cell-styles:Styled".to_owned()),
            block: Some(0),
            resource: None,
        });
        let slide = slide1_xml_for(&doc);
        for needle in [
            "b=\"1\"",
            "i=\"1\"",
            "val=\"FF0000\"",
            "val=\"FFFF00\"",
            "val=\"4472C4\"",
            "algn=\"ctr\"",
            "<a:t>Styled</a:t>",
            "<a:t>Theme</a:t>",
        ] {
            assert!(slide.contains(needle), "missing {needle}: {slide}");
        }
    }
    #[test]
    fn round_trip_preserves_shape_bbox() {
        let mut doc = document();
        doc.pages[0].blocks[0].bbox = Rect::new(72.0, 120.0, 200.0, 24.0);
        doc.pages[0].blocks[0].lines = Vec::new();
        let bytes = ir_to_pptx(&doc).expect("write pptx");
        let back = crate::pptx_to_ir(&bytes).expect("read pptx");
        let block = back.pages[0]
            .blocks
            .iter()
            .find(|block| matches!(&block.kind, BlockKind::Text(text) if text == "你好 PPTX <x>"))
            .expect("text shape survives round trip");
        assert!(
            (block.bbox.x - 72.0).abs() <= 1.0
                && (block.bbox.y - 120.0).abs() <= 1.0
                && (block.bbox.width - 200.0).abs() <= 1.0
                && (block.bbox.height - 24.0).abs() <= 1.0,
            "bbox lost: {:?}",
            block.bbox
        );
    }
    #[test]
    fn embeds_image_and_reports_missing_resource_losses() {
        const TINY_PNG: &[u8] = &[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 2, 0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 248, 207,
            192, 0, 0, 3, 1, 1, 0, 201, 254, 146, 239, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96,
            130,
        ];
        let mut doc = document();
        doc.pages[0].blocks.push(Block {
            bbox: Rect::new(72.0, 200.0, 120.0, 80.0),
            kind: BlockKind::Image {
                resource: Some(pagella_ir::ResourceRef {
                    kind: pagella_ir::ResourceKind::Image,
                    name: "word/media/pic.png".to_owned(),
                    bytes: Vec::new(),
                }),
                alt: Some("Tiny".to_owned()),
            },
            lines: Vec::new(),
            reading_order: 2,
        });
        let mut images = HashMap::new();
        images.insert("word/media/pic.png".to_owned(), TINY_PNG.to_vec());
        let (bytes, losses) = ir_to_pptx_with_images(&doc, &images).expect("write pptx");
        assert!(losses.is_empty(), "unexpected losses: {losses:?}");
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("open pptx");
        assert!(archive.by_name("ppt/media/image1.png").is_ok());
        use std::io::Read;
        let mut slide = String::new();
        archive
            .by_name("ppt/slides/slide1.xml")
            .expect("slide1")
            .read_to_string(&mut slide)
            .expect("read slide");
        assert!(slide.contains("<p:pic>"), "{slide}");
        assert!(slide.contains("r:embed=\"rIdImg1\""), "{slide}");
        let mut rels = String::new();
        archive
            .by_name("ppt/slides/_rels/slide1.xml.rels")
            .expect("slide rels")
            .read_to_string(&mut rels)
            .expect("read rels");
        assert!(rels.contains("Target=\"../media/image1.png\""), "{rels}");
        let (_, losses) = ir_to_pptx_with_images(&doc, &HashMap::new()).expect("write missing");
        assert!(
            losses
                .iter()
                .any(|loss| loss.kind == "image_missing" && loss.path.is_some()),
            "missing image should record a loss: {losses:?}"
        );
    }
    #[test]
    fn embeds_image_resource_bytes_from_document_resources() {
        use std::io::Read as _;
        const TINY_PNG: &[u8] = &[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 2, 0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 248, 207,
            192, 0, 0, 3, 1, 1, 0, 201, 254, 146, 239, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96,
            130,
        ];
        let mut doc = document();
        let resource = pagella_ir::ResourceRef::intern(
            &mut doc.resources,
            pagella_ir::ResourceKind::Image,
            "word/media/pic1.png",
            TINY_PNG.to_vec(),
        );
        doc.pages[0].blocks.push(Block {
            bbox: Rect::new(72.0, 200.0, 120.0, 80.0),
            kind: BlockKind::Image {
                resource: Some(resource.clone()),
                alt: None,
            },
            lines: Vec::new(),
            reading_order: 2,
        });
        let (bytes, losses) = ir_to_pptx_with_images(&doc, &HashMap::new()).expect("write pptx");
        assert!(
            losses.iter().all(|loss| loss.kind != "image_missing"),
            "document resources should supply image bytes, got {losses:?}"
        );
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes.clone())).expect("open pptx");
        let mut media = Vec::new();
        archive
            .by_name("ppt/media/image1.png")
            .expect("media part present")
            .read_to_end(&mut media)
            .expect("read media");
        assert_eq!(media, TINY_PNG);
        let mut rels = String::new();
        archive
            .by_name("ppt/slides/_rels/slide1.xml.rels")
            .expect("slide rels")
            .read_to_string(&mut rels)
            .expect("read rels");
        assert!(rels.contains("Target=\"../media/image1.png\""), "{rels}");
        let back = crate::pptx_to_ir(&bytes).expect("read pptx");
        let image = back.pages[0]
            .blocks
            .iter()
            .find(|block| matches!(&block.kind, BlockKind::Image { .. }))
            .expect("image block reads back");
        let BlockKind::Image { resource, .. } = &image.kind else {
            unreachable!()
        };
        let resource = resource.as_ref().expect("resource survives");
        assert_eq!(resource.bytes, TINY_PNG);
        // Explicit map still takes priority over document resources.
        let other = vec![9u8; TINY_PNG.len()];
        let mut images = HashMap::new();
        images.insert("word/media/pic1.png".to_owned(), other.clone());
        let (bytes, losses) =
            ir_to_pptx_with_images(&doc, &images).expect("write with explicit map");
        assert!(losses.is_empty(), "{losses:?}");
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("open pptx");
        let mut media = Vec::new();
        archive
            .by_name("ppt/media/image1.png")
            .expect("media part")
            .read_to_end(&mut media)
            .expect("read media");
        assert_eq!(
            media, other,
            "explicit map should win over document resources"
        );
    }
    #[test]
    fn renders_rich_runs_side_borders_row_heights_and_vertical_alignment() {
        use pagella_ir::{Annotation, AnnotationKind, BlockKind, Line};
        use std::io::Read as _;
        let style_json = r#"{"rows":[{"0":{"font_size":12,"border_sides":{"left":[255,0,0],"right":[0,255,0],"top":[0,0,255],"bottom":[0,0,0]}},"1":{"font_size":12,"fill":[200,200,200],"vertical":"middle"}}],"row_heights":{"0":"30"}}"#;
        let rich_json = r#"{"rows":[{"0":[{"text":"Bold ","bold":true,"color":[255,0,0]},{"text":"Plain"}],"1":[{"text":"Italic","italic":true,"color":[0,0,255]}]}]}"#;
        let doc = IrDocument {
            pages: vec![Page {
                width: 595.0,
                height: 842.0,
                blocks: vec![
                    Block {
                        bbox: Rect::new(72.0, 72.0, 200.0, 30.0),
                        kind: BlockKind::Table {
                            rows: 1,
                            columns: 2,
                            row_spans: vec![1, 1],
                            column_widths: vec![100.0, 100.0],
                        },
                        lines: Vec::new(),
                        reading_order: 0,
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
                        reading_order: 1,
                    },
                ],
                reading_order: vec![0, 1],
            }],
            resources: Vec::new(),
            annotations: vec![
                Annotation {
                    page: 0,
                    kind: AnnotationKind::Other,
                    rect: Rect::default(),
                    contents: style_json.to_owned(),
                    alt: Some("xlsx-cell-styles:Rich".to_owned()),
                    block: Some(0),
                    resource: None,
                },
                Annotation {
                    page: 0,
                    kind: AnnotationKind::Other,
                    rect: Rect::default(),
                    contents: rich_json.to_owned(),
                    alt: Some("xlsx-rich-text:Rich".to_owned()),
                    block: Some(0),
                    resource: None,
                },
            ],
            source_format: pagella_ir::source::SourceFormat::Xlsx,
            losses: pagella_ir::source::ConversionLoss::default(),
        };
        let bytes = ir_to_pptx(&doc).expect("write rich pptx");
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open pptx");
        let mut slide = String::new();
        archive
            .by_name("ppt/slides/slide1.xml")
            .expect("slide1")
            .read_to_string(&mut slide)
            .expect("read slide1");
        for needle in [
            "<a:tr h=\"381000\">",
            "val=\"FF0000\"",
            "val=\"00FF00\"",
            "val=\"0000FF\"",
            "anchor=\"ctr\"",
            "<a:t>Bold </a:t>",
            "<a:t>Plain</a:t>",
            "<a:t>Italic</a:t>",
            "b=\"1\"",
            "i=\"1\"",
        ] {
            assert!(slide.contains(needle), "PPTX missing {needle}: {slide}");
        }
    }
}

/// PPTX writer module.
pub mod read;
pub use read::pptx_to_ir;

/// PPTX writer module.
pub mod doc_writer {
    use pagella_ir::{Document as IrDocument, source::SourceFormat, spec::DocWriter};
    /// PPTX writer.
    pub struct PptxWriter;
    impl DocWriter for PptxWriter {
        fn format() -> SourceFormat {
            SourceFormat::Pptx
        }
        fn write(document: &IrDocument) -> Result<Vec<u8>, pagella_ir::IrError> {
            crate::ir_to_pptx(document)
                .map_err(|error| pagella_ir::IrError::Other(error.to_string()))
        }
    }
}
