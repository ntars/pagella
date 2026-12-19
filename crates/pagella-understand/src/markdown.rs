//! Markdown export for OCR pages, optionally preserving block coordinates.

use crate::table_structure::recognize_table;
use crate::{OcrBlock, OcrBlockKind, OcrPage};

fn escape_cell(text: &str) -> String {
    text.replace('|', "\\|")
        .replace('\n', "<br>")
        .trim()
        .to_owned()
}

fn render_table(block: &OcrBlock, output: &mut String) {
    let table = recognize_table(&block.lines, 3.0);
    if table.rows == 0 || table.columns == 0 {
        output.push_str("<!-- empty table -->\n\n");
        return;
    }
    let mut grid = vec![vec![String::new(); table.columns]; table.rows];
    for cell in &table.cells {
        if cell.row < table.rows && cell.column < table.columns {
            grid[cell.row][cell.column] = escape_cell(&cell.text);
        }
    }
    output.push('|');
    if let Some(header_row) = grid.first() {
        for cell in header_row.iter().take(table.columns) {
            output.push(' ');
            output.push_str(cell);
            output.push_str(" |");
        }
    }
    output.push('\n');
    output.push('|');
    for _ in 0..table.columns {
        output.push_str(" --- |");
    }
    output.push('\n');
    for row in grid.iter().skip(1).take(table.rows.saturating_sub(1)) {
        output.push('|');
        for cell in row.iter().take(table.columns) {
            output.push(' ');
            output.push_str(cell);
            output.push_str(" |");
        }
        output.push('\n');
    }
    output.push('\n');
}

/// Converts OCR pages to Markdown.
///
/// Text blocks emit their lines, formula blocks emit `$...$`/`$$...$$`, images
/// emit Markdown image references, and table blocks emit pipe tables built from
/// recognized lines. When `include_coordinates` is true each block is followed
/// by an HTML comment containing its `x,y,width,height` bbox.
#[must_use]
pub fn ocr_to_markdown(pages: &[OcrPage], include_coordinates: bool) -> String {
    let mut output = String::new();
    for (page_index, page) in pages.iter().enumerate() {
        if pages.len() > 1 {
            output.push_str(&format!("<!-- page {} -->\n\n", page_index + 1));
        }
        for block in &page.blocks {
            match &block.kind {
                OcrBlockKind::Text => {
                    let text = block
                        .lines
                        .iter()
                        .map(|line| line.text.trim())
                        .filter(|line| !line.is_empty())
                        .collect::<Vec<_>>()
                        .join("\n\n");
                    if !text.is_empty() {
                        output.push_str(&text);
                        output.push_str("\n\n");
                    }
                }
                OcrBlockKind::Formula { text, display, .. } => {
                    if *display {
                        output.push_str("$$\n");
                        output.push_str(text.trim());
                        output.push_str("\n$$\n\n");
                    } else {
                        output.push('$');
                        output.push_str(text.trim());
                        output.push_str("$\n\n");
                    }
                }
                OcrBlockKind::Image { resource, alt } => {
                    let label = alt.clone().unwrap_or_default();
                    let target = resource.clone().unwrap_or_default();
                    output.push_str(&format!("![{}]({})\n\n", escape_cell(&label), target));
                }
                OcrBlockKind::Table { .. } => render_table(block, &mut output),
            }
            if include_coordinates {
                output.push_str(&format!(
                    "<!-- bbox: {},{},{},{} -->\n\n",
                    block.bbox.x, block.bbox.y, block.bbox.width, block.bbox.height
                ));
            }
        }
    }
    output.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OcrLine;
    use pagella_ir::Rect;

    fn line(text: &str, x: f64, y: f64) -> OcrLine {
        OcrLine {
            bbox: Rect::new(x, y, 40.0, 12.0),
            text: text.to_owned(),
            font_size: 12.0,
            ..OcrLine::default()
        }
    }

    #[test]
    fn exports_text_formula_image_and_coordinates() {
        let page = OcrPage {
            width: 595.0,
            height: 842.0,
            blocks: vec![
                OcrBlock {
                    bbox: Rect::new(10.0, 12.0, 100.0, 20.0),
                    kind: OcrBlockKind::Text,
                    lines: vec![line("Hello", 10.0, 12.0)],
                },
                OcrBlock {
                    bbox: Rect::new(10.0, 40.0, 100.0, 20.0),
                    kind: OcrBlockKind::Formula {
                        text: "a^2+b^2".to_owned(),
                        display: true,
                        source: pagella_ir::FormulaSource::Unknown,
                        raw: None,
                    },
                    lines: Vec::new(),
                },
                OcrBlock {
                    bbox: Rect::new(10.0, 70.0, 100.0, 20.0),
                    kind: OcrBlockKind::Image {
                        resource: Some("fig.png".to_owned()),
                        alt: Some("Figure".to_owned()),
                    },
                    lines: Vec::new(),
                },
            ],
        };
        let markdown = ocr_to_markdown(&[page], true);
        assert!(markdown.contains("Hello"));
        assert!(markdown.contains("$$\na^2+b^2\n$$"));
        assert!(markdown.contains("![Figure](fig.png)"));
        assert!(markdown.contains("<!-- bbox: 10,12,100,20 -->"));
        let plain = ocr_to_markdown(&[], false);
        assert!(plain.is_empty());
    }

    #[test]
    fn exports_table_as_markdown_pipe_table() {
        let page = OcrPage {
            width: 595.0,
            height: 842.0,
            blocks: vec![OcrBlock {
                bbox: Rect::new(10.0, 10.0, 200.0, 60.0),
                kind: OcrBlockKind::Table {
                    rows: 2,
                    columns: 2,
                },
                lines: vec![
                    line("名称", 10.0, 10.0),
                    line("数量", 120.0, 10.0),
                    line("苹果|梨", 10.0, 30.0),
                    line("2", 120.0, 30.0),
                ],
            }],
        };
        let markdown = ocr_to_markdown(&[page], false);
        assert!(markdown.contains("| 名称 | 数量 |"));
        assert!(markdown.contains("| --- | --- |"));
        assert!(markdown.contains("| 苹果\\|梨 | 2 |"));
        let raw = OcrPage {
            width: 595.0,
            height: 842.0,
            blocks: vec![OcrBlock {
                bbox: Rect::new(10.0, 10.0, 100.0, 20.0),
                kind: OcrBlockKind::Table {
                    rows: 1,
                    columns: 1,
                },
                lines: Vec::new(),
            }],
        };
        assert!(ocr_to_markdown(&[raw], false).contains("<!-- empty table -->"));
    }
}
