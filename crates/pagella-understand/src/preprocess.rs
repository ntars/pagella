//! Scanned-page preprocessing: grayscale conversion, Otsu binarization,
//! median denoising, and a simple projection-profile skew estimate.

use std::fmt;

/// Error returned by preprocessing operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreprocessError {
    /// Width or height is zero.
    EmptyDimensions,
    /// RGB buffer length does not equal `width * height * 3`.
    InvalidRgbLength {
        /// Expected byte length.
        expected: usize,
        /// Actual byte length.
        actual: usize,
    },
    /// Image dimensions overflow `usize`.
    DimensionOverflow,
}

impl fmt::Display for PreprocessError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyDimensions => formatter.write_str("image dimensions must be non-zero"),
            Self::InvalidRgbLength { expected, actual } => write!(
                formatter,
                "RGB buffer length {actual} does not match expected {expected}"
            ),
            Self::DimensionOverflow => formatter.write_str("image dimensions overflow usize"),
        }
    }
}

impl std::error::Error for PreprocessError {}

/// 8-bit grayscale image in row-major order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrayImage {
    /// Pixel width.
    pub width: usize,
    /// Pixel height.
    pub height: usize,
    /// Row-major grayscale pixels (`0` black, `255` white).
    pub pixels: Vec<u8>,
}

