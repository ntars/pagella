//! Minimal SpreadsheetML (XLSX) writer for Pagella document IR.
//!
//! Reconstructs sheets from XLSX-style IR pages (title `Sheet: <name>`,
//! a `Table` block plus following tab-separated row `Text` blocks), or falls
//! back to one sheet per IR page for flow formats. Preserves cell values as
//! numeric or inline text, merged ranges (per-cell `row_spans` convention),
//! column widths and optional `xlsx-meta:<sheet>` annotations (formula
//! definitions and cached values, number formats, freeze panes, row heights
//! and explicit row breaks). Old IR without metadata still writes plain
//! values.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Cursor, Write};

use pagella_ir::{Block, BlockKind, Document as IrDocument};

use crate::XlsxError;
use crate::meta::{EXTERNAL_LINKS_ALT, ExternalLinks, META_PREFIX, STYLES_ALT, SheetMeta};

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

fn col_name(mut col: usize) -> String {
    let mut out = String::new();
    loop {
        out.insert(0, (b'A' + (col % 26) as u8) as char);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    out
}

fn cell_ref(row: usize, col: usize) -> String {
    format!("{}{}", col_name(col), row + 1)
}

struct SheetImage {
    alt: Option<String>,
    bbox: pagella_ir::Rect,
    data: Vec<u8>,
    extension: &'static str,
    content_type: &'static str,
}

#[derive(Default)]
struct Sheet {
    name: String,
    rows: Vec<Vec<String>>,
    widths: Vec<f64>,
    merges: Vec<(usize, usize, usize, usize)>,
    meta: SheetMeta,
    images: Vec<SheetImage>,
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
        match extension.as_str() {
            "png" => ("png", "image/png"),
            "jpg" | "jpeg" => ("jpeg", "image/jpeg"),
            "gif" => ("gif", "image/gif"),
            "bmp" => ("bmp", "image/bmp"),
            _ => ("bin", "application/octet-stream"),
        }
    }
}

fn one_cell_anchor_xml(image: &SheetImage, rid: &str, id: usize) -> String {
    let x = (image.bbox.x * 12_700.0).round() as i64;
    let y = (image.bbox.y * 12_700.0).round() as i64;
    let cx = (image.bbox.width.max(1.0) * 12_700.0).round() as i64;
    let cy = (image.bbox.height.max(1.0) * 12_700.0).round() as i64;
    let alt = escape_xml(image.alt.as_deref().unwrap_or(""));
    format!(
        "<xdr:oneCellAnchor><xdr:from><xdr:col>0</xdr:col><xdr:colOff>{x}</xdr:colOff><xdr:row>0</xdr:row><xdr:rowOff>{y}</xdr:rowOff></xdr:from><xdr:ext cx=\"{cx}\" cy=\"{cy}\"/><xdr:pic><xdr:nvPicPr><xdr:cNvPr id=\"{id}\" name=\"Picture {id}\" descr=\"{alt}\"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></xdr:blipFill><xdr:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></xdr:spPr></xdr:pic><xdr:clientData/></xdr:oneCellAnchor>"
    )
}

fn sheet_title_parts(text: &str) -> Option<(String, bool)> {
    let raw = text.strip_prefix("Sheet: ")?.trim();
    if let Some((base, rest)) = raw.rsplit_once(" (page ")
        && rest.ends_with(')')
    {
        return Some((base.to_owned(), true));
    }
    Some((raw.to_owned(), false))
}

