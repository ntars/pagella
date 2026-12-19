//! Reading-order ordering helpers for OCR blocks (horizontal, multi-column,
//! and right-to-left vertical columns).

use crate::{OcrBlock, OcrBlockKind};

/// Reading-order mode for OCR layout blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadingOrderMode {
    /// Top-to-bottom, left-to-right within visual rows.
    Horizontal,
    /// Left-to-right columns (`columns` clamped to at least 1).
    MultiColumn {
        /// Number of equal-width column bands.
        columns: usize,
    },
    /// Right-to-left columns with top-to-bottom lines inside a column.
    VerticalRl {
        /// Number of equal-width column bands.
        columns: usize,
    },
}

impl ReadingOrderMode {
    /// Detects a multi-column mode from block x-intervals.
    ///
    /// Overlapping or near-adjacent x-ranges are merged into one column band;
    /// a single detected column falls back to horizontal reading order.
    #[must_use]
    pub fn auto_columns(blocks: &[OcrBlock], page_width: f64) -> Self {
        let columns = detect_text_column_count(blocks, page_width);
        if columns > 1 {
            Self::MultiColumn { columns }
        } else {
            Self::Horizontal
        }
    }
}

/// Detects column count from non-image OCR blocks.
///
/// Wide image blocks often span multiple text columns; including them in the
/// interval merge would collapse the column structure, so they are ignored.
#[must_use]
pub fn detect_text_column_count(blocks: &[OcrBlock], page_width: f64) -> usize {
    let text_blocks: Vec<OcrBlock> = blocks
        .iter()
        .filter(|block| !matches!(block.kind, OcrBlockKind::Image { .. }))
        .cloned()
        .collect();
    detect_column_count(&text_blocks, page_width)
}

/// Detects the number of column bands from OCR block x-intervals.
///
/// Invalid page widths yield one column. Blocks with invalid coordinates are
/// ignored. The gap tolerance is 5% of the page width.
#[must_use]
pub fn detect_column_count(blocks: &[OcrBlock], page_width: f64) -> usize {
    if !page_width.is_finite() || page_width <= 0.0 {
        return 1;
    }
    let gap = page_width * 0.05;
    let mut intervals: Vec<(f64, f64)> = blocks
        .iter()
        .filter(|block| block.bbox.x.is_finite() && block.bbox.width > 0.0)
        .map(|block| (block.bbox.x, block.bbox.x + block.bbox.width))
        .collect();
    intervals.sort_by(|left, right| left.0.total_cmp(&right.0));
    let mut columns = 0usize;
    let mut current: Option<(f64, f64)> = None;
    for (start, end) in intervals {
        match current {
            Some((_, current_end)) if start <= current_end + gap => {
                current = Some((start.min(current_end), current_end.max(end)));
            }
            _ => {
                if current.is_some() {
                    columns += 1;
                }
                current = Some((start, end));
            }
        }
    }
    if current.is_some() {
        columns += 1;
    }
    columns.max(1)
}

fn center(block: &OcrBlock) -> (f64, f64) {
    let x = if block.bbox.x.is_finite() {
        block.bbox.x + block.bbox.width.max(0.0) / 2.0
    } else {
        0.0
    };
    let y = if block.bbox.y.is_finite() {
        block.bbox.y + block.bbox.height.max(0.0) / 2.0
    } else {
        0.0
    };
    (x, y)
}

fn column_of(block: &OcrBlock, page_width: f64, columns: usize) -> usize {
    let columns = columns.max(1);
    if !page_width.is_finite() || page_width <= 0.0 {
        return 0;
    }
    let fraction = (center(block).0 / page_width).clamp(0.0, 0.999_999);
    ((fraction * columns as f64).floor() as usize).min(columns - 1)
}

/// Returns block indexes sorted according to `mode`.
///
/// The returned vector is always a permutation of `0..blocks.len()`.
#[must_use]
pub fn order_block_indices(
    blocks: &[OcrBlock],
    page_width: f64,
    mode: ReadingOrderMode,
) -> Vec<usize> {
    let mut order: Vec<usize> = (0..blocks.len()).collect();
    match mode {
        ReadingOrderMode::Horizontal => {
            order.sort_by(|&left, &right| {
                let (lx, ly) = center(&blocks[left]);
                let (rx, ry) = center(&blocks[right]);
                ly.total_cmp(&ry).then(lx.total_cmp(&rx))
            });
        }
        ReadingOrderMode::MultiColumn { columns } => {
            order.sort_by(|&left, &right| {
                let left_column = column_of(&blocks[left], page_width, columns);
                let right_column = column_of(&blocks[right], page_width, columns);
                let (lx, ly) = center(&blocks[left]);
                let (rx, ry) = center(&blocks[right]);
                left_column
                    .cmp(&right_column)
                    .then(ly.total_cmp(&ry))
                    .then(lx.total_cmp(&rx))
            });
        }
        ReadingOrderMode::VerticalRl { columns } => {
            order.sort_by(|&left, &right| {
                let left_column = column_of(&blocks[left], page_width, columns);
                let right_column = column_of(&blocks[right], page_width, columns);
                let (lx, ly) = center(&blocks[left]);
                let (rx, ry) = center(&blocks[right]);
                right_column
                    .cmp(&left_column)
                    .then(ly.total_cmp(&ry))
                    .then(rx.total_cmp(&lx))
            });
        }
    }
    order
}

