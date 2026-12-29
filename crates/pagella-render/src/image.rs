//! Image painting with affine transforms, alpha, and stencil masks.

use pagella_pdf::geom::{Color, Image, Matrix};

use crate::canvas::Canvas;

/// Paints `image` into the unit square transformed by `transform`.
pub fn draw_image(
    canvas: &mut Canvas,
    base: &Matrix,
    image: &Image,
    transform: &Matrix,
    fill_color: Color,
    overall_alpha: f64,
) {
    if overall_alpha <= 0.0 {
        return;
    }
    if image.width == 0 || image.height == 0 {
        return;
    }
    let full = transform.multiply(base);
    let determinant = full.determinant();
    if determinant.abs() < 1e-12 {
        return;
    }

    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for (x, y) in corners {
        let (device_x, device_y) = full.apply(x, y);
        min_x = min_x.min(device_x);
        max_x = max_x.max(device_x);
        min_y = min_y.min(device_y);
        max_y = max_y.max(device_y);
    }
    let start_x = (min_x.floor().max(0.0) as usize).min(canvas.width);
    let end_x = (max_x.ceil().min(canvas.width as f64) as usize).min(canvas.width);
    let start_y = (min_y.floor().max(0.0) as usize).min(canvas.height);
    let end_y = (max_y.ceil().min(canvas.height as f64) as usize).min(canvas.height);
    if start_x >= end_x || start_y >= end_y {
        return;
    }

    let (fill_r, fill_g, fill_b) = fill_color.to_rgb();
    let fill_rgb = [
        (fill_r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (fill_g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (fill_b.clamp(0.0, 1.0) * 255.0).round() as u8,
    ];

    for pixel_y in start_y..end_y {
        for pixel_x in start_x..end_x {
            let device_x = pixel_x as f64 + 0.5;
            let device_y = pixel_y as f64 + 0.5;
            let dx = device_x - full.e;
            let dy = device_y - full.f;
            let u = (full.d * dx - full.c * dy) / determinant;
            let v = (-full.b * dx + full.a * dy) / determinant;
            if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                continue;
            }
            let (red, green, blue, alpha) = sample(image, u, v, fill_rgb);
            if alpha == 0 {
                continue;
            }
            let alpha_f = f64::from(alpha) / 255.0 * overall_alpha;
            let color = if image.is_mask {
                fill_rgb
            } else {
                [red, green, blue]
            };
            if canvas.knockout_backdrop.is_some() {
                canvas.blend_knockout(pixel_x, pixel_y, color, alpha_f);
            } else {
                canvas.blend(pixel_x, pixel_y, color, alpha_f);
            }
        }
    }
}

fn sample(image: &Image, u: f64, v: f64, fill: [u8; 3]) -> (u8, u8, u8, u8) {
    let column = (u * image.width as f64).clamp(0.0, image.width as f64 - 1e-9);
    let row = ((1.0 - v) * image.height as f64).clamp(0.0, image.height as f64 - 1e-9);
    if image.interpolate {
        let x0 = column.floor() as usize;
        let y0 = row.floor() as usize;
        let x1 = (x0 + 1).min(image.width - 1);
        let y1 = (y0 + 1).min(image.height - 1);
        let fx = column - x0 as f64;
        let fy = row - y0 as f64;
        let tap = |x: usize, y: usize| {
            let index = (y * image.width + x) * 3;
            let (r, g, b) = if image.is_mask {
                (fill[0], fill[1], fill[2])
            } else {
                (image.rgb[index], image.rgb[index + 1], image.rgb[index + 2])
            };
            let alpha = image
                .alpha
                .as_ref()
                .map_or(255u8, |alpha| alpha[y * image.width + x]);
            (f64::from(r), f64::from(g), f64::from(b), f64::from(alpha))
        };
        let (r00, g00, b00, a00) = tap(x0, y0);
        let (r10, g10, b10, a10) = tap(x1, y0);
        let (r01, g01, b01, a01) = tap(x0, y1);
        let (r11, g11, b11, a11) = tap(x1, y1);
        let mix = |a: f64, b: f64, c: f64, d: f64| {
            (a * (1.0 - fx) + b * fx) * (1.0 - fy) + (c * (1.0 - fx) + d * fx) * fy
        };
        return (
            mix(r00, r10, r01, r11).round() as u8,
            mix(g00, g10, g01, g11).round() as u8,
            mix(b00, b10, b01, b11).round() as u8,
            mix(a00, a10, a01, a11).round() as u8,
        );
    }
    let x = column as usize;
    let y = row as usize;
    let index = (y * image.width + x) * 3;
    let (r, g, b) = if image.is_mask {
        (fill[0], fill[1], fill[2])
    } else {
        (image.rgb[index], image.rgb[index + 1], image.rgb[index + 2])
    };
    let alpha = image
        .alpha
        .as_ref()
        .map_or(255u8, |alpha| alpha[y * image.width + x]);
    (r, g, b, alpha)
}

#[cfg(test)]
mod image_draw_tests {
    use super::*;
    use pagella_pdf::geom::{Color, Image, Matrix};

    fn canvas_for(_image: &Image) -> Canvas {
        Canvas::new(64, 64)
    }

    #[test]
    fn draw_image_early_returns() {
        let mut canvas = canvas_for(&Image {
            width: 1,
            height: 1,
            rgb: vec![0, 0, 0],
            alpha: None,
            is_mask: false,
            interpolate: false,
        });
        // Zero alpha
        draw_image(
            &mut canvas,
            &Matrix::identity(),
            &Image {
                width: 1,
                height: 1,
                rgb: vec![0, 0, 0],
                alpha: None,
                is_mask: false,
                interpolate: false,
            },
            &Matrix::identity(),
            Color::Gray(0.0),
            0.0,
        );
        // Zero dimensions
        let mut canvas = canvas_for(&Image {
            width: 0,
            height: 1,
            rgb: vec![],
            alpha: None,
            is_mask: false,
            interpolate: false,
        });
        draw_image(
            &mut canvas,
            &Matrix::identity(),
            &Image {
                width: 0,
                height: 1,
                rgb: vec![],
                alpha: None,
                is_mask: false,
                interpolate: false,
            },
            &Matrix::identity(),
            Color::Gray(0.0),
            1.0,
        );
        // Degenerate transform
        let mut canvas = canvas_for(&Image {
            width: 1,
            height: 1,
            rgb: vec![0, 0, 0],
            alpha: None,
            is_mask: false,
            interpolate: false,
        });
        draw_image(
            &mut canvas,
            &Matrix::identity(),
            &Image {
                width: 1,
                height: 1,
                rgb: vec![0, 0, 0],
                alpha: None,
                is_mask: false,
                interpolate: false,
            },
            &Matrix::scale(0.0, 1.0),
            Color::Gray(0.0),
            1.0,
        );
        // Transform fully off-canvas
        let image = Image {
            width: 2,
            height: 2,
            rgb: vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12],
            alpha: None,
            is_mask: false,
            interpolate: false,
        };
        let mut canvas = canvas_for(&image);
        draw_image(
            &mut canvas,
            &Matrix::identity(),
            &image,
            &Matrix::translate(1000.0, 1000.0),
            Color::Gray(0.0),
            1.0,
        );
    }

    #[test]
    fn draw_image_paints_red_pixels() {
        let image = Image {
            width: 2,
            height: 2,
            rgb: vec![255, 0, 0, 255, 0, 0, 255, 0, 0, 255, 0, 0],
            alpha: None,
            is_mask: false,
            interpolate: false,
        };
        let mut canvas = canvas_for(&image);
        draw_image(
            &mut canvas,
            &Matrix::identity(),
            &image,
            &Matrix::translate(10.0, 10.0),
            Color::Gray(1.0),
            1.0,
        );
        let index = (10 * 64 + 10) * 3;
        assert_eq!(&canvas.rgb[index..index + 3], &[255, 0, 0]);
    }

    #[test]
    fn draw_image_alpha_mask_and_blend() {
        // 1x1 opaque mask: the pixel must take the fill color.
        let image = Image {
            width: 1,
            height: 1,
            rgb: vec![],
            alpha: Some(vec![255]),
            is_mask: true,
            interpolate: false,
        };
        let mut canvas = canvas_for(&image);
        draw_image(
            &mut canvas,
            &Matrix::identity(),
            &image,
            &Matrix::translate(5.0, 5.0),
            Color::Rgb(0.0, 1.0, 0.0),
            1.0,
        );
        let index = (5 * 64 + 5) * 3;
        assert_eq!(&canvas.rgb[index..index + 3], &[0, 255, 0]);

        // 1x1 transparent mask: the pixel keeps the white canvas default.
        let image = Image {
            width: 1,
            height: 1,
            rgb: vec![],
            alpha: Some(vec![0]),
            is_mask: true,
            interpolate: false,
        };
        let mut canvas = canvas_for(&image);
        draw_image(
            &mut canvas,
            &Matrix::identity(),
            &image,
            &Matrix::translate(5.0, 5.0),
            Color::Rgb(0.0, 1.0, 0.0),
            1.0,
        );
        let index = (5 * 64 + 5) * 3;
        assert_eq!(&canvas.rgb[index..index + 3], &[255, 255, 255]);

        // Half alpha blends with the white background.
        let image = Image {
            width: 1,
            height: 1,
            rgb: vec![255, 0, 0],
            alpha: Some(vec![128]),
            is_mask: false,
            interpolate: false,
        };
        let mut canvas = canvas_for(&image);
        draw_image(
            &mut canvas,
            &Matrix::identity(),
            &image,
            &Matrix::translate(5.0, 5.0),
            Color::Gray(1.0),
            1.0,
        );
        let index = (5 * 64 + 5) * 3;
        let blended = &canvas.rgb[index..index + 3];
        assert!(
            blended[0] > 200 && 100 < blended[1] && blended[1] < 160,
            "{blended:?}"
        );
    }

    #[test]
    fn draw_image_interpolated_sampling() {
        let image = Image {
            width: 4,
            height: 4,
            rgb: (0..48).collect(),
            alpha: None,
            is_mask: false,
            interpolate: true,
        };
        let mut canvas = canvas_for(&image);
        draw_image(
            &mut canvas,
            &Matrix::identity(),
            &image,
            &Matrix::translate(8.0, 8.0),
            Color::Gray(1.0),
            1.0,
        );
        // Interior pixel must have been written.
        let index = (9 * 64 + 9) * 3;
        assert!(!canvas.rgb[index..index + 3].iter().all(|b| *b == 0));
    }

    #[test]
    fn sample_clamps_u_v_and_direct_lookup() {
        let image = Image {
            width: 2,
            height: 2,
            rgb: vec![10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120],
            alpha: Some(vec![255, 200, 100, 0]),
            is_mask: false,
            interpolate: false,
        };
        // u=0, v=1 -> top-left pixel
        assert_eq!(sample(&image, 0.0, 1.0, [0; 3]), (10, 20, 30, 255));
        // u=1, v=0 -> corner pixel (1,1)
        assert_eq!(sample(&image, 1.0, 0.0, [0; 3]), (100, 110, 120, 0));
        // Out-of-range u/v clamp to the boundary pixels.
        assert_eq!(sample(&image, 5.0, 5.0, [0; 3]), (40, 50, 60, 200));
        assert_eq!(sample(&image, -5.0, -5.0, [0; 3]), (70, 80, 90, 100));
        assert_eq!(sample(&image, 5.0, 5.0, [9, 8, 7]), (40, 50, 60, 200));
        // Mask uses the fill color.
        let mask = Image {
            width: 1,
            height: 1,
            rgb: vec![],
            alpha: None,
            is_mask: true,
            interpolate: false,
        };
        assert_eq!(sample(&mask, 0.0, 1.0, [9, 8, 7]), (9, 8, 7, 255));
    }

    #[test]
    fn draw_image_interpolates_gradient_and_nearest_samples() {
        // A 4x4 gradient: left column black, right column white.
        let mut rgb = vec![0u8; 4 * 4 * 3];
        for y in 0..4 {
            for x in 0..4 {
                let value = (x * 63 / 3) as u8;
                rgb[(y * 4 + x) * 3] = value;
                rgb[(y * 4 + x) * 3 + 1] = value;
                rgb[(y * 4 + x) * 3 + 2] = value;
            }
        }
        for interpolate in [false, true] {
            let image = Image {
                width: 4,
                height: 4,
                rgb: rgb.clone(),
                alpha: None,
                is_mask: false,
                interpolate,
            };
            let mut canvas = canvas_for(&image);
            draw_image(
                &mut canvas,
                &Matrix::identity(),
                &image,
                &Matrix::new(8.0, 0.0, 0.0, 8.0, 10.0, 10.0),
                Color::Gray(1.0),
                1.0,
            );
            // A pixel near the left edge is dark, near the right edge is light.
            let left = &canvas.rgb[((12 * 64) + 11) * 3..((12 * 64) + 11) * 3 + 3];
            let right = &canvas.rgb[((12 * 64) + 18) * 3..((12 * 64) + 18) * 3 + 3];
            assert!(
                left[0] < 60,
                "left pixel should be dark: {left:?} interpolate={interpolate}"
            );
            assert!(
                right[0] > 180,
                "right pixel should be light: {right:?} interpolate={interpolate}"
            );
        }
    }

    #[test]
    fn draw_image_degenerate_transform_and_out_of_canvas() {
        let image = Image {
            width: 2,
            height: 2,
            rgb: vec![255, 0, 0, 255, 0, 0, 255, 0, 0, 255, 0, 0],
            alpha: None,
            is_mask: false,
            interpolate: false,
        };
        // Zero-determinant transform paints nothing.
        let mut canvas = canvas_for(&image);
        draw_image(
            &mut canvas,
            &Matrix::identity(),
            &image,
            &Matrix::new(0.0, 0.0, 0.0, 0.0, 10.0, 10.0),
            Color::Gray(1.0),
            1.0,
        );
        assert!(canvas.rgb.iter().all(|&byte| byte == 255));
        // A transform fully outside the canvas paints nothing.
        let mut canvas = canvas_for(&image);
        draw_image(
            &mut canvas,
            &Matrix::identity(),
            &image,
            &Matrix::new(10.0, 0.0, 0.0, 10.0, 500.0, 500.0),
            Color::Gray(1.0),
            1.0,
        );
        assert!(canvas.rgb.iter().all(|&byte| byte == 255));
    }

    #[test]
    fn draw_image_respects_knockout_backdrop() {
        let image = Image {
            width: 2,
            height: 2,
            rgb: vec![255, 0, 0, 255, 0, 0, 255, 0, 0, 255, 0, 0],
            alpha: None,
            is_mask: false,
            interpolate: false,
        };
        let mut canvas = canvas_for(&image);
        canvas.knockout_backdrop = Some([0, 0, 255]);
        draw_image(
            &mut canvas,
            &Matrix::identity(),
            &image,
            &Matrix::new(8.0, 0.0, 0.0, 8.0, 10.0, 10.0),
            Color::Gray(1.0),
            1.0,
        );
        // The painted region must not blend with the backdrop: a pixel inside
        // the image is the pure red image pixel, not a red-blue mix.
        let index = (12 * 64 + 12) * 3;
        let pixel = &canvas.rgb[index..index + 3];
        assert_eq!(pixel[0], 255, "knockout should keep source red: {pixel:?}");
    }
}