fn table_rows_for(
    following: &[Block],
    rows: usize,
    columns: usize,
    row_spans: &[usize],
) -> (Vec<Vec<String>>, usize) {
    let mut grid = vec![vec![String::new(); columns]; rows];
    if rows == 0 || columns == 0 {
        return (grid, 0);
    }
    let available: Vec<&str> = following
        .iter()
        .map_while(|block| match &block.kind {
            BlockKind::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    if available.is_empty() {
        return (grid, 0);
    }
    let tab_rows = available.len() >= rows
        && available[..rows]
            .iter()
            .all(|text| text.split('\t').count() == columns);
    if tab_rows {
        for (row, text) in available[..rows].iter().enumerate() {
            for (col, field) in text.split('\t').enumerate().take(columns) {
                grid[row][col] = field.to_owned();
            }
        }
        return (grid, rows);
    }
    let mut covered = vec![false; rows * columns];
    for (r0, c0, r1, c1) in pagella_ir::decode_table_merges(rows, columns, row_spans) {
        for r in r0..=r1 {
            for c in c0..=c1 {
                if r != r0 || c != c0 {
                    covered[r * columns + c] = true;
                }
            }
        }
    }
    let mut consumed = 0usize;
    'outer: for (r, row) in grid.iter_mut().enumerate() {
        for (c, cell) in row.iter_mut().enumerate() {
            if covered[r * columns + c] {
                continue;
            }
            if consumed >= available.len() {
                break 'outer;
            }
            *cell = available[consumed].to_owned();
            consumed += 1;
        }
    }
    (grid, consumed)
}

fn styles_xml(format_codes: &[String]) -> String {
    if format_codes.is_empty() {
        return "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><fonts count=\"1\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts><fills count=\"1\"><fill><patternFill patternType=\"none\"/></fill></fills><borders count=\"1\"><border/></borders><cellXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellXfs></styleSheet>".to_owned();
    }
    let mut num_fmts = String::new();
    let mut xfs = String::new();
    for (index, code) in format_codes.iter().enumerate() {
        let id = 164 + index;
        num_fmts.push_str(&format!(
            "<numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>",
            escape_xml(code)
        ));
        xfs.push_str(&format!("<xf numFmtId=\"{id}\" applyNumberFormat=\"1\"/>"));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><numFmts count=\"{}\">{num_fmts}</numFmts><fonts count=\"1\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts><fills count=\"1\"><fill><patternFill patternType=\"none\"/></fill></fills><borders count=\"1\"><border/></borders><cellXfs count=\"{}\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/>{xfs}</cellXfs></styleSheet>",
        format_codes.len(),
        format_codes.len() + 1
    )
}

fn highlight_name(color: [u8; 3]) -> Option<&'static str> {
    Some(match color {
        [0, 0, 0] => "black",
        [0, 0, 255] => "blue",
        [0, 255, 255] => "cyan",
        [0, 255, 0] => "green",
        [255, 0, 255] => "magenta",
        [255, 0, 0] => "red",
        [255, 255, 255] => "white",
        [255, 255, 0] => "yellow",
        [0, 0, 128] => "darkBlue",
        [0, 128, 128] => "darkCyan",
        [0, 128, 0] => "darkGreen",
        [128, 0, 128] => "darkMagenta",
        [128, 0, 0] => "darkRed",
        [128, 128, 0] => "darkYellow",
        [169, 169, 169] => "darkGray",
        [211, 211, 211] => "lightGray",
        _ => return None,
    })
}

