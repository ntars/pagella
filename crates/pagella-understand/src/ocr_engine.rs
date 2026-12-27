//! Self-developed template OCR engine (W-04 / K-07, option A).
//!
//! Uses deterministic synthetic glyph templates derived from each character's
//! Unicode code point via SHA-256. No third-party weights, models, or training
//! data are used. Designed for scanned pages rendered with the self-authored
//! synthetic stroke font (same glyph algorithm mirrored in
//! `scripts/gen_cn_ocr_corpus.py`).
//!
//! Pipeline: Otsu binarization → horizontal line projection → vertical glyph
//! segmentation → 20×20 normalized template matching (Hamming distance).

#![forbid(unsafe_code)]

use sha2::{Digest, Sha256};

use crate::OcrBlock;
use crate::OcrLine;
use crate::OcrPage;
use crate::preprocess::{GrayImage, otsu_threshold};
use pagella_ir::{Color, Rect};

mod charset;
pub use charset::OCR_CHARSET;

/// Size of the normalized glyph grid (20×20).
pub const GRID: usize = 20;

/// Deterministic 20×20 ink template for `ch` (true = ink).
#[must_use]
pub fn glyph_template(ch: char) -> Vec<bool> {
    let mut grid = vec![false; GRID * GRID];
    if ch == ' ' {
        return grid;
    }
    let mut set = |x: usize, y: usize| {
        if x < GRID && y < GRID {
            grid[y * GRID + x] = true;
        }
    };
    // Outer frame (continuous, guarantees segmentation by empty columns).
    for i in 1..GRID - 1 {
        set(1, i);
        set(GRID - 2, i);
        set(i, 1);
        set(i, GRID - 2);
    }
    let digest = Sha256::digest(ch.to_string().as_bytes());
    for i in 0..8 {
        let h_row = 2 + usize::from(digest[i]) % (GRID - 4);
        let v_col = 2 + usize::from(digest[i + 8]) % (GRID - 4);
        for x in 3..GRID - 3 {
            set(x, h_row);
        }
        for y in 3..GRID - 3 {
            set(v_col, y);
        }
    }
    grid
}

/// Returns the character whose template has the smallest Hamming distance to
/// `observed`, together with a confidence in `0.0..=1.0`.
#[must_use]
pub fn match_template(observed: &[bool]) -> (char, f64) {
    let mut best = ('\u{FFFD}', usize::MAX);
    for ch in OCR_CHARSET.chars() {
        if ch == ' ' {
            continue;
        }
        let template = glyph_template(ch);
        let distance = observed
            .iter()
            .zip(template.iter())
            .filter(|(a, b)| a != b)
            .count();
        if distance < best.1 {
            best = (ch, distance);
        }
    }
    let confidence = 1.0 - (best.1 as f64) / ((GRID * GRID) as f64);
    (best.0, confidence.clamp(0.0, 1.0))
}

fn ink_mask(image: &GrayImage) -> Vec<bool> {
    let threshold = otsu_threshold(image);
    image.pixels.iter().map(|&p| p <= threshold).collect()
}

fn row_bands(mask: &[bool], width: usize, height: usize) -> Vec<(usize, usize)> {
    let mut active = vec![false; height];
    for (y, slot) in active.iter_mut().enumerate() {
        let count = mask[y * width..(y + 1) * width]
            .iter()
            .filter(|&&v| v)
            .count();
        *slot = count >= 2;
    }
    let mut bands = Vec::new();
    let mut start = None;
    let mut last_active = 0usize;
    for (y, &is_active) in active.iter().enumerate() {
        if is_active {
            if start.is_none() {
                start = Some(y);
            }
            last_active = y;
        } else if let Some(s) = start.take() {
            if last_active + 1 - s >= 8 {
                bands.push((s, last_active + 1));
            }
        }
    }
    if let Some(s) = start {
        if last_active + 1 - s >= 8 {
            bands.push((s, last_active + 1));
        }
    }
    bands
}

