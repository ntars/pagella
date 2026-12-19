//! Simple OCR table-structure recognition from positioned text lines.

use crate::OcrLine;

/// One recognized table cell.
#[derive(Debug, Clone, PartialEq)]
pub struct RecognizedCell {
    /// Zero-based row index.
    pub row: usize,
    /// Zero-based column index.
    pub column: usize,
    /// Cell text.
    pub text: String,
    /// Cell bounding box from the source line.
    pub bbox: pagella_ir::Rect,
}

/// Recognized table geometry and cells.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecognizedTable {
    /// Number of rows.
    pub rows: usize,
    /// Number of columns (maximum cells in any row).
    pub columns: usize,
    /// Number of leading header rows (`1` when at least two rows exist).
    pub header_rows: usize,
    /// Recognized cells in row-major order.
    pub cells: Vec<RecognizedCell>,
}

fn row_center(line: &OcrLine) -> f64 {
    let y = if line.bbox.y.is_finite() {
        line.bbox.y
    } else {
        0.0
    };
    let height = if line.bbox.height.is_finite() {
        line.bbox.height.max(0.0)
    } else {
        0.0
    };
    y + height / 2.0
}

fn line_x(line: &OcrLine) -> f64 {
    if line.bbox.x.is_finite() {
        line.bbox.x
    } else {
        0.0
    }
}

/// Recognizes a regular table from OCR lines by clustering y centers into rows.
///
/// Lines within `y_tolerance` of the current row center belong to the same row;
/// each row is sorted left-to-right and assigned sequential column indexes.
/// Invalid/non-positive tolerances fall back to `3.0`. Empty or all-empty-text
/// input returns an empty table.
#[must_use]
pub fn recognize_table(lines: &[OcrLine], y_tolerance: f64) -> RecognizedTable {
    let tolerance = if y_tolerance.is_finite() && y_tolerance > 0.0 {
        y_tolerance
    } else {
        3.0
    };
    let mut usable: Vec<&OcrLine> = lines
        .iter()
        .filter(|line| !line.text.trim().is_empty())
        .collect();
    if usable.is_empty() {
        return RecognizedTable::default();
    }
    usable.sort_by(|left, right| row_center(left).total_cmp(&row_center(right)));
    let mut rows: Vec<Vec<&OcrLine>> = Vec::new();
    let mut current_row: Vec<&OcrLine> = Vec::new();
    let mut current_center = row_center(usable[0]);
    for line in usable {
        let center = row_center(line);
        if current_row.is_empty() || (center - current_center).abs() <= tolerance {
            if current_row.is_empty() {
                current_center = center;
            } else {
                let count = current_row.len() as f64;
                current_center = (current_center * (count - 1.0) + center) / count;
            }
            current_row.push(line);
        } else {
            rows.push(std::mem::take(&mut current_row));
            current_center = center;
            current_row.push(line);
        }
    }
    if !current_row.is_empty() {
        rows.push(current_row);
    }
    let mut cells = Vec::new();
    let mut columns = 0usize;
    for (row_index, mut row) in rows.into_iter().enumerate() {
        row.sort_by(|left, right| line_x(left).total_cmp(&line_x(right)));
        columns = columns.max(row.len());
        for (column_index, line) in row.into_iter().enumerate() {
            cells.push(RecognizedCell {
                row: row_index,
                column: column_index,
                text: line.text.trim().to_owned(),
                bbox: line.bbox,
            });
        }
    }
    let row_count = cells.iter().map(|cell| cell.row + 1).max().unwrap_or(0);
    RecognizedTable {
        rows: row_count,
        columns,
        header_rows: usize::from(row_count >= 2),
        cells,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pagella_ir::Rect;

    fn line(text: &str, x: f64, y: f64) -> OcrLine {
        OcrLine {
            bbox: Rect::new(x, y, 60.0, 12.0),
            text: text.to_owned(),
            font_size: 12.0,
            ..OcrLine::default()
        }
    }

    #[test]
    fn recognizes_header_and_data_rows_from_unordered_lines() {
        let lines = vec![
            line("30", 220.0, 101.0),
            line("年龄", 220.0, 10.0),
            line("张三", 20.0, 100.0),
            line("姓名", 20.0, 11.0),
        ];
        let table = recognize_table(&lines, 2.0);
        assert_eq!(table.rows, 2);
        assert_eq!(table.columns, 2);
        assert_eq!(table.header_rows, 1);
        let texts: Vec<(&str, usize, usize)> = table
            .cells
            .iter()
            .map(|cell| (cell.text.as_str(), cell.row, cell.column))
            .collect();
        assert_eq!(
            texts,
            vec![("姓名", 0, 0), ("年龄", 0, 1), ("张三", 1, 0), ("30", 1, 1)]
        );
    }

    #[test]
    fn handles_empty_input_ragged_rows_and_invalid_tolerance() {
        assert_eq!(recognize_table(&[], 3.0), RecognizedTable::default());
        let lines = vec![
            line("A", 10.0, 10.0),
            line("B", 80.0, 10.0),
            line("C", 10.0, 40.0),
        ];
        let table = recognize_table(&lines, f64::NAN);
        assert_eq!(table.rows, 2);
        assert_eq!(table.columns, 2);
        assert_eq!(table.cells.len(), 3);
        let ignored = vec![line("   ", 0.0, 0.0)];
        assert_eq!(recognize_table(&ignored, 3.0), RecognizedTable::default());
    }
}

/// Recognized cell with inferred row/column span counts.
#[derive(Debug, Clone, PartialEq)]
pub struct RecognizedSpanCell {
    /// Zero-based row index.
    pub row: usize,
    /// Zero-based column index.
    pub column: usize,
    /// Number of rows covered (at least 1).
    pub row_span: usize,
    /// Number of columns covered (at least 1).
    pub column_span: usize,
    /// Cell text.
    pub text: String,
}

/// Recognized table including inferred spans.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableWithSpans {
    /// Number of rows.
    pub rows: usize,
    /// Number of columns.
    pub columns: usize,
    /// Number of leading header rows.
    pub header_rows: usize,
    /// Cells with span counts in row-major order.
    pub cells: Vec<RecognizedSpanCell>,
}

