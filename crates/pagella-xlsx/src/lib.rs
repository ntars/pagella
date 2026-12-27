//! XLSX (SpreadsheetML) reader for Pagella document IR.
//!
//! Reads a `.xlsx` ZIP package (`xl/workbook.xml`, `xl/worksheets/sheetN.xml`,
//! `[Content_Types].xml`, `_rels/.rels`) and converts each worksheet into an
//! IR `Table` block plus text blocks, preserving cell text/numeric values,
//! merged cells (row/col spans), and column widths.

#![forbid(unsafe_code)]

use pagella_ir::{
    Block, BlockKind, Document as IrDocument, Line, Page, Rect, Style, source::SourceFormat,
};
use roxmltree::Document;
use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use zip::ZipArchive;

/// Errors returned while reading an XLSX package or converting it to IR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XlsxError {
    /// The ZIP container could not be opened or an entry failed to read.
    Zip(String),
    /// A required package part was missing.
    MissingPart(String),
    /// A text part was not valid UTF-8.
    Encoding(String),
    /// An XML part could not be parsed.
    Xml(String),
    /// The workbook has no sheets.
    NoSheets,
}

impl core::fmt::Display for XlsxError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Zip(error) => write!(f, "XLSX zip error: {error}"),
            Self::MissingPart(part) => write!(f, "XLSX package is missing required part: {part}"),
            Self::Encoding(error) => write!(f, "XLSX text part is not UTF-8: {error}"),
            Self::Xml(error) => write!(f, "XLSX XML error: {error}"),
            Self::NoSheets => f.write_str("XLSX workbook has no sheets"),
        }
    }
}

impl std::error::Error for XlsxError {}

/// Resolve a package-relative path against a base directory.
#[expect(dead_code)]
fn resolve_path(base_dir: &str, path: &str) -> String {
    if base_dir.is_empty() {
        path.to_owned()
    } else {
        format!("{base_dir}/{path}")
    }
}