fn column_cells(mask: &[bool], width: usize, y0: usize, y1: usize) -> Vec<(usize, usize)> {
    let mut active = vec![false; width];
    for (x, slot) in active.iter_mut().enumerate() {
        let count = (y0..y1).filter(|&y| mask[y * width + x]).count();
        *slot = count >= 1;
    }
    let mut cells = Vec::new();
    let mut start = None;
    for (x, &is_active) in active.iter().enumerate() {
        if is_active {
            if start.is_none() {
                start = Some(x);
            }
        } else if let Some(s) = start.take() {
            if x - s >= 3 {
                cells.push((s, x));
            }
        }
    }
    if let Some(s) = start {
        if width - s >= 3 {
            cells.push((s, width));
        }
    }
    // Merge cells separated by <= 1 px (noise splits).
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (a, b) in cells {
        if let Some(last) = merged.last_mut()
            && a <= last.1 + 1
        {
            last.1 = b;
        } else {
            merged.push((a, b));
        }
    }
    merged
}

fn normalize_cell(
    mask: &[bool],
    width: usize,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
) -> Vec<bool> {
    let mut out = vec![false; GRID * GRID];
    let w = x1 - x0;
    let h = y1 - y0;
    // The template's ink occupies the inner [1, GRID-1) square, so map the
    // observed cell bbox onto that region instead of the whole grid.
    let inner = GRID - 2;
    for gy in 0..inner {
        for gx in 0..inner {
            let sx = x0 + (gx * w) / inner;
            let sy = y0 + (gy * h) / inner;
            let ex = (x0 + ((gx + 1) * w) / inner).max(sx + 1).min(x1);
            let ey = (y0 + ((gy + 1) * h) / inner).max(sy + 1).min(y1);
            let mut ink = false;
            'outer: for y in sy..ey {
                for x in sx..ex {
                    if mask[y * width + x] {
                        ink = true;
                        break 'outer;
                    }
                }
            }
            out[(gy + 1) * GRID + gx + 1] = ink;
        }
    }
    out
}

/// Recognizes a grayscale scanned image into an [`OcrPage`].
#[must_use]
pub fn recognize_gray(image: &GrayImage) -> OcrPage {
    let mask = ink_mask(image);
    let bands = row_bands(&mask, image.width, image.height);
    let mut blocks = Vec::new();
    for (y0, y1) in bands {
        let cells = column_cells(&mask, image.width, y0, y1);
        let mut text = String::new();
        let mut prev_end: Option<usize> = None;
        for (x0, x1) in &cells {
            let observed = normalize_cell(&mask, image.width, *x0, *x1, y0, y1);
            let (ch, _confidence) = match_template(&observed);
            if let Some(end) = prev_end
                && *x0 - end > ((*x1 - *x0) * 3 / 4).max(6)
            {
                text.push(' ');
            }
            text.push(ch);
            prev_end = Some(*x1);
        }
        if text.trim().is_empty() {
            continue;
        }
        let line = OcrLine {
            bbox: Rect::new(
                cells.first().map_or(0.0, |c| c.0 as f64),
                y0 as f64,
                cells.last().map_or(image.width as f64, |c| c.1 as f64)
                    - cells.first().map_or(0.0, |c| c.0 as f64),
                (y1 - y0) as f64,
            ),
            text: text.trim().to_owned(),
            font_size: (y1 - y0) as f64 * 0.8,
            font_name: Some("PagellaTemplateOcr".to_owned()),
            color: Color::default(),
        };
        blocks.push(OcrBlock {
            bbox: line.bbox,
            kind: crate::OcrBlockKind::Text,
            lines: vec![line],
        });
    }
    OcrPage {
        width: image.width as f64,
        height: image.height as f64,
        blocks,
    }
}