fn worksheet_xml(sheet: &Sheet, style_map: &BTreeMap<String, usize>) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">",
    );
    if let Some(freeze) = &sheet.meta.freeze {
        out.push_str("<sheetViews><sheetView workbookViewId=\"0\"><pane");
        for (name, value) in freeze {
            out.push_str(&format!(" {name}=\"{}\"", escape_xml(value)));
        }
        out.push_str("/></sheetView></sheetViews>");
    }
    if !sheet.widths.is_empty() {
        out.push_str("<cols>");
        for (index, width) in sheet.widths.iter().enumerate() {
            out.push_str(&format!(
                "<col min=\"{0}\" max=\"{0}\" width=\"{width}\"/>",
                index + 1
            ));
        }
        out.push_str("</cols>");
    }
    let mut covered = BTreeSet::new();
    for &(r0, c0, r1, c1) in &sheet.merges {
        for r in r0..=r1 {
            for c in c0..=c1 {
                if r != r0 || c != c0 {
                    covered.insert((r, c));
                }
            }
        }
    }
    out.push_str("<sheetData>");
    for (row_index, row) in sheet.rows.iter().enumerate() {
        if let Some(height) = sheet.meta.row_heights.get(&row_index) {
            out.push_str(&format!(
                "<row r=\"{}\" ht=\"{}\" customHeight=\"1\">",
                row_index + 1,
                escape_xml(height)
            ));
        } else {
            out.push_str(&format!("<row r=\"{}\">", row_index + 1));
        }
        for (col_index, value) in row.iter().enumerate() {
            if covered.contains(&(row_index, col_index)) {
                continue;
            }
            let reference = cell_ref(row_index, col_index);
            let cell_meta = sheet.meta.cells.get(&(row_index, col_index));
            let style_attr = cell_meta
                .and_then(|meta| meta.style_id)
                .map(|id| format!(" s=\"{id}\""))
                .or_else(|| {
                    cell_meta
                        .and_then(|meta| meta.format.as_deref())
                        .and_then(|code| style_map.get(code))
                        .map(|index| format!(" s=\"{index}\""))
                })
                .unwrap_or_default();
            if let Some(meta) = cell_meta
                && let Some(formula) = &meta.formula
            {
                let formula = formula.trim_start_matches('=');
                let cached = meta.raw.as_deref().unwrap_or(value.as_str());
                let formula_open = match &meta.array {
                    Some(array_ref) => format!("<f t=\"array\" ref=\"{}\">", escape_xml(array_ref)),
                    None => "<f>".to_owned(),
                };
                if cached.starts_with('#') {
                    out.push_str(&format!(
                        "<c r=\"{reference}\"{style_attr} t=\"e\">{formula_open}{}</f><v>{}</v></c>",
                        escape_xml(formula),
                        escape_xml(cached)
                    ));
                } else if cached.trim().parse::<f64>().is_ok_and(|n| n.is_finite()) {
                    out.push_str(&format!(
                        "<c r=\"{reference}\"{style_attr}>{formula_open}{}</f><v>{}</v></c>",
                        escape_xml(formula),
                        escape_xml(cached.trim())
                    ));
                } else {
                    out.push_str(&format!(
                        "<c r=\"{reference}\"{style_attr} t=\"str\">{formula_open}{}</f><v>{}</v></c>",
                        escape_xml(formula),
                        escape_xml(cached)
                    ));
                }
                continue;
            }
            if let Some(meta) = cell_meta
                && let Some(rich) = &meta.rich
            {
                let runs: Vec<crate::meta::RichRun> = rich
                    .as_array()
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(crate::meta::RichRun::from_json)
                            .collect()
                    })
                    .unwrap_or_default();
                if !runs.is_empty() {
                    let mut inner = String::from("<is>");
                    for run in runs {
                        let mut rpr = String::new();
                        if run.bold {
                            rpr.push_str("<b/>");
                        }
                        if run.italic {
                            rpr.push_str("<i/>");
                        }
                        if run.underline {
                            rpr.push_str("<u/>");
                        }
                        if run.strike {
                            rpr.push_str("<strike/>");
                        }
                        if let Some([red, green, blue]) = run.color {
                            rpr.push_str(&format!(
                                "<color rgb=\"FF{red:02X}{green:02X}{blue:02X}\"/>"
                            ));
                        }
                        if let Some(size) = run.font_size
                            && size.is_finite()
                            && size > 0.0
                        {
                            rpr.push_str(&format!("<sz val=\"{}\"/>", (size * 2.0).round() as i64));
                        }
                        if let Some(font_family) = &run.font_family {
                            rpr.push_str(&format!(
                                "<rFonts ascii=\"{}\"/>",
                                escape_xml(font_family)
                            ));
                        }
                        if let Some(vert_align) = &run.vert_align {
                            rpr.push_str(&format!(
                                "<vertAlign val=\"{}\"/>",
                                escape_xml(vert_align)
                            ));
                        }
                        if let Some([red, green, blue]) = run.highlight {
                            if let Some(name) = highlight_name([red, green, blue]) {
                                rpr.push_str(&format!("<highlight val=\"{name}\"/>"));
                            } else {
                                rpr.push_str(&format!(
                                    "<shd fill=\"FF{red:02X}{green:02X}{blue:02X}\"/>"
                                ));
                            }
                        }
                        if let Some([red, green, blue]) = run.shading {
                            rpr.push_str(&format!(
                                "<shd fill=\"FF{red:02X}{green:02X}{blue:02X}\"/>"
                            ));
                        }
                        let rpr = if rpr.is_empty() {
                            String::new()
                        } else {
                            format!("<rPr>{rpr}</rPr>")
                        };
                        inner.push_str(&format!(
                            "<r>{rpr}<t xml:space=\"preserve\">{}</t></r>",
                            escape_xml(&run.text)
                        ));
                    }
                    inner.push_str("</is>");
                    out.push_str(&format!(
                        "<c r=\"{reference}\"{style_attr} t=\"inlineStr\">{inner}</c>"
                    ));
                    continue;
                }
            }
            if let Some(meta) = cell_meta
                && let Some(raw) = &meta.raw
                && raw.trim().parse::<f64>().is_ok_and(|n| n.is_finite())
            {
                out.push_str(&format!(
                    "<c r=\"{reference}\"{style_attr}><v>{}</v></c>",
                    escape_xml(raw.trim())
                ));
                continue;
            }
            if value.is_empty() {
                out.push_str(&format!("<c r=\"{reference}\"{style_attr}/>"));
            } else if value
                .trim()
                .parse::<f64>()
                .is_ok_and(|number| number.is_finite())
            {
                out.push_str(&format!(
                    "<c r=\"{reference}\"{style_attr}><v>{}</v></c>",
                    escape_xml(value.trim())
                ));
            } else {
                out.push_str(&format!(
                    "<c r=\"{reference}\"{style_attr} t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                    escape_xml(value)
                ));
            }
        }
        out.push_str("</row>");
    }
    out.push_str("</sheetData>");
    if let Some(auto_filter) = &sheet.meta.auto_filter {
        out.push_str(auto_filter);
    }
    if !sheet.merges.is_empty() {
        out.push_str(&format!("<mergeCells count=\"{}\">", sheet.merges.len()));
        for &(r0, c0, r1, c1) in &sheet.merges {
            out.push_str(&format!(
                "<mergeCell ref=\"{}:{}\"/>",
                cell_ref(r0, c0),
                cell_ref(r1, c1)
            ));
        }
        out.push_str("</mergeCells>");
    }
    for conditional in &sheet.meta.conditional_formats {
        out.push_str(conditional);
    }
    for validation in &sheet.meta.data_validations {
        out.push_str(validation);
    }
    if !sheet.meta.row_breaks.is_empty() {
        out.push_str(&format!(
            "<rowBreaks count=\"{0}\" manualBreakCount=\"{0}\">",
            sheet.meta.row_breaks.len()
        ));
        for id in &sheet.meta.row_breaks {
            out.push_str(&format!("<brk id=\"{id}\" max=\"16383\" man=\"1\"/>"));
        }
        out.push_str("</rowBreaks>");
    }
    if !sheet.images.is_empty() {
        out.push_str("<drawing r:id=\"rIdDraw1\"/>");
    }
    out.push_str("</worksheet>");
    out
}