fn median_positive(values: impl Iterator<Item = f64>) -> Option<f64> {
    let mut values: Vec<f64> = values
        .filter(|value| value.is_finite() && *value > 0.0)
        .collect();
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    Some(values[values.len() / 2])
}

/// Recognizes a table and infers merge spans from cell bounding boxes.
///
/// Cell widths and heights are compared with the median cell dimensions to
/// derive `column_span` and `row_span`; spans are clamped to the table bounds.
/// Empty or degenerate tables return an empty result.
#[must_use]
pub fn recognize_table_with_spans(lines: &[crate::OcrLine], y_tolerance: f64) -> TableWithSpans {
    let table = recognize_table(lines, y_tolerance);
    let typical_width = median_positive(table.cells.iter().map(|cell| cell.bbox.width));
    let typical_height = median_positive(table.cells.iter().map(|cell| cell.bbox.height));
    let cells = table
        .cells
        .iter()
        .map(|cell| {
            let column_span = typical_width
                .map(|width| (cell.bbox.width / width).round() as usize)
                .unwrap_or(1)
                .clamp(1, table.columns.saturating_sub(cell.column).max(1));
            let row_span = typical_height
                .map(|height| (cell.bbox.height / height).round() as usize)
                .unwrap_or(1)
                .clamp(1, table.rows.saturating_sub(cell.row).max(1));
            RecognizedSpanCell {
                row: cell.row,
                column: cell.column,
                row_span,
                column_span,
                text: cell.text.clone(),
            }
        })
        .collect();
    TableWithSpans {
        rows: table.rows,
        columns: table.columns,
        header_rows: table.header_rows,
        cells,
    }
}

#[cfg(test)]
mod span_tests {
    use super::*;
    use crate::OcrLine;
    use pagella_ir::Rect;

    fn line(text: &str, x: f64, y: f64, width: f64, height: f64) -> OcrLine {
        OcrLine {
            bbox: Rect::new(x, y, width, height),
            text: text.to_owned(),
            ..OcrLine::default()
        }
    }