/// Bounding boxes of red seal regions (saturated red pixels, 8-bit RGB input).
///
/// Used to annotate scanned pages with seal image blocks ("红章").
#[must_use]
pub fn detect_red_seals(rgb: &[u8], width: usize, height: usize) -> Vec<Rect> {
    if width == 0 || height == 0 || rgb.len() < width.saturating_mul(height).saturating_mul(3) {
        return Vec::new();
    }
    let mut mask = vec![false; width * height];
    for y in 0..height {
        for x in 0..width {
            let i = (y * width + x) * 3;
            let (r, g, b) = (rgb[i], rgb[i + 1], rgb[i + 2]);
            let red_dominant = r >= 150 && i32::from(r) - i32::from(g.max(b)) > 40;
            mask[y * width + x] = red_dominant;
        }
    }
    // 4-connected component labeling.
    let mut visited = vec![false; width * height];
    let mut rects = Vec::new();
    let mut stack = Vec::new();
    for start in 0..mask.len() {
        if !mask[start] || visited[start] {
            continue;
        }
        visited[start] = true;
        stack.push(start);
        let mut min_x = width;
        let mut max_x = 0usize;
        let mut min_y = height;
        let mut max_y = 0usize;
        let mut count = 0usize;
        while let Some(index) = stack.pop() {
            let (x, y) = (index % width, index / width);
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
            count += 1;
            let neighbours = [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ];
            for (nx, ny) in neighbours {
                if nx >= width || ny >= height {
                    continue;
                }
                let n = ny * width + nx;
                if mask[n] && !visited[n] {
                    visited[n] = true;
                    stack.push(n);
                }
            }
        }
        if count >= 20 && (max_x - min_x) >= 4 && (max_y - min_y) >= 4 {
            rects.push(Rect::new(
                min_x as f64,
                min_y as f64,
                (max_x - min_x + 1) as f64,
                (max_y - min_y + 1) as f64,
            ));
        }
    }
    rects
}

