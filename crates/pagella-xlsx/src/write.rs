//! Minimal SpreadsheetML (XLSX) writer for Pagella document IR.
//!
//! Reconstructs sheets from XLSX-style IR pages (title `Sheet: <name>`,
//! a `Table` block plus following tab-separated row `Text` blocks), or falls
//! back to one sheet per IR page for flow formats. Preserves cell values as
//! numeric or inline text, merged ranges (per-cell `row_spans` convention) and
//! column widths. Formula definitions are not stored in the IR, so formula
//! cells are written as their evaluated values.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::io::{Cursor, Write};

use pagella_ir::{Block, BlockKind, Document as IrDocument};

use crate::XlsxError;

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

#[derive(Default)]
struct Sheet {
    name: String,
    rows: Vec<Vec<String>>,
    widths: Vec<f64>,
    merges: Vec<(usize, usize, usize, usize)>,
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

fn worksheet_xml(sheet: &Sheet) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">",
    );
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
        out.push_str(&format!("<row r=\"{}\">", row_index + 1));
        for (col_index, value) in row.iter().enumerate() {
            if covered.contains(&(row_index, col_index)) {
                continue;
            }
            let reference = cell_ref(row_index, col_index);
            if value.is_empty() {
                out.push_str(&format!("<c r=\"{reference}\"/>"));
            } else if value
                .trim()
                .parse::<f64>()
                .is_ok_and(|number| number.is_finite())
            {
                out.push_str(&format!(
                    "<c r=\"{reference}\"><v>{}</v></c>",
                    escape_xml(value.trim())
                ));
            } else {
                out.push_str(&format!(
                    "<c r=\"{reference}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                    escape_xml(value)
                ));
            }
        }
        out.push_str("</row>");
    }
    out.push_str("</sheetData>");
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
    out.push_str("</worksheet>");
    out
}

/// Writes an IR document as a minimal XLSX package.
pub fn ir_to_xlsx(document: &IrDocument) -> Result<Vec<u8>, XlsxError> {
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
                sheets.push(Sheet {
                    name,
                    ..Sheet::default()
                });
                current = Some(sheets.len() - 1);
            }
            index = 1;
        }
        if current.is_none() {
            sheets.push(Sheet {
                name: format!("Sheet{}", page_index + 1),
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
                BlockKind::Image { .. } | BlockKind::Unknown => {
                    index += 1;
                }
            }
        }
    }
    if sheets.is_empty() {
        sheets.push(Sheet {
            name: "Sheet1".to_owned(),
            ..Sheet::default()
        });
    }
    let mut content_types = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>",
    );
    for index in 1..=sheets.len() {
        content_types.push_str(&format!(
            "<Override PartName=\"/xl/worksheets/sheet{index}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"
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
    workbook.push_str("</sheets></workbook>");
    let mut workbook_rels = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    );
    for index in 1..=sheets.len() {
        workbook_rels.push_str(&format!(
            "<Relationship Id=\"rId{index}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{index}.xml\"/>"
        ));
    }
    workbook_rels.push_str(&format!(
        "<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/></Relationships>",
        sheets.len() + 1
    ));
    let styles = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><fonts count=\"1\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts><fills count=\"1\"><fill><patternFill patternType=\"none\"/></fill></fills><borders count=\"1\"><border/></borders><cellXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellXfs></styleSheet>";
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
        for (index, sheet) in sheets.iter().enumerate() {
            write_part(
                &format!("xl/worksheets/sheet{}.xml", index + 1),
                worksheet_xml(sheet).as_bytes(),
            )?;
        }
        zip.finish()
            .map_err(|error| XlsxError::Write(error.to_string()))?;
    }
    Ok(cursor.into_inner())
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
