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
        0.0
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
