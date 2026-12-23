//! Image comparison metrics used by the pixel-diff tool and tests.

/// Comparison statistics between two equally sized RGB images.
#[derive(Debug, Clone, Copy)]
pub struct DiffStats {
    /// Width in pixels.
    pub width: usize,
    /// Height in pixels.
    pub height: usize,
    /// Mean structural similarity over 8x8 windows.
    pub ssim: f64,
    /// Mean absolute per-channel difference in 0..=255.
    pub mean_abs_diff: f64,
    /// Fraction of pixels with at least one channel above the threshold.
    pub changed_ratio: f64,
}

/// Builds an RGB difference mask: changed pixels are pure red, unchanged
/// pixels are a dimmed grayscale copy of `reference`.
#[must_use]
pub fn diff_mask_rgb(
    width: usize,
    height: usize,
    reference: &[u8],
    actual: &[u8],
    threshold: u8,
) -> Option<Vec<u8>> {
    let pixels = width.checked_mul(height)?;
    if pixels == 0 || reference.len() != pixels * 3 || actual.len() != pixels * 3 {
        return None;
    }
    let mut mask = Vec::with_capacity(pixels * 3);
    for index in 0..pixels {
        let base = index * 3;
        let changed = (0..3).any(|channel| {
            u32::from(reference[base + channel]).abs_diff(u32::from(actual[base + channel]))
                > u32::from(threshold)
        });
        if changed {
            mask.extend_from_slice(&[255, 0, 0]);
        } else {
            let (r, g, b) = (
                u32::from(reference[base]),
                u32::from(reference[base + 1]),
                u32::from(reference[base + 2]),
            );
            let gray = u8::try_from((r * 30 + g * 59 + b * 11) / 100 / 2).unwrap_or(0);
            mask.extend_from_slice(&[gray, gray, gray]);
        }
    }
    Some(mask)
}

/// One rectangular cluster of changed pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DiffRegion {
    /// Inclusive bounds `[x0, y0, x1, y1]` in pixels.
    pub bounds: [usize; 4],
    /// Number of changed pixels inside the region.
    pub pixels: usize,
}

/// Returns per-pixel change flags and merges them into bounding-box regions.
///
/// Two changed pixels are merged into one region when their bounding boxes
/// are within `gap` pixels in both axes. Regions are sorted by area
/// descending, then by top-left position.
#[must_use]
pub fn diff_regions(
    width: usize,
    height: usize,
    reference: &[u8],
    actual: &[u8],
    threshold: u8,
    gap: usize,
) -> Option<Vec<DiffRegion>> {
    let pixels = width.checked_mul(height)?;
    if pixels == 0 || reference.len() != pixels * 3 || actual.len() != pixels * 3 {
        return None;
    }
    let mut boxes: Vec<[usize; 4]> = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let index = (y * width + x) * 3;
            let changed = (0..3).any(|channel| {
                u32::from(reference[index + channel]).abs_diff(u32::from(actual[index + channel]))
                    > u32::from(threshold)
            });
            if !changed {
                continue;
            }
            let mut merged = false;
            for bbox in &mut boxes {
                let near_x = x + gap + 1 >= bbox[0] && x <= bbox[2] + gap;
                let near_y = y + gap + 1 >= bbox[1] && y <= bbox[3] + gap;
                if near_x && near_y {
                    bbox[0] = bbox[0].min(x);
                    bbox[1] = bbox[1].min(y);
                    bbox[2] = bbox[2].max(x);
                    bbox[3] = bbox[3].max(y);
                    merged = true;
                    break;
                }
            }
            if !merged {
                boxes.push([x, y, x, y]);
            }
        }
    }
    let regions = boxes
        .into_iter()
        .map(|bbox| {
            let pixels = (bbox[2] - bbox[0] + 1) * (bbox[3] - bbox[1] + 1);
            DiffRegion {
                bounds: bbox,
                pixels,
            }
        })
        .collect::<Vec<_>>();
    let mut regions = regions;
    regions.sort_by(|a, b| {
        b.pixels
            .cmp(&a.pixels)
            .then(a.bounds[1].cmp(&b.bounds[1]))
            .then(a.bounds[0].cmp(&b.bounds[0]))
    });
    Some(regions)
}

