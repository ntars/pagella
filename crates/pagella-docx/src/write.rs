//! Minimal WordprocessingML writer for Pagella IR documents.

use std::io::{Cursor, Write};

use pagella_ir::{Block, BlockKind, Document as IrDocument};

use crate::DocxError;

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

const BORDERS: &str = "<w:tblBorders><w:top w:val=\"single\" w:sz=\"4\"/><w:left w:val=\"single\" w:sz=\"4\"/><w:bottom w:val=\"single\" w:sz=\"4\"/><w:right w:val=\"single\" w:sz=\"4\"/><w:insideH w:val=\"single\" w:sz=\"4\"/><w:insideV w:val=\"single\" w:sz=\"4\"/></w:tblBorders>";

fn paragraph(text: &str) -> String {
    format!(
        "<w:p><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
        escape_xml(text)
    )
}

/// Collects cell texts for a table from the consecutive `Text` blocks that
/// follow it, returning `(cells, consumed_blocks)`.
///
/// Two producer conventions are recognised:
/// * spreadsheet-style rows: `rows` text blocks whose `\t`-separated fields
///   match `columns`;
/// * cell-style (DOCX/EPUB): one text block per non-empty cell in row-major
///   order, skipping vertical-merge continuation cells.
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
    let tab_rows = available.len() <= rows
        && available
            .iter()
            .all(|text| text.split('\t').count() == columns)
        && (available.len() == rows || available.iter().all(|text| text.contains('\t')));
    if tab_rows {
        let start = rows - available.len();
        for (offset, text) in available.iter().enumerate() {
            for (column, field) in text.split('\t').enumerate().take(columns) {
                cells[start + offset][column] = field.to_owned();
            }
        }
        return (cells, available.len());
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

fn table(
    rows: usize,
    columns: usize,
    row_spans: &[usize],
    widths: &[f64],
    cells: &[Vec<String>],
) -> String {
    let grid: String = (0..columns)
        .map(|index| {
            let width = widths
                .get(index)
                .copied()
                .unwrap_or(1440.0)
                .max(0.0)
                .round() as u64;
            format!("<w:gridCol w:w=\"{width}\"/>")
        })
        .collect();
    let mut body = String::new();
    let mut cell_index = 0usize;
    for row in 0..rows {
        body.push_str("<w:tr>");
        for column in 0..columns {
            let span = row_spans.get(cell_index).copied().unwrap_or(1);
            let is_continuation = span == 0;
            body.push_str("<w:tc><w:tcPr>");
            if span > 1 {
                body.push_str("<w:vMerge w:val=\"restart\"/>");
            } else if is_continuation {
                body.push_str("<w:vMerge/>");
            }
            let width = widths
                .get(column)
                .copied()
                .unwrap_or(1440.0)
                .max(0.0)
                .round() as u64;
            body.push_str(&format!("<w:tcW w:w=\"{width}\" w:type=\"dxa\"/>"));
            body.push_str("</w:tcPr>");
            if !is_continuation {
                let text = cells
                    .get(row)
                    .and_then(|row_cells| row_cells.get(column))
                    .map_or("", String::as_str);
                if text.is_empty() {
                    body.push_str("<w:p/>");
                } else {
                    body.push_str(&paragraph(text));
                }
            }
            body.push_str("</w:tc>");
            cell_index += 1;
        }
        body.push_str("</w:tr>");
    }
    format!(
        "<w:tbl><w:tblPr>{BORDERS}<w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>{grid}</w:tblGrid>{body}</w:tbl>"
    )
}

/// Builds `word/document.xml` from an IR document.
#[must_use]
pub fn ir_to_document_xml(document: &IrDocument) -> String {
    let mut body = String::new();
    for page in &document.pages {
        let blocks = &page.blocks;
        let mut index = 0usize;
        while index < blocks.len() {
            let block = &blocks[index];
            match &block.kind {
                BlockKind::Text(text) => {
                    if !text.is_empty() {
                        body.push_str(&paragraph(text));
                    }
                    index += 1;
                }
                BlockKind::Table {
                    rows,
                    columns,
                    row_spans,
                    column_widths,
                } => {
                    if *rows > 0 && *columns > 0 {
                        let (cells, consumed) =
                            table_cell_texts(&blocks[index + 1..], *rows, *columns, row_spans);
                        body.push_str(&table(*rows, *columns, row_spans, column_widths, &cells));
                        index += 1 + consumed;
                    } else {
                        index += 1;
                    }
                }
                BlockKind::Formula(node) => {
                    body.push_str(&paragraph(&format!("${}$", node.text)));
                    index += 1;
                }
                BlockKind::Image { .. } | BlockKind::Unknown => {
                    index += 1;
                }
            }
        }
    }
    if body.is_empty() {
        body.push_str(&paragraph(""));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{body}<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/></w:sectPr></w:body></w:document>"
    )
}

const CONTENT_TYPES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>";
const ROOT_RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>";
const DOCUMENT_RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"/>";

/// Writes an IR document as a minimal DOCX package with paragraph, table and
/// formula content. Images and advanced styles are not emitted yet.
pub fn ir_to_docx(document: &IrDocument) -> Result<Vec<u8>, DocxError> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, content) in [
            ("[Content_Types].xml", CONTENT_TYPES),
            ("_rels/.rels", ROOT_RELS),
            ("word/_rels/document.xml.rels", DOCUMENT_RELS),
        ] {
            zip.start_file(name, options)
                .map_err(|error| DocxError::Write(error.to_string()))?;
            zip.write_all(content.as_bytes())
                .map_err(|error| DocxError::Write(error.to_string()))?;
        }
        zip.start_file("word/document.xml", options)
            .map_err(|error| DocxError::Write(error.to_string()))?;
        zip.write_all(ir_to_document_xml(document).as_bytes())
            .map_err(|error| DocxError::Write(error.to_string()))?;
        zip.finish()
            .map_err(|error| DocxError::Write(error.to_string()))?;
    }
    Ok(cursor.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pagella_ir::{Block, Document as IrDocument, FormulaNode, Page, Rect};
    use std::io::Read;

    fn docx_document() -> IrDocument {
        IrDocument {
            annotations: Vec::new(),
            resources: Vec::new(),
            pages: vec![Page {
                reading_order: Vec::new(),
                width: 595.0,
                height: 842.0,
                blocks: vec![
                    Block {
                        bbox: Rect::default(),
                        kind: BlockKind::Text("中文 <test> & 正文".to_owned()),
                        lines: Vec::new(),
                        reading_order: 0,
                    },
                    Block {
                        bbox: Rect::default(),
                        kind: BlockKind::Table {
                            rows: 2,
                            columns: 2,
                            row_spans: vec![2, 1, 0, 1],
                            column_widths: vec![2160.0, 4320.0],
                        },
                        lines: Vec::new(),
                        reading_order: 1,
                    },
                    Block {
                        bbox: Rect::default(),
                        kind: BlockKind::Formula(FormulaNode {
                            text: "x+1".to_owned(),
                            ..Default::default()
                        }),
                        lines: Vec::new(),
                        reading_order: 2,
                    },
                ],
            }],
            source_format: pagella_ir::source::SourceFormat::Unknown,
            losses: pagella_ir::source::ConversionLoss::default(),
        }
    }

    #[test]
    fn writes_document_xml_with_escaped_text_table_and_formula() {
        let xml = ir_to_document_xml(&docx_document());
        assert!(xml.contains("中文 &lt;test&gt; &amp; 正文"));
        assert!(xml.contains("<w:tblBorders>"));
        assert!(xml.contains("<w:gridCol w:w=\"2160\"/>"));
        assert!(xml.contains("<w:vMerge w:val=\"restart\"/>"));
        assert!(xml.contains("<w:vMerge/>"));
        assert!(xml.contains("$x+1$"));
    }

    #[test]
    fn written_docx_round_trips_through_reader() {
        let bytes = ir_to_docx(&docx_document()).expect("write docx");
        let (round_trip, warnings) =
            crate::docx_to_ir_with_warnings(&bytes).expect("read written docx");
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
        let texts: Vec<&str> = round_trip
            .pages
            .iter()
            .flat_map(|page| page.blocks.iter())
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(texts.contains(&"中文 <test> & 正文"));
        assert!(round_trip.pages[0].blocks.iter().any(|block| matches!(
            block.kind,
            BlockKind::Table {
                rows: 2,
                columns: 2,
                ..
            }
        )));
    }

    #[test]
    fn writes_readable_docx_package() {
        let bytes = ir_to_docx(&docx_document()).expect("write docx");
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("open docx");
        let mut xml = String::new();
        archive
            .by_name("word/document.xml")
            .expect("document part")
            .read_to_string(&mut xml)
            .expect("read document part");
        assert!(xml.contains("<w:tbl>"));
        assert!(archive.by_name("[Content_Types].xml").is_ok());
        assert!(archive.by_name("_rels/.rels").is_ok());
    }

    fn text_block_for_table(text: &str, order: u32) -> Block {
        Block {
            bbox: Rect::default(),
            kind: BlockKind::Text(text.to_owned()),
            lines: Vec::new(),
            reading_order: order,
        }
    }

    fn table_document(
        rows: usize,
        columns: usize,
        row_spans: Vec<usize>,
        following: Vec<&str>,
    ) -> IrDocument {
        let mut blocks = vec![Block {
            bbox: Rect::default(),
            kind: BlockKind::Table {
                rows,
                columns,
                row_spans,
                column_widths: vec![1440.0; columns],
            },
            lines: Vec::new(),
            reading_order: 0,
        }];
        for (index, text) in following.into_iter().enumerate() {
            blocks.push(text_block_for_table(text, index as u32 + 1));
        }
        IrDocument {
            annotations: Vec::new(),
            resources: Vec::new(),
            pages: vec![Page {
                reading_order: (0..blocks.len() as u32).collect(),
                width: 595.0,
                height: 842.0,
                blocks,
            }],
            source_format: pagella_ir::source::SourceFormat::Unknown,
            losses: pagella_ir::source::ConversionLoss::default(),
        }
    }

    #[test]
    fn table_cells_come_from_following_text_blocks_without_placeholders() {
        // 2x2 table with a vertical merge in the first column: the reader
        // emits one text block per non-empty cell in row-major order.
        let doc = table_document(
            2,
            2,
            vec![1, 1, 0, 1],
            vec!["\u{7532}", "\u{4E59}", "\u{4E19}"],
        );
        let xml = ir_to_document_xml(&doc);
        assert!(!xml.contains("R0C0"), "placeholder leaked: {xml}");
        assert!(!xml.contains("R0C1"), "placeholder leaked: {xml}");
        assert!(xml.contains("<w:t xml:space=\"preserve\">\u{7532}</w:t>"));
        assert!(xml.contains("<w:t xml:space=\"preserve\">\u{4E59}</w:t>"));
        assert!(xml.contains("<w:t xml:space=\"preserve\">\u{4E19}</w:t>"));
        for token in ["\u{7532}", "\u{4E59}", "\u{4E19}"] {
            assert_eq!(
                xml.matches(token).count(),
                1,
                "cell text {token} must not be duplicated outside the table: {xml}"
            );
        }
        let table_xml = xml
            .split_once("<w:tbl>")
            .and_then(|(_, rest)| rest.split_once("</w:tbl>"))
            .map(|(table, _)| table)
            .expect("table element");
        for token in ["\u{7532}", "\u{4E59}", "\u{4E19}"] {
            assert!(table_xml.contains(token), "{token} must sit inside <w:tbl>");
        }
        // The vertical merge continuation cell stays empty and marked.
        assert!(table_xml.contains("<w:vMerge/>"));
        let (round_trip, warnings) =
            crate::docx_to_ir_with_warnings(&ir_to_docx(&doc).expect("write docx"))
                .expect("read written docx");
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
        let texts: Vec<String> = round_trip.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            texts,
            vec![
                "\u{7532}".to_owned(),
                "\u{4E59}".to_owned(),
                "\u{4E19}".to_owned()
            ]
        );
    }

    #[test]
    fn table_cells_support_tab_separated_row_texts() {
        let doc = table_document(2, 2, vec![1, 1, 1, 1], vec!["A1\tB1", "A2\tB2"]);
        let xml = ir_to_document_xml(&doc);
        assert!(!xml.contains("R0C0"), "placeholder leaked: {xml}");
        assert!(
            !xml.contains("\t"),
            "tab row text must be split into cells: {xml}"
        );
        for token in ["A1", "B1", "A2", "B2"] {
            assert_eq!(
                xml.matches(token).count(),
                1,
                "cell text {token} must appear exactly once: {xml}"
            );
        }
        let table_xml = xml
            .split_once("<w:tbl>")
            .and_then(|(_, rest)| rest.split_once("</w:tbl>"))
            .map(|(table, _)| table)
            .expect("table element");
        for token in ["A1", "B1", "A2", "B2"] {
            assert!(table_xml.contains(token), "{token} must sit inside <w:tbl>");
        }
    }

    #[test]
    fn table_writer_preserves_realistic_docx_cells() {
        let source = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../corpus/realistic/docx/real-01.docx"
        ))
        .expect("read realistic docx");
        let ir = crate::docx_to_ir(&source).expect("parse realistic docx");
        let written = ir_to_docx(&ir).expect("write realistic docx");
        let (xml, _) = {
            let mut archive = zip::ZipArchive::new(Cursor::new(written.clone())).expect("zip");
            let mut xml = String::new();
            use std::io::Read;
            archive
                .by_name("word/document.xml")
                .expect("document.xml")
                .read_to_string(&mut xml)
                .expect("read document.xml");
            (xml, ())
        };
        assert!(!xml.contains("R0C0"), "placeholder leaked: {xml}");
        assert!(!xml.contains("R3C3"), "placeholder leaked: {xml}");
        let table_xml = xml
            .split_once("<w:tbl>")
            .and_then(|(_, rest)| rest.split_once("</w:tbl>"))
            .map(|(table, _)| table)
            .expect("table element");
        for token in [
            "\u{5E8F}\u{53F7}",
            "\u{4E8B}\u{9879}",
            "\u{5B8C}\u{6210}\u{65F6}\u{95F4}",
            "\u{4E8B}\u{9879} 1",
        ] {
            assert!(
                table_xml.contains(token),
                "realistic cell {token} missing from table: {table_xml}"
            );
        }
        assert_eq!(
            xml.matches("\u{5E8F}\u{53F7}").count(),
            1,
            "cell text duplicated: {xml}"
        );
        let (round_trip, _) = crate::docx_to_ir_with_warnings(&written).expect("read back");
        let texts: Vec<&str> = round_trip.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(texts.contains(&"\u{5E8F}\u{53F7}"), "texts: {texts:?}");
        assert!(texts.contains(&"\u{4E8B}\u{9879} 1"), "texts: {texts:?}");
    }
}
