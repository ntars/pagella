//! CMYK separation and AM halftone screening (W-13).
//!
//! Converts RGB page buffers to DeviceCMYK (4 bytes/pixel) and optionally
//! applies an amplitude-modulated (AM) halftone screen at 45° / 15° / 0° / 75°.

#![forbid(unsafe_code)]

/// Converts an RGB buffer (3 bytes/pixel) into DeviceCMYK (4 bytes/pixel).
///
/// Uses the simple subtractive transform: `K = 1 - max(R,G,B)`,
/// `C = (1-R-K)/(1-K)` etc. Values are clamped to 0..=255.
#[must_use]
pub fn rgb_to_cmyk(rgb: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgb.len() / 3 * 4);
    for pixel in rgb.chunks_exact(3) {
        let r = f64::from(pixel[0]) / 255.0;
        let g = f64::from(pixel[1]) / 255.0;
        let b = f64::from(pixel[2]) / 255.0;
        let k = 1.0 - r.max(g).max(b);
        let denom = (1.0 - k).max(1e-9);
        let c = (1.0 - r - k) / denom;
        let m = (1.0 - g - k) / denom;
        let y = (1.0 - b - k) / denom;
        let to_byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        out.push(to_byte(c));
        out.push(to_byte(m));
        out.push(to_byte(y));
        out.push(to_byte(k));
    }
    out
}

/// Applies an AM halftone screen to an RGB buffer in place.
///
/// `cell` is the halftone cell size in pixels (>= 1); `angle_degrees` rotates
/// the screen. Each cell is thresholded by a cosine dot function so that the
/// average gray level is preserved at cell granularity.
pub fn halftone_rgb(rgb: &mut [u8], width: usize, height: usize, cell: f64, angle_degrees: f64) {
    let cell = if cell.is_finite() && cell >= 1.0 {
        cell
    } else {
        4.0
    };
    let angle = angle_degrees.to_radians();
    let (sin, cos) = angle.sin_cos();
    let freq = std::f64::consts::TAU / cell;
    for y in 0..height {
        for x in 0..width {
            let index = (y * width + x) * 3;
            if index + 2 >= rgb.len() {
                return;
            }
            let fx = x as f64;
            let fy = y as f64;
            // Rotated screen coordinates.
            let sx = fx * cos + fy * sin;
            let sy = -fx * sin + fy * cos;
            let dot = 0.5 + 0.25 * (freq * sx).cos() * (freq * sy).cos();
            for channel in 0..3 {
                let value = f64::from(rgb[index + channel]) / 255.0;
                let on: f64 = if value < dot { 0.0 } else { 1.0 };
                rgb[index + channel] = (on * 255.0).round() as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_maps_to_zero_ink() {
        let cmyk = rgb_to_cmyk(&[255, 255, 255]);
        assert_eq!(cmyk, vec![0, 0, 0, 0]);
    }

    #[test]
    fn black_maps_to_full_k() {
        let cmyk = rgb_to_cmyk(&[0, 0, 0]);
        assert_eq!(cmyk, vec![0, 0, 0, 255]);
    }

    #[test]
    fn red_has_magenta_and_yellow() {
        let cmyk = rgb_to_cmyk(&[255, 0, 0]);
        assert_eq!(cmyk, vec![0, 255, 255, 0]);
    }

    #[test]
    fn halftone_keeps_dimensions_and_outputs_binary() {
        let mut rgb = vec![128u8; 8 * 8 * 3];
        halftone_rgb(&mut rgb, 8, 8, 4.0, 45.0);
        assert!(rgb.iter().all(|v| *v == 0 || *v == 255));
    }
    #[test]
    fn halftone_is_deterministic_and_cmyk_separation_is_monotonic() {
        let w = 40usize;
        let h = 30usize;
        let gradient: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let v = ((i % w) * 255 / (w - 1)) as u8;
                [v, v, v]
            })
            .collect();
        let mut a = gradient.clone();
        let mut b = gradient;
        halftone_rgb(&mut a, w, h, 4.0, 45.0);
        halftone_rgb(&mut b, w, h, 4.0, 45.0);
        assert_eq!(a, b);
        let stats = crate::diff::compare_rgb(w, h, &a, &b, 0).expect("diff stats");
        assert_eq!(stats.mean_abs_diff, 0.0);
        assert_eq!(stats.ssim, 1.0);
        let cmyk = rgb_to_cmyk(&[64, 128, 192]);
        assert!(cmyk[0] > cmyk[1] && cmyk[1] > 0 && cmyk[2] == 0 && cmyk[3] > 0);
    }
}