/// Read a part from the ZIP archive as a string.
fn read_part(archive: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> Result<String, XlsxError> {
    let mut entry = archive
        .by_name(name)
        .map_err(|error| XlsxError::Zip(error.to_string()))?;
    let mut bytes = Vec::new();
    entry
        .read_to_end(&mut bytes)
        .map_err(|error| XlsxError::Zip(error.to_string()))?;
    String::from_utf8(bytes).map_err(|error| XlsxError::Encoding(error.to_string()))
}

/// Parse cell reference (e.g. "A1", "BC23") into (column_index, row_index).
fn parse_cell_ref(ref_text: &str) -> Option<(usize, usize)> {
    let mut col = 0usize;
    let mut row_start = 0usize;
    for (i, ch) in ref_text.chars().enumerate() {
        if ch.is_ascii_digit() {
            row_start = i;
            break;
        }
        col = col * 26 + (ch as u32 - b'A' as u32 + 1) as usize;
    }
    let row = ref_text[row_start..].parse::<usize>().ok()?;
    Some((col - 1, row - 1))
}

/// Convert column letter sequence to a zero-based index.
#[expect(dead_code)]
fn column_letters_to_index(letters: &str) -> usize {
    letters.chars().fold(0usize, |acc, ch| {
        acc * 26 + (ch as u32 - b'A' as u32 + 1) as usize
    }) - 1
}

/// Read an XLSX workbook into an IR document.
pub fn xlsx_to_ir(bytes: &[u8]) -> Result<IrDocument, XlsxError> {
    let mut archive =
        ZipArchive::new(Cursor::new(bytes)).map_err(|error| XlsxError::Zip(error.to_string()))?;
    let workbook_xml = read_part(&mut archive, "xl/workbook.xml")?;
    let workbook =
        Document::parse(&workbook_xml).map_err(|error| XlsxError::Xml(error.to_string()))?;

    // Load shared strings if present.
    let shared_strings: Vec<String> = match read_part(&mut archive, "xl/sharedStrings.xml") {
        Ok(xml) => Document::parse(&xml)
            .map(|doc| {
                doc.descendants()
                    .filter(|node| node.is_element() && node.tag_name().name() == "si")
                    .map(|si| {
                        si.descendants()
                            .filter(|node| node.is_element() && node.tag_name().name() == "t")
                            .filter_map(|t| t.text())
                            .collect::<String>()
                    })
                    .collect()
            })
            .unwrap_or_default(),
        Err(_) => Vec::new(),
    };

    let mut sheet_names = Vec::new();
    for sheet in workbook
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "sheet")
    {
        if let Some(name) = sheet.attribute("name") {
            sheet_names.push(name.to_owned());
        }
    }
    if sheet_names.is_empty() {
        return Err(XlsxError::NoSheets);
    }

    let mut blocks = Vec::new();
    let mut reading_order = 0u32;

    for sheet_name in &sheet_names {
        // Find the sheet's part path via workbook.xml relationships.
        let sheet_path = format!(
            "xl/worksheets/sheet{}.xml",
            sheet_names
                .iter()
                .position(|n| n == sheet_name)
                .unwrap_or(0)
                + 1
        );
        let sheet_xml = match read_part(&mut archive, &sheet_path) {
            Ok(xml) => xml,
            Err(_) => continue,
        };
        let sheet_doc =
            Document::parse(&sheet_xml).map_err(|error| XlsxError::Xml(error.to_string()))?;

        // Parse column widths.
        let mut col_widths: BTreeMap<usize, f64> = BTreeMap::new();
        for cols in sheet_doc
            .descendants()
            .filter(|node| node.is_element() && node.tag_name().name() == "cols")
        {
            for col in cols
                .descendants()
                .filter(|node| node.is_element() && node.tag_name().name() == "col")
            {
                let min = col
                    .attribute("min")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(1);
                let max = col
                    .attribute("max")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(min);
                let width = col
                    .attribute("width")
                    .and_then(|v| v.parse::<f64>().ok())
                    .unwrap_or(8.43);
                for c in min..=max {
                    col_widths.insert(c - 1, width);
                }
            }
        }

        // Build grid: rows of cells.
        let mut grid: BTreeMap<(usize, usize), String> = BTreeMap::new();
        let mut formulas: BTreeMap<(usize, usize), String> = BTreeMap::new();
        let mut max_row = 0;
        let mut max_col = 0;
        for row in sheet_doc
            .descendants()
            .filter(|node| node.is_element() && node.tag_name().name() == "row")
        {
            let r = row
                .attribute("r")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(1)
                - 1;
            max_row = max_row.max(r + 1);
            for cell in row
                .descendants()
                .filter(|node| node.is_element() && node.tag_name().name() == "c")
            {
                let ref_text = cell.attribute("r").unwrap_or("");
                let (col, row_idx) = match parse_cell_ref(ref_text) {
                    Some(v) => v,
                    None => continue,
                };
                max_col = max_col.max(col + 1);
                let cell_type = cell.attribute("t").unwrap_or("n");
                if let Some(formula_text) = cell
                    .descendants()
                    .find(|node| node.is_element() && node.tag_name().name() == "f")
                    .and_then(|node| node.text())
                {
                    formulas.insert((row_idx, col), formula_text.to_owned());
                }
                let value = match cell_type {
                    "inlineStr" | "str" => cell
                        .descendants()
                        .find(|node| node.is_element() && node.tag_name().name() == "t")
                        .and_then(|node| node.text())
                        .unwrap_or("")
                        .to_owned(),
                    "s" => cell
                        .descendants()
                        .find(|node| node.is_element() && node.tag_name().name() == "v")
                        .and_then(|node| node.text())
                        .and_then(|index| index.trim().parse::<usize>().ok())
                        .and_then(|index| shared_strings.get(index).cloned())
                        .unwrap_or_default(),
                    _ => cell
                        .descendants()
                        .find(|node| node.is_element() && node.tag_name().name() == "v")
                        .and_then(|node| node.text())
                        .unwrap_or("")
                        .to_owned(),
                };
                grid.insert((row_idx, col), value);
            }
        }

        // Evaluate formula cells with the minimal evaluator.
        if !formulas.is_empty() {
            let context = formula::Context {
                values: &grid,
                formulas: &formulas,
            };
            let mut evaluated: Vec<((usize, usize), String)> = Vec::new();
            for (pos, formula_text) in &formulas {
                if let Ok(value) = formula::evaluate(formula_text, &context) {
                    evaluated.push((*pos, format!("{value}")));
                }
            }
            for (pos, value) in evaluated {
                grid.insert(pos, value);
            }
        }

        // Parse merged cells for row/col spans.
        let mut row_spans: Vec<usize> = vec![1; max_row];
        let mut merged_ranges: Vec<(usize, usize, usize, usize)> = Vec::new();
        for merge in sheet_doc
            .descendants()
            .filter(|node| node.is_element() && node.tag_name().name() == "mergeCell")
        {
            let ref_text = merge.attribute("ref").unwrap_or("");
            if let Some((start_col, start_row)) = parse_cell_ref(ref_text) {
                // Could be a range like "A1:B2".
                let parts: Vec<&str> = ref_text.split(':').collect();
                let end_col = parts
                    .get(1)
                    .and_then(|p| parse_cell_ref(p))
                    .map_or(start_col, |(c, _)| c);
                let end_row = parts
                    .get(1)
                    .and_then(|p| parse_cell_ref(p))
                    .map_or(start_row, |(_, r)| r);
                merged_ranges.push((start_row, end_row, start_col, end_col));
                for r in start_row..=end_row {
                    if r < row_spans.len() {
                        row_spans[r] = row_spans[r].max(end_row - start_row + 1);
                    }
                }
            }
        }

        // Flatten grid into text table rows.
        let mut table_rows: Vec<Vec<String>> = Vec::new();
        for r in 0..max_row {
            let mut row_cells = Vec::new();
            for c in 0..max_col {
                if let Some(value) = grid.get(&(r, c)) {
                    row_cells.push(value.clone());
                } else {
                    row_cells.push(String::new());
                }
            }
            if row_cells.iter().any(|c| !c.is_empty()) || !table_rows.is_empty() {
                table_rows.push(row_cells);
            }
        }

        let _header_row_count = if table_rows.is_empty() { 0 } else { 1 };
        blocks.push(Block {
            bbox: Rect::new(72.0, 72.0 + reading_order as f64 * 30.0, 500.0, 14.0),
            kind: BlockKind::Text(format!("Sheet: {sheet_name}")),
            lines: vec![Line {
                bbox: Rect::new(72.0, 72.0 + reading_order as f64 * 30.0, 500.0, 14.0),
                baseline: 72.0 + reading_order as f64 * 30.0 + 11.0,
                glyphs: Vec::new(),
                text: format!("Sheet: {sheet_name}"),
                style: Style::default(),
            }],
            reading_order,
        });
        reading_order += 1;

        blocks.push(Block {
            bbox: Rect::new(
                72.0,
                72.0 + reading_order as f64 * 30.0,
                500.0,
                20.0 * table_rows.len().max(1) as f64,
            ),
            kind: BlockKind::Table {
                rows: table_rows.len(),
                columns: table_rows.first().map_or(0, |r| r.len()),
                row_spans: row_spans.clone(),
                column_widths: col_widths.values().cloned().collect(),
            },
            lines: Vec::new(),
            reading_order,
        });
        reading_order += 1;

        // Append row text lines.
        for row in &table_rows {
            blocks.push(Block {
                bbox: Rect::new(72.0, 72.0 + reading_order as f64 * 12.0, 500.0, 12.0),
                kind: BlockKind::Text(row.join("\t")),
                lines: vec![Line {
                    bbox: Rect::new(72.0, 72.0 + reading_order as f64 * 12.0, 500.0, 12.0),
                    baseline: 72.0 + reading_order as f64 * 12.0 + 10.0,
                    glyphs: Vec::new(),
                    text: row.join("\t"),
                    style: Style::default(),
                }],
                reading_order,
            });
            reading_order += 1;
        }
    }

    Ok(IrDocument {
        pages: vec![Page {
            width: 595.0,
            height: 842.0,
            blocks,
            reading_order: (0..reading_order).collect(),
        }],
        resources: Vec::new(),
        annotations: Vec::new(),
        source_format: SourceFormat::Xlsx,
        losses: pagella_ir::source::ConversionLoss::default(),
    })
}