/// Recognizes a vertical (right-to-left columns, top-to-bottom glyphs) scan.
#[must_use]
pub fn recognize_gray_vertical(image: &GrayImage) -> OcrPage {
    let mask = ink_mask(image);
    let width = image.width;
    let height = image.height;
    // Column projection: right-to-left reading order.
    let mut col_active = vec![false; width];
    for (x, slot) in col_active.iter_mut().enumerate() {
        let count = (0..height).filter(|&y| mask[y * width + x]).count();
        *slot = count >= 2;
    }
    let mut columns: Vec<(usize, usize)> = Vec::new();
    let mut start = None;
    for (x, &active) in col_active.iter().enumerate() {
        if active {
            if start.is_none() {
                start = Some(x);
            }
        } else if let Some(s) = start.take() {
            if x - s >= 8 {
                columns.push((s, x));
            }
        }
    }
    if let Some(s) = start
        && height - s >= 8
    {
        columns.push((s, width));
    }
    columns.sort_by_key(|c| std::cmp::Reverse(c.0));
    let mut blocks = Vec::new();
    for (x0, x1) in columns {
        let mut row_active = vec![false; height];
        for (y, slot) in row_active.iter_mut().enumerate() {
            let count = (x0..x1).filter(|&x| mask[y * width + x]).count();
            *slot = count >= 1;
        }
        let mut cells: Vec<(usize, usize)> = Vec::new();
        let mut start = None;
        for (y, &active) in row_active.iter().enumerate() {
            if active {
                if start.is_none() {
                    start = Some(y);
                }
            } else if let Some(s) = start.take() {
                if y - s >= 3 {
                    cells.push((s, y));
                }
            }
        }
        if let Some(s) = start
            && height - s >= 3
        {
            cells.push((s, height));
        }
        let mut merged: Vec<(usize, usize)> = Vec::new();
        for (a, b) in cells {
            if let Some(last) = merged.last_mut()
                && a <= last.1 + 1
            {
                last.1 = b;
            } else {
                merged.push((a, b));
            }
        }
        let mut text = String::new();
        for (y0, y1) in &merged {
            let observed = normalize_cell(&mask, width, x0, x1, *y0, *y1);
            let (ch, _) = match_template(&observed);
            text.push(ch);
        }
        if text.is_empty() {
            continue;
        }
        let line = OcrLine {
            bbox: Rect::new(
                x0 as f64,
                merged.first().map_or(0.0, |c| c.0 as f64),
                (x1 - x0) as f64,
                (merged.last().map_or(height, |c| c.1) - merged.first().map_or(0, |c| c.0)) as f64,
            ),
            text,
            font_size: (x1 - x0) as f64 * 0.8,
            font_name: Some("PagellaTemplateOcr".to_owned()),
            color: Color::default(),
        };
        blocks.push(OcrBlock {
            bbox: line.bbox,
            kind: crate::OcrBlockKind::Text,
            lines: vec![line],
        });
    }
    OcrPage {
        width: width as f64,
        height: height as f64,
        blocks,
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_are_deterministic_and_distinct_for_sample_chars() {
        let a = glyph_template('中');
        assert_eq!(a, glyph_template('中'));
        assert_ne!(a, glyph_template('文'));
        assert_eq!(a.len(), GRID * GRID);
        assert!(a.iter().any(|&v| v));
    }

    #[test]
    fn charset_covers_common_cjk_and_ascii() {
        assert!(OCR_CHARSET.contains('中'));
        assert!(OCR_CHARSET.contains('A'));
        assert!(OCR_CHARSET.chars().count() > 200);
    }

    #[test]
    fn match_template_identifies_exact_template() {
        let (ch, conf) = match_template(&glyph_template('文'));
        assert_eq!(ch, '文');
        assert_eq!(conf, 1.0);
    }

    #[test]
    fn recognizes_rendered_line_of_glyphs() {
        // Compose a 2-glyph line at 20px pitch with 2px gap.
        let width = 64usize;
        let height = 30usize;
        let mut pixels = vec![255u8; width * height];
        for (i, ch) in "中文".chars().enumerate() {
            let t = glyph_template(ch);
            let ox = 2 + i * 24;
            for gy in 0..GRID {
                for gx in 0..GRID {
                    if t[gy * GRID + gx] {
                        pixels[(2 + gy) * width + ox + gx] = 0;
                    }
                }
            }
        }
        let image = GrayImage::new(width, height, pixels).expect("image");
        let page = recognize_gray(&image);
        assert_eq!(page.blocks.len(), 1);
        assert_eq!(page.blocks[0].lines[0].text.trim(), "中文");
    }

    #[test]
    fn clears_on_blank_image() {
        let image = GrayImage::new(32, 32, vec![255; 32 * 32]).expect("image");
        assert!(recognize_gray(&image).blocks.is_empty());
    }
    #[test]
    fn recognizes_vertical_columns_right_to_left() {
        let width = 60usize;
        let height = 80usize;
        let mut pixels = vec![255u8; width * height];
        // Right column: "中文", left column: "排版".
        let columns = [(32usize, "中文"), (4usize, "排版")];
        for (ox, line) in columns {
            for (i, ch) in line.chars().enumerate() {
                let tpl = glyph_template(ch);
                let oy = 4 + i * 24;
                for gy in 0..GRID {
                    for gx in 0..GRID {
                        if tpl[gy * GRID + gx] {
                            pixels[(oy + gy) * width + ox + gx] = 0;
                        }
                    }
                }
            }
        }
        let image = GrayImage::new(width, height, pixels).expect("image");
        let page = recognize_gray_vertical(&image);
        let text: Vec<&str> = page
            .blocks
            .iter()
            .flat_map(|b| b.lines.iter())
            .map(|l| l.text.as_str())
            .collect();
        assert_eq!(text, vec!["中文", "排版"]);
    }
    #[test]
    fn detects_red_seal_region() {
        let width = 60usize;
        let height = 60usize;
        let mut rgb = vec![255u8; width * height * 3];
        for y in 10..30 {
            for x in 40..58 {
                let i = (y * width + x) * 3;
                rgb[i] = 220;
                rgb[i + 1] = 60;
                rgb[i + 2] = 60;
            }
        }
        let seals = detect_red_seals(&rgb, width, height);
        assert_eq!(seals.len(), 1);
        assert_eq!(seals[0], Rect::new(40.0, 10.0, 18.0, 20.0));
    }
}