impl GrayImage {
    /// Builds a grayscale image, validating dimensions and buffer length.
    pub fn new(width: usize, height: usize, pixels: Vec<u8>) -> Result<Self, PreprocessError> {
        if width == 0 || height == 0 {
            return Err(PreprocessError::EmptyDimensions);
        }
        let expected = width
            .checked_mul(height)
            .ok_or(PreprocessError::DimensionOverflow)?;
        if pixels.len() != expected {
            return Err(PreprocessError::InvalidRgbLength {
                expected,
                actual: pixels.len(),
            });
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    /// Converts 8-bit RGB pixels to luma (`0.299 R + 0.587 G + 0.114 B`).
    pub fn from_rgb(width: usize, height: usize, rgb: &[u8]) -> Result<Self, PreprocessError> {
        if width == 0 || height == 0 {
            return Err(PreprocessError::EmptyDimensions);
        }
        let pixel_count = width
            .checked_mul(height)
            .ok_or(PreprocessError::DimensionOverflow)?;
        let expected = pixel_count
            .checked_mul(3)
            .ok_or(PreprocessError::DimensionOverflow)?;
        if rgb.len() != expected {
            return Err(PreprocessError::InvalidRgbLength {
                expected,
                actual: rgb.len(),
            });
        }
        let mut pixels = Vec::with_capacity(pixel_count);
        for chunk in rgb.chunks_exact(3) {
            let luma = (299 * u32::from(chunk[0])
                + 587 * u32::from(chunk[1])
                + 114 * u32::from(chunk[2])
                + 500)
                / 1000;
            pixels.push(luma.min(255) as u8);
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    fn histogram(&self) -> [usize; 256] {
        let mut histogram = [0usize; 256];
        for &pixel in &self.pixels {
            histogram[usize::from(pixel)] += 1;
        }
        histogram
    }
}

/// Computes the Otsu threshold for a grayscale image.
#[must_use]
pub fn otsu_threshold(image: &GrayImage) -> u8 {
    let histogram = image.histogram();
    let total = image.pixels.len() as f64;
    if total == 0.0 {
        return 127;
    }
    let sum_all: f64 = histogram
        .iter()
        .enumerate()
        .map(|(level, count)| level as f64 * *count as f64)
        .sum();
    let mut sum_background = 0.0;
    let mut weight_background = 0usize;
    let mut best_variance = -1.0;
    let mut best_threshold = 127u8;
    for (level, count) in histogram.iter().enumerate() {
        weight_background += count;
        if weight_background == 0 {
            continue;
        }
        let weight_foreground = image.pixels.len() - weight_background;
        if weight_foreground == 0 {
            break;
        }
        sum_background += level as f64 * *count as f64;
        let mean_background = sum_background / weight_background as f64;
        let mean_foreground = (sum_all - sum_background) / weight_foreground as f64;
        let delta = mean_background - mean_foreground;
        let variance = weight_background as f64 * weight_foreground as f64 * delta * delta;
        if variance > best_variance {
            best_variance = variance;
            best_threshold = level as u8;
        }
    }
    best_threshold
}

/// Converts an image to binary values (`0` for pixels at or below threshold,
/// `255` above) using Otsu's threshold.
#[must_use]
pub fn binarize_otsu(image: &GrayImage) -> GrayImage {
    let threshold = otsu_threshold(image);
    let pixels = image
        .pixels
        .iter()
        .map(|&pixel| if pixel <= threshold { 0 } else { 255 })
        .collect();
    GrayImage {
        width: image.width,
        height: image.height,
        pixels,
    }
}

/// Applies a square median filter with the given radius (`1` means 3x3).
///
/// Radius values larger than `4` are clamped to `4`; `0` returns a clone.
#[must_use]
pub fn median_denoise(image: &GrayImage, radius: usize) -> GrayImage {
    let radius = radius.min(4);
    if radius == 0 {
        return image.clone();
    }
    let mut output = image.pixels.clone();
    let window_size = (radius * 2 + 1) * (radius * 2 + 1);
    let mut window = Vec::with_capacity(window_size);
    for y in 0..image.height {
        for x in 0..image.width {
            window.clear();
            let y_start = y.saturating_sub(radius);
            let y_end = (y + radius).min(image.height - 1);
            let x_start = x.saturating_sub(radius);
            let x_end = (x + radius).min(image.width - 1);
            for wy in y_start..=y_end {
                for wx in x_start..=x_end {
                    window.push(image.pixels[wy * image.width + wx]);
                }
            }
            window.sort_unstable();
            output[y * image.width + x] = window[window.len() / 2];
        }
    }
    GrayImage {
        width: image.width,
        height: image.height,
        pixels: output,
    }
}

/// Estimates small skew angles by maximizing horizontal projection variance.
///
/// Pixels darker than 128 are treated as ink. Candidate angles are searched in
/// `[-max_angle_degrees, max_angle_degrees]` at 1-degree steps; invalid angles
/// fall back to 10 degrees.
#[must_use]
pub fn estimate_skew_angle(image: &GrayImage, max_angle_degrees: f64) -> f64 {
    let max_angle = if max_angle_degrees.is_finite() && max_angle_degrees >= 0.0 {
        max_angle_degrees.min(45.0)
    } else {
        10.0
    };
    let center_x = image.width as f64 / 2.0;
    let center_y = image.height as f64 / 2.0;
    let mut candidates = vec![0.0];
    let mut magnitude = 1.0;
    while magnitude <= max_angle + f64::EPSILON {
        candidates.push(-magnitude);
        candidates.push(magnitude);
        magnitude += 1.0;
    }
    let mut best_angle = 0.0;
    let mut best_score = -1.0;
    for angle in candidates {
        let radians = angle.to_radians();
        let sin = radians.sin();
        let cos = radians.cos();
        let bin_span =
            (image.width as f64 * sin.abs() + image.height as f64 * cos.abs()).ceil() as usize + 2;
        let mut bins = vec![0usize; bin_span];
        for y in 0..image.height {
            for x in 0..image.width {
                if image.pixels[y * image.width + x] >= 128 {
                    continue;
                }
                let projected = ((x as f64 - center_x) * sin + (y as f64 - center_y) * cos).round()
                    as i32
                    + (image.height as i32 / 2);
                if projected >= 0 && (projected as usize) < bins.len() {
                    bins[projected as usize] += 1;
                }
            }
        }
        let score: usize = bins.iter().map(|count| count * count).sum();
        if score as f64 > best_score {
            best_score = score as f64;
            best_angle = angle;
        }
    }
    best_angle
}

/// Removes slowly varying shadows by normalizing against local background maxima.
///
/// The background is estimated as the maximum grayscale value in a square
/// window of radius `1..=8`; radius `0` returns a clone. Pixels on a bright
/// background are scaled toward white while ink remains relatively dark.
#[must_use]
pub fn remove_shadows(image: &GrayImage, radius: usize) -> GrayImage {
    if radius == 0 {
        return image.clone();
    }
    let radius = radius.min(8);
    let mut background = vec![0u8; image.pixels.len()];
    for y in 0..image.height {
        let y_start = y.saturating_sub(radius);
        let y_end = (y + radius).min(image.height - 1);
        for x in 0..image.width {
            let x_start = x.saturating_sub(radius);
            let x_end = (x + radius).min(image.width - 1);
            let mut maximum = 0u8;
            for wy in y_start..=y_end {
                for wx in x_start..=x_end {
                    maximum = maximum.max(image.pixels[wy * image.width + wx]);
                }
            }
            background[y * image.width + x] = maximum;
        }
    }
    let pixels = image
        .pixels
        .iter()
        .zip(background)
        .map(|(&pixel, maximum)| {
            if maximum == 0 {
                255
            } else {
                ((u32::from(pixel) * 255 + u32::from(maximum) / 2) / u32::from(maximum)).min(255)
                    as u8
            }
        })
        .collect();
    GrayImage {
        width: image.width,
        height: image.height,
        pixels,
    }
}

/// Rotates a grayscale image around its center using nearest-neighbor sampling.
///
/// Samples outside the source image become white (`255`). Non-finite or zero
/// angles return a clone; positive angles rotate in the projection coordinate
/// convention used by [`estimate_skew_angle`].
#[must_use]
pub fn rotate_gray(image: &GrayImage, angle_degrees: f64) -> GrayImage {
    if !angle_degrees.is_finite() || angle_degrees == 0.0 {
        return image.clone();
    }
    let radians = angle_degrees.to_radians();
    let sin = radians.sin();
    let cos = radians.cos();
    let center_x = (image.width as f64 - 1.0) / 2.0;
    let center_y = (image.height as f64 - 1.0) / 2.0;
    let mut pixels = vec![255u8; image.pixels.len()];
    for y in 0..image.height {
        for x in 0..image.width {
            let dx = x as f64 - center_x;
            let dy = y as f64 - center_y;
            let source_x = cos * dx + sin * dy + center_x;
            let source_y = -sin * dx + cos * dy + center_y;
            if source_x < 0.0
                || source_y < 0.0
                || source_x >= image.width as f64
                || source_y >= image.height as f64
            {
                continue;
            }
            let sx = source_x.round() as usize;
            let sy = source_y.round() as usize;
            if sx < image.width && sy < image.height {
                pixels[y * image.width + x] = image.pixels[sy * image.width + sx];
            }
        }
    }
    GrayImage {
        width: image.width,
        height: image.height,
        pixels,
    }
}

/// Estimates skew and rotates the image to correct it.
///
/// Returns the corrected image and the applied angle in degrees. Invalid
/// maximum angles fall back to `10` degrees.
#[must_use]
pub fn deskew_gray(image: &GrayImage, max_angle_degrees: f64) -> (GrayImage, f64) {
    let angle = estimate_skew_angle(image, max_angle_degrees);
    (rotate_gray(image, angle), angle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_rgb_and_validates_dimensions() {
        let gray = GrayImage::from_rgb(2, 1, &[255, 255, 255, 0, 0, 0]).expect("gray");
        assert_eq!(gray.pixels, vec![255, 0]);
        assert!(matches!(
            GrayImage::new(0, 1, Vec::new()),
            Err(PreprocessError::EmptyDimensions)
        ));
        assert!(matches!(
            GrayImage::from_rgb(1, 1, &[1, 2]),
            Err(PreprocessError::InvalidRgbLength { .. })
        ));
        assert!(matches!(
            GrayImage::new(2, 1, vec![0]),
            Err(PreprocessError::InvalidRgbLength { .. })
        ));
    }

    #[test]
    fn otsu_binarizes_bimodal_image_and_median_removes_speckle() {
        let mut pixels = vec![245u8; 16 * 16];
        for y in 4..12 {
            for x in 4..12 {
                pixels[y * 16 + x] = 15;
            }
        }
        let image = GrayImage::new(16, 16, pixels).expect("image");
        let threshold = otsu_threshold(&image);
        assert!((15..245).contains(&threshold));
        let binary = binarize_otsu(&image);
        assert_eq!(binary.pixels[4 * 16 + 4], 0);
        assert_eq!(binary.pixels[0], 255);
        let mut noisy = binary.clone();
        noisy.pixels[0] = 0;
        let denoised = median_denoise(&noisy, 1);
        assert_eq!(denoised.pixels[0], 255);
        assert_eq!(denoised.pixels[8 * 16 + 8], 0);
        assert_eq!(median_denoise(&noisy, 0), noisy);
    }

    #[test]
    fn estimates_zero_skew_for_horizontal_ink_line() {
        let mut pixels = vec![255u8; 40 * 40];
        for x in 5..35 {
            pixels[20 * 40 + x] = 0;
        }
        let image = GrayImage::new(40, 40, pixels).expect("image");
        let angle = estimate_skew_angle(&image, 10.0);
        assert!(angle.abs() < 0.5, "unexpected angle {angle}");
        let fallback = estimate_skew_angle(&image, f64::NAN);
        assert!(fallback.abs() <= 10.0);
    }

    #[test]
    fn removes_background_gradient_shadows() {
        let mut pixels = vec![0u8; 16 * 16];
        for y in 0..16 {
            for x in 0..16 {
                let gradient = 180 + (x * 40 / 15).min(60) as u8;
                pixels[y * 16 + x] = if (6..10).contains(&x) && (6..10).contains(&y) {
                    25
                } else {
                    gradient
                };
            }
        }
        let image = GrayImage::new(16, 16, pixels).expect("image");
        let cleaned = remove_shadows(&image, 2);
        assert!(cleaned.pixels[0] >= 245);
        assert!(cleaned.pixels[15] >= 245);
        assert!(cleaned.pixels[8 * 16 + 8] < 60);
        assert_eq!(remove_shadows(&image, 0), image);
    }

    #[test]
    fn rotates_gray_and_deskews_horizontal_line_without_error() {
        let mut pixels = vec![255u8; 32 * 32];
        for x in 4..28 {
            pixels[16 * 32 + x] = 0;
        }
        let image = GrayImage::new(32, 32, pixels).expect("image");
        assert_eq!(rotate_gray(&image, 0.0), image);
        let rotated = rotate_gray(&image, 90.0);
        assert_eq!((rotated.width, rotated.height), (32, 32));
        assert!(rotated.pixels.contains(&0));
        let (deskewed, angle) = deskew_gray(&image, 10.0);
        assert!(angle.abs() < 0.5);
        assert_eq!(deskewed, rotate_gray(&image, angle));
        assert_eq!(rotate_gray(&image, f64::NAN), image);
    }
}