pub mod formula;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_minimal_xlsx() {
        let archive = xlsx_archive();
        let ir = xlsx_to_ir(&archive).expect("convert minimal xlsx");
        assert_eq!(ir.source_format, pagella_ir::source::SourceFormat::Xlsx);
        assert!(!ir.pages.is_empty());
    }

    fn xlsx_archive() -> Vec<u8> {
        // Minimal XLSX package with one sheet and one cell.
        let mut buf = Vec::new();
        {
            use std::io::Write as _;
            let mut cursor = std::io::Cursor::new(&mut buf);
            let mut zip = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file("[Content_Types].xml", options).unwrap();
            zip.write_all(
                b"<?xml version=\"1.0\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/></Types>",
            ).unwrap();
            zip.start_file("_rels/.rels", options).unwrap();
            zip.write_all(
                b"<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>",
            ).unwrap();
            zip.start_file("xl/workbook.xml", options).unwrap();
            zip.write_all(
                b"<?xml version=\"1.0\"?><workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheets><sheet name=\"Sheet1\" sheetId=\"1\" r:id=\"rId1\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"/></sheets></workbook>",
            ).unwrap();
            zip.start_file("xl/_rels/workbook.xml.rels", options)
                .unwrap();
            zip.write_all(
                b"<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>",
            ).unwrap();
            zip.start_file("xl/worksheets/sheet1.xml", options).unwrap();
            zip.write_all(
                b"<?xml version=\"1.0\"?><worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData><row r=\"1\"><c r=\"A1\" t=\"inlineStr\"><is><t>Hello</t></is></c></row></sheetData></worksheet>",
            ).unwrap();
        }
        buf
    }
}