    #[test]
    fn infers_column_and_row_spans_from_bbox_dimensions() {
        let lines = vec![
            line("A", 0.0, 0.0, 100.0, 12.0),
            line("B", 110.0, 0.0, 100.0, 12.0),
            line("merged", 0.0, 30.0, 210.0, 12.0),
            line("tall", 110.0, 60.0, 100.0, 36.0),
        ];
        let table = recognize_table_with_spans(&lines, 3.0);
        assert_eq!(table.rows, 3);
        assert_eq!(table.columns, 2);
        assert_eq!(table.cells[2].column_span, 2);
        assert_eq!(table.cells[2].row_span, 1);
        assert_eq!(table.cells[3].row_span, 1);
        let tall_lines = vec![
            line("A", 0.0, 0.0, 100.0, 12.0),
            line("B", 110.0, 0.0, 100.0, 12.0),
            line("C", 0.0, 30.0, 100.0, 12.0),
            line("D", 110.0, 30.0, 100.0, 12.0),
            line("vertical", 0.0, 60.0, 100.0, 36.0),
            line("E", 110.0, 100.0, 100.0, 12.0),
        ];
        let tall = recognize_table_with_spans(&tall_lines, 3.0);
        assert_eq!(tall.rows, 4);
        assert!(tall.cells.iter().any(|cell| cell.row_span >= 2));
    }

    #[test]
    fn empty_input_has_no_spans() {
        let table = recognize_table_with_spans(&[], 3.0);
        assert_eq!(table.rows, 0);
        assert_eq!(table.columns, 0);
        assert!(table.cells.is_empty());
    }
}

/// Converts recognized table cells into plain-text OCR blocks.
///
/// Source OCR lines with matching trimmed text are reused (including their
/// font/style); otherwise a synthetic line is created in the corresponding
/// grid cell. The returned blocks can be fed through `ocr_to_ir` to expose
/// table cell text as IR text blocks.
#[must_use]
pub fn table_cells_to_ocr_blocks(block: &crate::OcrBlock) -> Vec<crate::OcrBlock> {
    let table = recognize_table(&block.lines, 3.0);
    if table.cells.is_empty() {
        return Vec::new();
    }
    let columns = table.columns.max(1);
    let rows = table.rows.max(1);
    let cell_width = if block.bbox.width.is_finite() {
        block.bbox.width.max(0.0) / columns as f64
    } else {
        0.0
    };
    let cell_height = if block.bbox.height.is_finite() {
        block.bbox.height.max(0.0) / rows as f64
    } else {
        0.0
    };
    let mut used = vec![false; block.lines.len()];
    table
        .cells
        .iter()
        .map(|cell| {
            let source = block
                .lines
                .iter()
                .enumerate()
                .find(|(index, line)| !used[*index] && line.text.trim() == cell.text);
            let line = match source {
                Some((index, line)) => {
                    used[index] = true;
                    let mut line = line.clone();
                    line.bbox = cell.bbox;
                    line
                }
                None => crate::OcrLine {
                    bbox: pagella_ir::Rect::new(
                        block.bbox.x + cell.column as f64 * cell_width,
                        block.bbox.y + cell.row as f64 * cell_height,
                        cell_width,
                        cell_height,
                    ),
                    text: cell.text.clone(),
                    font_size: 12.0,
                    ..crate::OcrLine::default()
                },
            };
            crate::OcrBlock {
                bbox: line.bbox,
                kind: crate::OcrBlockKind::Text,
                lines: vec![line],
            }
        })
        .collect()
}

#[cfg(test)]
mod cell_block_tests {
    use super::*;
    use crate::{OcrBlock, OcrBlockKind, OcrLine, OcrPage};
    use pagella_ir::Rect;

    #[test]
    fn table_cells_become_ir_text_blocks() {
        let page = OcrPage {
            width: 200.0,
            height: 100.0,
            blocks: vec![OcrBlock {
                bbox: Rect::new(10.0, 10.0, 180.0, 40.0),
                kind: OcrBlockKind::Table {
                    rows: 1,
                    columns: 2,
                },
                lines: vec![
                    OcrLine {
                        bbox: Rect::new(10.0, 10.0, 80.0, 12.0),
                        text: "A".to_owned(),
                        font_name: Some("CellFont".to_owned()),
                        ..OcrLine::default()
                    },
                    OcrLine {
                        bbox: Rect::new(100.0, 10.0, 80.0, 12.0),
                        text: "B".to_owned(),
                        ..OcrLine::default()
                    },
                ],
            }],
        };
        let cells = table_cells_to_ocr_blocks(&page.blocks[0]);
        assert_eq!(cells.len(), 2);
        assert_eq!(cells[0].lines[0].font_name.as_deref(), Some("CellFont"));
        let ir = crate::ocr_to_ir(&[page]);
        let texts: Vec<String> = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                pagella_ir::BlockKind::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec!["A".to_owned(), "B".to_owned()]);
    }
}
