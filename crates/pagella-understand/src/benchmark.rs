//! OCR benchmark metrics (text edit distance, table cells, formula exact match,
//! and throughput) suitable for OmniDocBench-style evaluation fixtures.

use crate::table_structure::recognize_table;
use crate::{OcrBlockKind, OcrPage};

/// Aggregated OCR evaluation metrics.
#[derive(Debug, Clone, PartialEq)]
pub struct OcrBenchmark {
    /// Character error rate (`0.0` is perfect).
    pub text_cer: f64,
    /// Character accuracy (`1.0 - CER`, clamped to `[0, 1]`).
    pub text_accuracy: f64,
    /// Exact cell-position accuracy across paired table blocks.
    pub table_cell_accuracy: f64,
    /// Exact formula text match fraction.
    pub formula_exact_match: f64,
    /// Evaluated page count.
    pub pages: usize,
    /// Throughput in pages per second (`0.0` for non-positive elapsed time).
    pub pages_per_second: f64,
}

fn char_distance(left: &[char], right: &[char]) -> usize {
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    let mut current = vec![0usize; right.len() + 1];
    for (i, &lch) in left.iter().enumerate() {
        current[0] = i + 1;
        for (j, &rch) in right.iter().enumerate() {
            let cost = usize::from(lch != rch);
            current[j + 1] = (previous[j + 1] + 1)
                .min(current[j] + 1)
                .min(previous[j] + cost);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[right.len()]
}

/// Computes character error rate against a reference string.
///
/// Empty reference + empty prediction yields `0.0`; empty reference with
/// non-empty prediction yields `1.0`.
#[must_use]
pub fn character_error_rate(predicted: &str, reference: &str) -> f64 {
    let predicted_chars: Vec<char> = predicted.chars().collect();
    let reference_chars: Vec<char> = reference.chars().collect();
    if reference_chars.is_empty() {
        return if predicted_chars.is_empty() { 0.0 } else { 1.0 };
    }
    char_distance(&predicted_chars, &reference_chars) as f64 / reference_chars.len() as f64
}

fn page_text(page: &OcrPage) -> String {
    let mut parts = Vec::new();
    for block in &page.blocks {
        match &block.kind {
            OcrBlockKind::Text | OcrBlockKind::Table { .. } => {
                for line in &block.lines {
                    let text = line.text.trim();
                    if !text.is_empty() {
                        parts.push(text.to_owned());
                    }
                }
            }
            OcrBlockKind::Formula { text, .. } => {
                let text = text.trim();
                if !text.is_empty() {
                    parts.push(text.to_owned());
                }
            }
            OcrBlockKind::Image { alt, .. } => {
                if let Some(alt) = alt.as_deref().map(str::trim).filter(|alt| !alt.is_empty()) {
                    parts.push(alt.to_owned());
                }
            }
        }
    }
    parts.join("\n")
}

fn table_cells(table: &crate::table_structure::RecognizedTable) -> Vec<String> {
    let mut grid = vec![String::new(); table.rows * table.columns];
    for cell in &table.cells {
        if cell.row < table.rows && cell.column < table.columns {
            grid[cell.row * table.columns + cell.column] = cell.text.trim().to_owned();
        }
    }
    grid
}

fn table_accuracy(predicted: &[OcrPage], reference: &[OcrPage]) -> f64 {
    let mut matched = 0usize;
    let mut total = 0usize;
    for (pred_page, ref_page) in predicted.iter().zip(reference) {
        let pred_tables: Vec<_> = pred_page
            .blocks
            .iter()
            .filter_map(|block| match block.kind {
                OcrBlockKind::Table { .. } => Some(recognize_table(&block.lines, 3.0)),
                _ => None,
            })
            .collect();
        let ref_tables: Vec<_> = ref_page
            .blocks
            .iter()
            .filter_map(|block| match block.kind {
                OcrBlockKind::Table { .. } => Some(recognize_table(&block.lines, 3.0)),
                _ => None,
            })
            .collect();
        let table_count = pred_tables.len().max(ref_tables.len());
        for index in 0..table_count {
            let pred_cells = pred_tables.get(index).map(table_cells).unwrap_or_default();
            let ref_cells = ref_tables.get(index).map(table_cells).unwrap_or_default();
            let cells = pred_cells.len().max(ref_cells.len());
            for cell in 0..cells {
                total += 1;
                if pred_cells.get(cell) == ref_cells.get(cell)
                    && pred_cells.get(cell).is_some_and(|text| !text.is_empty())
                {
                    matched += 1;
                }
            }
        }
    }
    if total == 0 {
        1.0
    } else {
        matched as f64 / total as f64
    }
}

fn formula_accuracy(predicted: &[OcrPage], reference: &[OcrPage]) -> f64 {
    let mut matched = 0usize;
    let mut total = 0usize;
    for (pred_page, ref_page) in predicted.iter().zip(reference) {
        let pred_formulas: Vec<String> = pred_page
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                OcrBlockKind::Formula { text, .. } => {
                    Some(text.split_whitespace().collect::<String>())
                }
                _ => None,
            })
            .collect();
        let ref_formulas: Vec<String> = ref_page
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                OcrBlockKind::Formula { text, .. } => {
                    Some(text.split_whitespace().collect::<String>())
                }
                _ => None,
            })
            .collect();
        let count = pred_formulas.len().max(ref_formulas.len());
        for index in 0..count {
            total += 1;
            if pred_formulas.get(index) == ref_formulas.get(index)
                && pred_formulas
                    .get(index)
                    .is_some_and(|text| !text.is_empty())
            {
                matched += 1;
            }
        }
    }
    if total == 0 {
        1.0
    } else {
        matched as f64 / total as f64
    }
}