#[cfg(test)]
mod formula_tests {
    use super::*;

    fn xlsx_with_formula() -> Vec<u8> {
        use std::io::Write as _;
        let mut buf = Vec::new();
        {
            let mut cursor = std::io::Cursor::new(&mut buf);
            let mut zip = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file("xl/workbook.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Sheet1" sheetId="1"/></sheets></workbook>"#,
            )
            .unwrap();
            zip.start_file("xl/sharedStrings.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si><t>Widget</t></si></sst>"#,
            )
            .unwrap();
            zip.start_file("xl/worksheets/sheet1.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1"><v>2</v></c><c r="C1"><v>3</v></c><c r="D1"><f>SUM(B1:C1)</f><v>0</v></c><c r="E1"><f>B1*C1</f><v>0</v></c></row></sheetData></worksheet>"#,
            )
            .unwrap();
        }
        buf
    }

    #[test]
    fn resolves_shared_strings_and_evaluates_formulas() {
        let ir = xlsx_to_ir(&xlsx_with_formula()).expect("convert");
        let texts: Vec<String> = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        let joined = texts.join("\n");
        assert!(joined.contains("Widget"), "{joined}");
        assert!(joined.contains("5"), "SUM should be 5: {joined}");
        assert!(joined.contains("6"), "B1*C1 should be 6: {joined}");
    }
}