fn metadata_for(document: &IrDocument, sheet_name: &str) -> SheetMeta {
    let marker = format!("{META_PREFIX}{sheet_name}");
    document
        .annotations
        .iter()
        .find(|annotation| annotation.alt.as_deref() == Some(marker.as_str()))
        .and_then(|annotation| SheetMeta::from_json(&annotation.contents))
        .unwrap_or_default()
}

/// Writes an IR document as a minimal XLSX package with embedded images.
pub fn ir_to_xlsx_with_images(
    document: &IrDocument,
    images: &HashMap<String, Vec<u8>>,
) -> Result<Vec<u8>, XlsxError> {
    let mut sheets: Vec<Sheet> = Vec::new();
    for (page_index, page) in document.pages.iter().enumerate() {
        let blocks = &page.blocks;
        let mut index = 0usize;
        let mut current: Option<usize> = None;
        if let Some(first) = blocks.first()
            && let BlockKind::Text(text) = &first.kind
            && let Some((base, continuation)) = sheet_title_parts(text)
            && matches!(
                blocks.get(1).map(|block| &block.kind),
                Some(BlockKind::Table { .. })
            )
        {
            if continuation && sheets.last().is_some_and(|sheet| sheet.name == base) {
                current = Some(sheets.len() - 1);
            } else {
                let mut name = base.clone();
                if !continuation && sheets.iter().any(|sheet| sheet.name == name) {
                    let mut suffix = 2usize;
                    while sheets
                        .iter()
                        .any(|sheet| sheet.name == format!("{base}{suffix}"))
                    {
                        suffix += 1;
                    }
                    name = format!("{base}{suffix}");
                }
                let meta = metadata_for(document, &name);
                sheets.push(Sheet {
                    name,
                    meta,
                    ..Sheet::default()
                });
                current = Some(sheets.len() - 1);
            }
            index = 1;
        }
        if current.is_none() {
            let name = format!("Sheet{}", page_index + 1);
            let meta = metadata_for(document, &name);
            sheets.push(Sheet {
                name,
                meta,
                ..Sheet::default()
            });
            current = Some(sheets.len() - 1);
        }
        while index < blocks.len() {
            let block = &blocks[index];
            match &block.kind {
                BlockKind::Text(text) => {
                    if let Some(sheet) = current.and_then(|sheet| sheets.get_mut(sheet))
                        && !text.is_empty()
                    {
                        sheet
                            .rows
                            .push(text.split('\t').map(str::to_owned).collect());
                    }
                    index += 1;
                }
                BlockKind::Formula(node) => {
                    if let Some(sheet) = current.and_then(|sheet| sheets.get_mut(sheet)) {
                        sheet.rows.push(vec![node.text.clone()]);
                    }
                    index += 1;
                }
                BlockKind::Table {
                    rows,
                    columns,
                    row_spans,
                    column_widths,
                } => {
                    if *rows == 0 || *columns == 0 {
                        index += 1;
                        continue;
                    }
                    let (grid, consumed) =
                        table_rows_for(&blocks[index + 1..], *rows, *columns, row_spans);
                    let merges = pagella_ir::decode_table_merges(*rows, *columns, row_spans);
                    let sheet_index = current.unwrap_or(0);
                    let row_offset = sheets.get(sheet_index).map_or(0, |sheet| sheet.rows.len());
                    if let Some(sheet) = sheets.get_mut(sheet_index) {
                        if sheet.widths.is_empty() && !column_widths.is_empty() {
                            sheet.widths = column_widths.clone();
                        }
                        for (r0, c0, r1, c1) in merges {
                            sheet
                                .merges
                                .push((r0 + row_offset, c0, r1 + row_offset, c1));
                        }
                        sheet.rows.extend(grid);
                    }
                    index += 1 + consumed;
                }
                BlockKind::Image { resource, alt } => {
                    if let Some(resource) = resource
                        && let Some(data) = images.get(&resource.name)
                        && let Some(sheet) = current.and_then(|sheet| sheets.get_mut(sheet))
                    {
                        let (extension, content_type) = image_kind(&resource.name, data);
                        sheet.images.push(SheetImage {
                            alt: alt.clone(),
                            bbox: block.bbox,
                            data: data.clone(),
                            extension,
                            content_type,
                        });
                    }
                    index += 1;
                }
                BlockKind::Unknown => {
                    index += 1;
                }
            }
        }
    }
    if sheets.is_empty() {
        let meta = metadata_for(document, "Sheet1");
        sheets.push(Sheet {
            name: "Sheet1".to_owned(),
            meta,
            ..Sheet::default()
        });
    }
    let external_links = document
        .annotations
        .iter()
        .find(|annotation| annotation.alt.as_deref() == Some(EXTERNAL_LINKS_ALT))
        .and_then(|annotation| ExternalLinks::from_json(&annotation.contents))
        .unwrap_or_default();
    let mut content_types = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>",
    );
    for index in 1..=sheets.len() {
        content_types.push_str(&format!(
            "<Override PartName=\"/xl/worksheets/sheet{index}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"
        ));
    }
    let mut image_extensions = BTreeSet::new();
    for sheet in &sheets {
        for image in &sheet.images {
            image_extensions.insert((image.extension, image.content_type));
        }
    }
    for (extension, content_type) in image_extensions {
        content_types.push_str(&format!(
            "<Default Extension=\"{extension}\" ContentType=\"{content_type}\"/>"
        ));
    }
    for (index, sheet) in sheets.iter().enumerate() {
        if !sheet.images.is_empty() {
            content_types.push_str(&format!(
                "<Override PartName=\"/xl/drawings/drawing{}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.drawing+xml\"/>",
                index + 1
            ));
        }
    }
    for part in &external_links.parts {
        content_types.push_str(&format!(
            "<Override PartName=\"/{}\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.externalLink+xml\"/>",
            escape_xml(&part.path)
        ));
    }
    content_types.push_str("</Types>");
    let root_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>";
    let mut workbook = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets>",
    );
    for (index, sheet) in sheets.iter().enumerate() {
        workbook.push_str(&format!(
            "<sheet name=\"{}\" sheetId=\"{}\" r:id=\"rId{}\"/>",
            escape_xml(&sheet.name),
            index + 1,
            index + 1
        ));
    }
    workbook.push_str("</sheets>");
    if !external_links.parts.is_empty() {
        workbook.push_str("<externalReferences>");
        for index in 0..external_links.parts.len() {
            workbook.push_str(&format!(
                "<externalReference r:id=\"rIdExt{}\"/>",
                index + 1
            ));
        }
        workbook.push_str("</externalReferences>");
    }
    workbook.push_str("</workbook>");
    let mut workbook_rels = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    );
    for index in 1..=sheets.len() {
        workbook_rels.push_str(&format!(
            "<Relationship Id=\"rId{index}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{index}.xml\"/>"
        ));
    }
    workbook_rels.push_str(&format!(
        "<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>",
        sheets.len() + 1
    ));
    for (index, part) in external_links.parts.iter().enumerate() {
        let target = part.path.strip_prefix("xl/").unwrap_or(&part.path);
        workbook_rels.push_str(&format!(
            "<Relationship Id=\"rIdExt{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLink\" Target=\"{}\"/>",
            index + 1,
            escape_xml(target)
        ));
    }
    workbook_rels.push_str("</Relationships>");
    let mut format_codes = BTreeSet::new();
    for sheet in &sheets {
        for cell in sheet.meta.cells.values() {
            if let Some(code) = &cell.format
                && !code.is_empty()
                && code != "General"
            {
                format_codes.insert(code.clone());
            }
        }
    }
    let format_codes: Vec<String> = format_codes.into_iter().collect();
    let style_map: BTreeMap<String, usize> = format_codes
        .iter()
        .enumerate()
        .map(|(index, code)| (code.clone(), index + 1))
        .collect();
    let styles = document
        .annotations
        .iter()
        .find(|annotation| annotation.alt.as_deref() == Some(STYLES_ALT))
        .map(|annotation| annotation.contents.clone())
        .unwrap_or_else(|| styles_xml(&format_codes));
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let mut write_part = |name: &str, data: &[u8]| -> Result<(), XlsxError> {
            zip.start_file(name, options)
                .map_err(|error| XlsxError::Write(error.to_string()))?;
            zip.write_all(data)
                .map_err(|error| XlsxError::Write(error.to_string()))
        };
        write_part("[Content_Types].xml", content_types.as_bytes())?;
        write_part("_rels/.rels", root_rels.as_bytes())?;
        write_part("xl/workbook.xml", workbook.as_bytes())?;
        write_part("xl/_rels/workbook.xml.rels", workbook_rels.as_bytes())?;
        write_part("xl/styles.xml", styles.as_bytes())?;
        for part in &external_links.parts {
            write_part(&part.path, part.xml.as_bytes())?;
            if let (Some(rels_path), Some(rels_xml)) = (&part.rels_path, &part.rels_xml) {
                write_part(rels_path, rels_xml.as_bytes())?;
            }
        }
        for (index, sheet) in sheets.iter().enumerate() {
            write_part(
                &format!("xl/worksheets/sheet{}.xml", index + 1),
                worksheet_xml(sheet, &style_map).as_bytes(),
            )?;
        }
        let mut media_counter = 1usize;
        for (index, sheet) in sheets.iter().enumerate() {
            if sheet.images.is_empty() {
                continue;
            }
            let mut anchors = String::new();
            let mut drawing_rels = String::new();
            for (image_index, image) in sheet.images.iter().enumerate() {
                let media_name = format!("image{media_counter}.{}", image.extension);
                media_counter += 1;
                let rid = format!("rIdImg{}", image_index + 1);
                drawing_rels.push_str(&format!(
                    "<Relationship Id=\"{rid}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"../media/{media_name}\"/>"
                ));
                anchors.push_str(&one_cell_anchor_xml(image, &rid, image_index + 1));
                write_part(&format!("xl/media/{media_name}"), &image.data)?;
            }
            let drawing_xml = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><xdr:wsDr xmlns:xdr=\"http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">{anchors}</xdr:wsDr>"
            );
            write_part(
                &format!("xl/drawings/drawing{}.xml", index + 1),
                drawing_xml.as_bytes(),
            )?;
            let drawing_rels_xml = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{drawing_rels}</Relationships>"
            );
            write_part(
                &format!("xl/drawings/_rels/drawing{}.xml.rels", index + 1),
                drawing_rels_xml.as_bytes(),
            )?;
            let sheet_rels_xml = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rIdDraw1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing\" Target=\"../drawings/drawing{}.xml\"/></Relationships>",
                index + 1
            );
            write_part(
                &format!("xl/worksheets/_rels/sheet{}.xml.rels", index + 1),
                sheet_rels_xml.as_bytes(),
            )?;
        }
        zip.finish()
            .map_err(|error| XlsxError::Write(error.to_string()))?;
    }
    Ok(cursor.into_inner())
}