/// Evaluates OCR predictions against reference pages.
///
/// Text metrics aggregate all evaluated pages; table and formula metrics use
/// positional pairing across pages. `elapsed_seconds` must be positive for a
/// non-zero throughput value.
#[must_use]
pub fn evaluate_ocr(
    predicted: &[OcrPage],
    reference: &[OcrPage],
    elapsed_seconds: f64,
) -> OcrBenchmark {
    let predicted_text = predicted
        .iter()
        .map(page_text)
        .collect::<Vec<_>>()
        .join("\n");
    let reference_text = reference
        .iter()
        .map(page_text)
        .collect::<Vec<_>>()
        .join("\n");
    let text_cer = character_error_rate(&predicted_text, &reference_text);
    let text_accuracy = (1.0 - text_cer).clamp(0.0, 1.0);
    let pages = reference.len();
    let pages_per_second = if elapsed_seconds.is_finite() && elapsed_seconds > 0.0 {
        pages as f64 / elapsed_seconds
    } else {
        0.0
    };
    OcrBenchmark {
        text_cer,
        text_accuracy,
        table_cell_accuracy: table_accuracy(predicted, reference),
        formula_exact_match: formula_accuracy(predicted, reference),
        pages,
        pages_per_second,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{OcrBlock, OcrLine};
    use pagella_ir::Rect;

    fn line(text: &str, x: f64, y: f64) -> OcrLine {
        OcrLine {
            bbox: Rect::new(x, y, 40.0, 12.0),
            text: text.to_owned(),
            ..OcrLine::default()
        }
    }

    fn sample_page() -> OcrPage {
        OcrPage {
            width: 595.0,
            height: 842.0,
            blocks: vec![
                OcrBlock {
                    bbox: Rect::new(10.0, 10.0, 100.0, 20.0),
                    kind: OcrBlockKind::Text,
                    lines: vec![line("Hello", 10.0, 10.0)],
                },
                OcrBlock {
                    bbox: Rect::new(10.0, 40.0, 200.0, 60.0),
                    kind: OcrBlockKind::Table {
                        rows: 2,
                        columns: 2,
                    },
                    lines: vec![
                        line("A", 10.0, 40.0),
                        line("B", 100.0, 40.0),
                        line("1", 10.0, 70.0),
                        line("2", 100.0, 70.0),
                    ],
                },
                OcrBlock {
                    bbox: Rect::new(10.0, 110.0, 100.0, 20.0),
                    kind: OcrBlockKind::Formula {
                        text: "a + b".to_owned(),
                        display: true,
                        source: pagella_ir::FormulaSource::Unknown,
                        raw: None,
                    },
                    lines: Vec::new(),
                },
            ],
        }
    }

    #[test]
    fn computes_character_error_rate_and_throughput() {
        assert_eq!(character_error_rate("abc", "abc"), 0.0);
        assert_eq!(character_error_rate("abd", "abc"), 1.0 / 3.0);
        assert_eq!(character_error_rate("", ""), 0.0);
        assert_eq!(character_error_rate("x", ""), 1.0);
        let page = sample_page();
        let benchmark = evaluate_ocr(
            &[page.clone(), page.clone()],
            &[page.clone(), page.clone()],
            2.0,
        );
        assert_eq!(benchmark.text_cer, 0.0);
        assert_eq!(benchmark.text_accuracy, 1.0);
        assert_eq!(benchmark.table_cell_accuracy, 1.0);
        assert_eq!(benchmark.formula_exact_match, 1.0);
        assert_eq!(benchmark.pages, 2);
        assert_eq!(benchmark.pages_per_second, 1.0);
        assert_eq!(
            evaluate_ocr(
                std::slice::from_ref(&page),
                std::slice::from_ref(&page),
                0.0
            )
            .pages_per_second,
            0.0
        );
    }

    #[test]
    fn penalizes_missing_tables_and_formulas_without_panicking() {
        let page = sample_page();
        let empty = OcrPage {
            width: 595.0,
            height: 842.0,
            blocks: Vec::new(),
        };
        let benchmark = evaluate_ocr(&[empty], &[page], 1.0);
        assert!(benchmark.text_accuracy < 1.0);
        assert_eq!(benchmark.table_cell_accuracy, 0.0);
        assert_eq!(benchmark.formula_exact_match, 0.0);
        let empty_benchmark = evaluate_ocr(&[], &[], 1.0);
        assert_eq!(empty_benchmark.table_cell_accuracy, 1.0);
        assert_eq!(empty_benchmark.formula_exact_match, 1.0);
        assert_eq!(empty_benchmark.pages_per_second, 0.0);
    }
}