/// Renders a compact ASCII heatmap of changed pixels (one char per 8x8 cell).
#[must_use]
pub fn diff_heatmap(
    width: usize,
    height: usize,
    reference: &[u8],
    actual: &[u8],
    threshold: u8,
) -> Option<String> {
    let pixels = width.checked_mul(height)?;
    if pixels == 0 || reference.len() != pixels * 3 || actual.len() != pixels * 3 {
        return None;
    }
    const CELL: usize = 8;
    let columns = width.div_ceil(CELL);
    let rows = height.div_ceil(CELL);
    let mut out = String::with_capacity((columns + 1) * rows);
    for row in 0..rows {
        for column in 0..columns {
            let mut changed = 0usize;
            let mut total = 0usize;
            for y in row * CELL..((row + 1) * CELL).min(height) {
                for x in column * CELL..((column + 1) * CELL).min(width) {
                    let index = (y * width + x) * 3;
                    total += 1;
                    if (0..3).any(|channel| {
                        u32::from(reference[index + channel])
                            .abs_diff(u32::from(actual[index + channel]))
                            > u32::from(threshold)
                    }) {
                        changed += 1;
                    }
                }
            }
            let ratio = changed as f64 / total.max(1) as f64;
            let symbol = if ratio == 0.0 {
                '·'
            } else if ratio < 0.25 {
                '░'
            } else if ratio < 0.6 {
                '▒'
            } else if ratio < 0.9 {
                '▓'
            } else {
                '█'
            };
            out.push(symbol);
        }
        out.push('\n');
    }
    Some(out)
}

