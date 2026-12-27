//! Native table cell model for OCR/layout recognition (W-05).
//!
//! Adds explicit cell fields (`row`, `column`, `row_span`, `column_span`,
//! `text`, `bbox`) on top of the heuristic grid detection, and provides
//! accuracy scoring against a truth model.

#![forbid(unsafe_code)]

use crate::table_structure::recognize_table_with_spans;
use crate::{OcrLine, OcrPage};
use pagella_ir::Rect;

/// One recognized table cell.
#[derive(Debug, Clone, PartialEq)]
pub struct TableCell {
    /// Zero-based row index.
    pub row: usize,
    /// Zero-based column index.
    pub column: usize,
    /// Row span (>= 1).
    pub row_span: usize,
    /// Column span (>= 1).
    pub column_span: usize,
    /// Cell text.
    pub text: String,
    /// Cell bounding box.
    pub bbox: Rect,
}

/// Recognized table with native cells and column widths.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableModel {
    /// Row count.
    pub rows: usize,
    /// Column count.
    pub columns: usize,
    /// Header row count.
    pub header_rows: usize,
    /// Cells in reading order.
    pub cells: Vec<TableCell>,
    /// Column widths inferred from cell boxes.
    pub column_widths: Vec<f64>,
}

impl TableModel {
    /// Cell count.
    #[must_use]
    pub fn cell_count(&self) -> usize {
        self.cells.len()
    }

    /// Fraction of truth cells (by row/column/text and span) reproduced.
    #[must_use]
    pub fn cell_accuracy(&self, truth: &TableModel) -> f64 {
        if truth.cells.is_empty() {
            return if self.cells.is_empty() { 1.0 } else { 0.0 };
        }
        let mut matched = 0usize;
        for expected in &truth.cells {
            if self.cells.iter().any(|cell| {
                cell.row == expected.row
                    && cell.column == expected.column
                    && cell.row_span == expected.row_span
                    && cell.column_span == expected.column_span
                    && cell.text.trim() == expected.text.trim()
            }) {
                matched += 1;
            }
        }
        matched as f64 / truth.cells.len() as f64
    }

    /// Flattened per-row span list for IR `Table.row_spans` (0 marks a
    /// continuation cell covered by a vertical span above it).
    #[must_use]
    pub fn ir_row_spans(&self) -> Vec<usize> {
        let mut grid = vec![0usize; self.rows.saturating_mul(self.columns)];
        let mut covered = vec![false; grid.len()];
        for cell in &self.cells {
            for dr in 0..cell.row_span.max(1) {
                let row = cell.row + dr;
                if row >= self.rows {
                    break;
                }
                for dc in 0..cell.column_span.max(1) {
                    let column = cell.column + dc;
                    if column >= self.columns {
                        break;
                    }
                    let index = row * self.columns + column;
                    if dr == 0 && dc == 0 {
                        grid[index] = cell.row_span.max(1);
                    } else if dr > 0 {
                        covered[index] = true;
                    }
                }
            }
        }
        for (slot, is_covered) in grid.iter_mut().zip(covered.iter()) {
            if *is_covered {
                *slot = 0;
            }
        }
        grid
    }
}

/// Recognizes a native [`TableModel`] from OCR lines.
#[must_use]
pub fn recognize_table_model(lines: &[OcrLine], y_tolerance: f64) -> TableModel {
    let spans = recognize_table_with_spans(lines, y_tolerance);
    let mut cells = Vec::with_capacity(spans.cells.len());
    let mut column_widths = vec![0.0f64; spans.columns];
    // Recompute per-cell bbox by matching text back to the OCR lines.
    for cell in &spans.cells {
        let bbox = lines
            .iter()
            .find(|line| line.text.trim() == cell.text.trim())
            .map(|line| line.bbox)
            .unwrap_or_default();
        if cell.column < column_widths.len() && cell.column_span == 1 {
            column_widths[cell.column] = column_widths[cell.column].max(bbox.width);
        }
        cells.push(TableCell {
            row: cell.row,
            column: cell.column,
            row_span: cell.row_span,
            column_span: cell.column_span,
            text: cell.text.clone(),
            bbox,
        });
    }
    TableModel {
        rows: spans.rows,
        columns: spans.columns,
        header_rows: spans.header_rows,
        cells,
        column_widths,
    }
}

/// Aggregates table models across all table blocks of an OCR page.
#[must_use]
pub fn page_table_models(page: &OcrPage) -> Vec<TableModel> {
    page.blocks
        .iter()
        .filter(|block| matches!(block.kind, crate::OcrBlockKind::Table { .. }))
        .map(|block| recognize_table_model(&block.lines, 3.0))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OcrLine;

    fn line(text: &str, x: f64, y: f64, w: f64) -> OcrLine {
        OcrLine {
            bbox: Rect::new(x, y, w, 12.0),
            text: text.to_owned(),
            ..OcrLine::default()
        }
    }

    #[test]
    fn recognizes_cells_with_spans_and_widths() {
        let lines = vec![
            line("A", 0.0, 0.0, 100.0),
            line("B", 110.0, 0.0, 100.0),
            line("C", 0.0, 30.0, 100.0),
            line("D", 110.0, 30.0, 100.0),
            line("merged", 0.0, 60.0, 210.0),
        ];
        let model = recognize_table_model(&lines, 3.0);
        assert_eq!(model.rows, 3);
        assert_eq!(model.columns, 2);
        assert_eq!(model.cells.len(), 5);
        let merged = model
            .cells
            .iter()
            .find(|c| c.text == "merged")
            .expect("merged");
        assert_eq!(merged.column_span, 2);
        assert!(model.column_widths[0] >= 100.0);
        let truth = model.clone();
        assert_eq!(model.cell_accuracy(&truth), 1.0);
        let wrong = TableModel::default();
        assert_eq!(wrong.cell_accuracy(&truth), 0.0);
        let spans = model.ir_row_spans();
        assert_eq!(spans.len(), 6);
    }

    #[test]
    fn row_spans_mark_vertical_continuations_with_zero() {
        let model = TableModel {
            rows: 2,
            columns: 2,
            header_rows: 0,
            cells: vec![
                TableCell {
                    row: 0,
                    column: 0,
                    row_span: 2,
                    column_span: 1,
                    text: "tall".to_owned(),
                    bbox: Rect::default(),
                },
                TableCell {
                    row: 0,
                    column: 1,
                    row_span: 1,
                    column_span: 1,
                    text: "a".to_owned(),
                    bbox: Rect::default(),
                },
                TableCell {
                    row: 1,
                    column: 1,
                    row_span: 1,
                    column_span: 1,
                    text: "b".to_owned(),
                    bbox: Rect::default(),
                },
            ],
            column_widths: vec![100.0, 100.0],
        };
        let spans = model.ir_row_spans();
        assert_eq!(spans, vec![2, 1, 0, 1]);
    }
}