/// Writes an IR document as a minimal XLSX package.
pub fn ir_to_xlsx(document: &IrDocument) -> Result<Vec<u8>, XlsxError> {
    ir_to_xlsx_with_images(document, &HashMap::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pagella_ir::{Block, BlockKind, Document, Page, Rect, source::SourceFormat};

    fn xlsx_like_ir() -> Document {
        let rows = vec!["Head\t", "\t", "Row3\t42"];
        let mut blocks = vec![
            Block {
                bbox: Rect::default(),
                kind: BlockKind::Text("Sheet: Data".to_owned()),
                lines: Vec::new(),
                reading_order: 0,
            },
            Block {
                bbox: Rect::default(),
                kind: BlockKind::Table {
                    rows: 3,
                    columns: 2,
                    row_spans: vec![2, 0, 0, 0, 1, 1],
                    column_widths: vec![17.5, 17.5],
                },
                lines: Vec::new(),
                reading_order: 1,
            },
        ];
        for (index, row) in rows.into_iter().enumerate() {
            blocks.push(Block {
                bbox: Rect::default(),
                kind: BlockKind::Text(row.to_owned()),
                lines: Vec::new(),
                reading_order: index as u32 + 2,
            });
        }
        Document {
            pages: vec![Page {
                width: 595.0,
                height: 842.0,
                blocks,
                reading_order: Vec::new(),
            }],
            resources: Vec::new(),
            annotations: Vec::new(),
            source_format: SourceFormat::Xlsx,
            losses: Default::default(),
        }
    }

    #[test]
    fn writes_workbook_sheets_cells_merges_and_widths() {
        let bytes = ir_to_xlsx(&xlsx_like_ir()).expect("write xlsx");
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
        for name in [
            "[Content_Types].xml",
            "_rels/.rels",
            "xl/workbook.xml",
            "xl/_rels/workbook.xml.rels",
            "xl/styles.xml",
            "xl/worksheets/sheet1.xml",
        ] {
            assert!(archive.by_name(name).is_ok(), "missing {name}");
        }
        use std::io::Read;
        let mut workbook = String::new();
        archive
            .by_name("xl/workbook.xml")
            .expect("workbook")
            .read_to_string(&mut workbook)
            .expect("read");
        assert!(workbook.contains("name=\"Data\""), "{workbook}");
        let mut sheet = String::new();
        archive
            .by_name("xl/worksheets/sheet1.xml")
            .expect("sheet")
            .read_to_string(&mut sheet)
            .expect("read");
        assert!(sheet.contains("mergeCell ref=\"A1:B2\""), "{sheet}");
        assert!(sheet.contains("width=\"17.5\""), "{sheet}");
        assert!(sheet.contains("<v>42</v>"), "{sheet}");
        assert!(sheet.contains(">Row3<"), "{sheet}");
    }

    #[test]
    fn round_trips_ir_through_xlsx() {
        let first = crate::xlsx_to_ir(&ir_to_xlsx(&xlsx_like_ir()).expect("write xlsx"))
            .expect("read xlsx");
        let second =
            crate::xlsx_to_ir(&ir_to_xlsx(&first).expect("write xlsx")).expect("read xlsx");
        assert_eq!(first.pages, second.pages);
        let table = first.pages[0]
            .blocks
            .iter()
            .find_map(|block| match &block.kind {
                BlockKind::Table {
                    row_spans,
                    column_widths,
                    ..
                } => Some((row_spans.clone(), column_widths.clone())),
                _ => None,
            })
            .expect("table block");
        assert_eq!(table.0, vec![2, 0, 0, 0, 1, 1]);
        assert_eq!(table.1, vec![17.5, 17.5]);
    }

    #[test]
    fn round_trips_all_realistic_xlsx_samples() {
        for index in 1..=12 {
            let path = format!(
                "{}/../../corpus/realistic/xlsx/real-{index:02}.xlsx",
                env!("CARGO_MANIFEST_DIR")
            );
            let bytes = std::fs::read(&path).expect("read realistic xlsx");
            let first = crate::xlsx_to_ir(&bytes).expect("read source");
            let written = ir_to_xlsx(&first).expect("write xlsx");
            let second = crate::xlsx_to_ir(&written).expect("read written");
            assert_eq!(first.pages, second.pages, "round trip mismatch: {path}");
        }
    }
}
