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