/// Compares two RGB buffers of the same dimensions.
///
/// Returns `None` when the lengths do not match or there are no pixels.
#[must_use]
pub fn compare_rgb(
    width: usize,
    height: usize,
    reference: &[u8],
    actual: &[u8],
    threshold: u8,
) -> Option<DiffStats> {
    let pixels = width.checked_mul(height)?;
    if pixels == 0 || reference.len() != pixels * 3 || actual.len() != pixels * 3 {
        return None;
    }
    let mut sum_abs = 0u64;
    let mut changed = 0usize;
    for index in 0..pixels {
        let mut differs = false;
        for channel in 0..3 {
            let a = i32::from(reference[index * 3 + channel]);
            let b = i32::from(actual[index * 3 + channel]);
            let diff = (a - b).abs();
            sum_abs += diff as u64;
            if diff > i32::from(threshold) {
                differs = true;
            }
        }
        if differs {
            changed += 1;
        }
    }
    let mean_abs_diff = sum_abs as f64 / (pixels * 3) as f64;
    let changed_ratio = changed as f64 / pixels as f64;

    const C1: f64 = (0.01 * 255.0) * (0.01 * 255.0);
    const C2: f64 = (0.03 * 255.0) * (0.03 * 255.0);
    let window = 8usize;
    let mut ssim_sum = 0.0f64;
    let mut ssim_count = 0usize;
    let mut y = 0usize;
    while y + window <= height {
        let mut x = 0usize;
        while x + window <= width {
            let count = (window * window * 3) as f64;
            let mut sum_a = 0.0f64;
            let mut sum_b = 0.0f64;
            let mut sum_aa = 0.0f64;
            let mut sum_bb = 0.0f64;
            let mut sum_ab = 0.0f64;
            for wy in y..y + window {
                for wx in x..x + window {
                    let base = (wy * width + wx) * 3;
                    for channel in 0..3 {
                        let a = f64::from(reference[base + channel]);
                        let b = f64::from(actual[base + channel]);
                        sum_a += a;
                        sum_b += b;
                        sum_aa += a * a;
                        sum_bb += b * b;
                        sum_ab += a * b;
                    }
                }
            }
            let mu_a = sum_a / count;
            let mu_b = sum_b / count;
            let var_a = (sum_aa / count - mu_a * mu_a).max(0.0);
            let var_b = (sum_bb / count - mu_b * mu_b).max(0.0);
            let cov = sum_ab / count - mu_a * mu_b;
            let ssim = ((2.0 * mu_a * mu_b + C1) * (2.0 * cov + C2))
                / ((mu_a * mu_a + mu_b * mu_b + C1) * (var_a + var_b + C2));
            ssim_sum += ssim;
            ssim_count += 1;
            x += window;
        }
        y += window;
    }
    let ssim = if ssim_count == 0 {
        // Images smaller than one 8x8 window have no structural blocks;
        // fall back to a normalized mean-difference score so identical tiny
        // images still report full similarity.
        if mean_abs_diff == 0.0 {
            1.0
        } else {
            (1.0 - mean_abs_diff / 255.0).max(0.0)
        }
    } else {
        ssim_sum / ssim_count as f64
    };
    Some(DiffStats {
        width,
        height,
        ssim,
        mean_abs_diff,
        changed_ratio,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regions_merge_nearby_changed_pixels() {
        let width = 10usize;
        let height = 10usize;
        let reference = vec![128u8; width * height * 3];
        let mut actual = reference.clone();
        // One block: (1,1)-(2,2). Another isolated far away: (8,8).
        for y in 1..3 {
            for x in 1..3 {
                let index = (y * width + x) * 3;
                actual[index] = 0;
            }
        }
        let index = (8 * width + 8) * 3;
        actual[index] = 255;
        let regions = diff_regions(width, height, &reference, &actual, 0, 2).expect("regions");
        assert_eq!(regions.len(), 2);
        assert_eq!(regions[0].bounds, [1, 1, 2, 2]);
        assert_eq!(regions[0].pixels, 4);
        assert_eq!(regions[1].bounds, [8, 8, 8, 8]);
    }

    #[test]
    fn heatmap_marks_changed_cells() {
        let width = 8usize;
        let height = 16usize;
        let reference = vec![0u8; width * height * 3];
        let mut actual = reference.clone();
        actual[0] = 255;
        let heatmap = diff_heatmap(width, height, &reference, &actual, 0).expect("heatmap");
        assert_eq!(heatmap.lines().count(), 2);
        assert!(heatmap.starts_with('░'));
        assert!(heatmap.contains('·'));
    }

    #[test]
    fn identical_images_produce_empty_regions_and_plain_heatmap() {
        let width = 16usize;
        let height = 16usize;
        let reference = vec![9u8; width * height * 3];
        let actual = reference.clone();
        let regions = diff_regions(width, height, &reference, &actual, 0, 1).expect("regions");
        assert!(regions.is_empty());
        let heatmap = diff_heatmap(width, height, &reference, &actual, 0).expect("heatmap");
        assert!(heatmap.chars().all(|ch| ch == '·' || ch == '\n'));
    }
}

#[cfg(test)]
mod mask_tests {
    use super::*;

    #[test]
    fn difference_mask_marks_changed_red_and_dims_reference() {
        let width = 2usize;
        let height = 1usize;
        let reference = vec![200u8; width * height * 3];
        let mut actual = reference.clone();
        actual[0] = 0;
        let mask = diff_mask_rgb(width, height, &reference, &actual, 16).expect("mask");
        assert_eq!(&mask[..3], &[255, 0, 0]);
        let dimmed = u8::try_from((200 * 30 + 200 * 59 + 200 * 11) / 100 / 2).unwrap_or(0);
        assert_eq!(&mask[3..], &[dimmed, dimmed, dimmed]);
    }
}

#[cfg(test)]
mod small_image_tests {
    use super::*;

    #[test]
    fn tiny_images_use_mean_diff_fallback_for_ssim() {
        let reference = vec![100u8; 4 * 4 * 3];
        let same = compare_rgb(4, 4, &reference, &reference, 0).expect("same");
        assert_eq!(same.ssim, 1.0);
        let mut changed = reference.clone();
        changed[0] = 0;
        let diff = compare_rgb(4, 4, &reference, &changed, 0).expect("diff");
        assert!(diff.ssim < 1.0 && diff.ssim > 0.9, "ssim {}", diff.ssim);
    }
}