/// Returns blocks cloned in reading order.
#[must_use]
pub fn order_blocks(blocks: &[OcrBlock], page_width: f64, mode: ReadingOrderMode) -> Vec<OcrBlock> {
    order_block_indices(blocks, page_width, mode)
        .into_iter()
        .map(|index| blocks[index].clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OcrBlockKind;
    use pagella_ir::Rect;

    fn block(x: f64, y: f64) -> OcrBlock {
        OcrBlock {
            bbox: Rect::new(x, y, 100.0, 20.0),
            kind: OcrBlockKind::Text,
            lines: Vec::new(),
        }
    }

    #[test]
    fn orders_horizontal_blocks_by_y_then_x() {
        let blocks = vec![block(200.0, 100.0), block(10.0, 30.0), block(10.0, 10.0)];
        assert_eq!(
            order_block_indices(&blocks, 600.0, ReadingOrderMode::Horizontal),
            vec![2, 1, 0]
        );
        let ordered = order_blocks(&blocks, 600.0, ReadingOrderMode::Horizontal);
        assert_eq!(ordered[0].bbox.y, 10.0);
        assert_eq!(ordered[2].bbox.x, 200.0);
    }

    #[test]
    fn orders_multi_column_and_vertical_columns() {
        let blocks = vec![
            block(400.0, 10.0),  // right top
            block(10.0, 200.0),  // left bottom
            block(10.0, 10.0),   // left top
            block(400.0, 200.0), // right bottom
        ];
        assert_eq!(
            order_block_indices(&blocks, 600.0, ReadingOrderMode::MultiColumn { columns: 2 }),
            vec![2, 1, 0, 3]
        );
        assert_eq!(
            order_block_indices(&blocks, 600.0, ReadingOrderMode::VerticalRl { columns: 2 }),
            vec![0, 3, 2, 1]
        );
        assert_eq!(
            order_block_indices(
                &blocks,
                f64::NAN,
                ReadingOrderMode::MultiColumn { columns: 0 }
            ),
            vec![2, 0, 1, 3]
        );
    }

    #[test]
    fn auto_detects_column_count_from_block_intervals() {
        let two_columns = vec![
            block(10.0, 10.0),
            block(10.0, 120.0),
            block(400.0, 10.0),
            block(400.0, 120.0),
        ];
        assert_eq!(detect_column_count(&two_columns, 600.0), 2);
        assert_eq!(
            ReadingOrderMode::auto_columns(&two_columns, 600.0),
            ReadingOrderMode::MultiColumn { columns: 2 }
        );
        assert_eq!(
            order_block_indices(
                &two_columns,
                600.0,
                ReadingOrderMode::auto_columns(&two_columns, 600.0)
            ),
            vec![0, 1, 2, 3]
        );
        let one_column = vec![block(10.0, 10.0), block(20.0, 120.0)];
        assert_eq!(detect_column_count(&one_column, 600.0), 1);
        assert_eq!(
            ReadingOrderMode::auto_columns(&one_column, 600.0),
            ReadingOrderMode::Horizontal
        );
        assert_eq!(detect_column_count(&[], 600.0), 1);
    }

    #[test]
    fn auto_columns_ignores_wide_image_blocks() {
        use crate::{OcrBlock, OcrBlockKind, OcrLine, Rect};

        let block = |x: f64, width: f64, kind: OcrBlockKind| OcrBlock {
            bbox: Rect::new(x, 10.0, width, 20.0),
            kind,
            lines: vec![OcrLine {
                bbox: Rect::new(x, 10.0, width, 20.0),
                text: "text".to_owned(),
                ..OcrLine::default()
            }],
        };
        let blocks = vec![
            block(10.0, 50.0, OcrBlockKind::Text),
            block(110.0, 40.0, OcrBlockKind::Text),
            block(
                60.0,
                80.0,
                OcrBlockKind::Image {
                    resource: None,
                    alt: None,
                },
            ),
        ];
        assert_eq!(detect_column_count(&blocks, 200.0), 1);
        assert_eq!(detect_text_column_count(&blocks, 200.0), 2);
        assert_eq!(
            ReadingOrderMode::auto_columns(&blocks, 200.0),
            ReadingOrderMode::MultiColumn { columns: 2 }
        );
    }
}
