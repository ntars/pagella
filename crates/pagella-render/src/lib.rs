//! Pagella render crate — M1 software rasterizer.
//!
//! Renders PDF pages through the content interpreter onto an RGB canvas and
//! encodes PNG output. Text glyph outlines, clipping, and images are still
//! being expanded.

#![forbid(unsafe_code)]

pub mod canvas;
pub mod diff;
pub mod fallback_font;
pub mod image;
pub mod png;
pub mod text;
pub mod type1;

use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use canvas::{Canvas, flatten_path, stroke_subpaths};
use pagella_pdf::PdfError;
use pagella_pdf::content::interpret_page;
use pagella_pdf::document::{Document, Page};
use pagella_pdf::geom::{
    Color, Device, FillRule, Image, Matrix, Path, Shading, ShadingKind, StrokeStyle, TextRun,
};

/// Human-readable status of the render crate.
pub const RENDER_STATUS: &str = "M1 in progress: paths, strokes, PNG output";

/// Errors produced while rendering a page.
#[derive(Debug)]
pub enum RenderError {
    /// A PDF parsing or interpretation error.
    Pdf(PdfError),
    /// A rendering limitation or invalid parameter.
    Unsupported(String),
}

impl From<PdfError> for RenderError {
    fn from(error: PdfError) -> Self {
        Self::Pdf(error)
    }
}

impl fmt::Display for RenderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pdf(error) => write!(formatter, "{error}"),
            Self::Unsupported(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for RenderError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Pdf(error) => Some(error),
            Self::Unsupported(_) => None,
        }
    }
}

/// A rendered page buffer.
#[derive(Debug, Clone)]
pub struct RenderedPage {
    /// Output width in pixels.
    pub width: usize,
    /// Output height in pixels.
    pub height: usize,
    /// RGB pixels.
    pub rgb: Vec<u8>,
}

/// Renders one page at `dpi` onto a white background.
pub fn render_page(
    document: &Document,
    page: &Page,
    dpi: f64,
) -> Result<RenderedPage, RenderError> {
    if !(1.0..=2400.0).contains(&dpi) {
        return Err(RenderError::Unsupported(format!(
            "dpi {dpi} out of supported range 1..=2400"
        )));
    }
    let scale = dpi / 72.0;
    let rotate = page.rotate.rem_euclid(360);
    let [crop_x0, crop_y0, crop_x1, crop_y1] = page.crop_box;
    let width_pt = (crop_x1 - crop_x0).abs();
    let height_pt = (crop_y1 - crop_y0).abs();
    if width_pt <= 0.0 || height_pt <= 0.0 {
        return Err(RenderError::Unsupported(
            "page has a degenerate crop box".to_owned(),
        ));
    }

    let (out_w, out_h) = if rotate == 90 || rotate == 270 {
        (
            (height_pt * scale).round().max(1.0) as usize,
            (width_pt * scale).round().max(1.0) as usize,
        )
    } else {
        (
            (width_pt * scale).round().max(1.0) as usize,
            (height_pt * scale).round().max(1.0) as usize,
        )
    };
    let internal_w = out_w;
    let internal_h = out_h;
    if internal_w.saturating_mul(internal_h) > 120_000_000 {
        return Err(RenderError::Unsupported(format!(
            "page raster too large: {internal_w}x{internal_h}"
        )));
    }
    let s = scale;

    let base = match rotate {
        90 => Matrix::new(0.0, s, s, 0.0, -crop_y0 * s, -crop_x0 * s),
        180 => Matrix::new(-s, 0.0, 0.0, s, crop_x1 * s, -crop_y0 * s),
        270 => Matrix::new(0.0, -s, -s, 0.0, crop_y1 * s, crop_x1 * s),
        _ => Matrix::new(s, 0.0, 0.0, -s, -crop_x0 * s, crop_y1 * s),
    };

    let mut canvas = Canvas::new(internal_w, internal_h);
    {
        let mut device = PageDevice {
            canvas: &mut canvas,
            base,
            type1_cache: HashMap::new(),
            clip_stack: Vec::new(),
            fill_alpha: 1.0,
            stroke_alpha: 1.0,
        };
        interpret_page(document, page, &mut device)?;
        let _ = pagella_pdf::content::interpret_annotations(document, page, &mut device);
    }
    Ok(RenderedPage {
        width: canvas.width,
        height: canvas.height,
        rgb: canvas.rgb,
    })
}

type ClipSave = (Option<Rc<Vec<u8>>>, f64, f64);

struct PageDevice<'a> {
    canvas: &'a mut Canvas,
    base: Matrix,
    type1_cache: HashMap<usize, Rc<type1::Type1Font>>,
    clip_stack: Vec<ClipSave>,
    fill_alpha: f64,
    stroke_alpha: f64,
}

impl Device for PageDevice<'_> {
    fn fill_path(&mut self, path: &Path, rule: FillRule, color: Color, transform: &Matrix) {
        let full = transform.multiply(&self.base);
        let subpaths = flatten_path(path, &full, 0.2);
        if subpaths.is_empty() {
            return;
        }
        let polygons: Vec<Vec<(f64, f64)>> =
            subpaths.into_iter().map(|subpath| subpath.points).collect();
        let rgb = color_to_rgb(color);
        self.canvas
            .fill_polygons_alpha(&polygons, rgb, rule, self.fill_alpha);
    }

    fn stroke_path(&mut self, path: &Path, style: &StrokeStyle, color: Color, transform: &Matrix) {
        let full = transform.multiply(&self.base);
        let subpaths = flatten_path(path, &full, 0.2);
        if subpaths.is_empty() {
            return;
        }
        let scale = full.determinant().abs().sqrt();
        let polygons = stroke_subpaths(&subpaths, style, scale);
        let rgb = color_to_rgb(color);
        self.canvas
            .fill_polygons_alpha(&polygons, rgb, FillRule::NonZero, self.stroke_alpha);
    }

    fn clip_path(&mut self, path: &Path, rule: FillRule, transform: &Matrix) {
        let full = transform.multiply(&self.base);
        let subpaths = flatten_path(path, &full, 0.2);
        let polygons: Vec<Vec<(f64, f64)>> =
            subpaths.into_iter().map(|subpath| subpath.points).collect();
        self.canvas.intersect_clip(&polygons, rule);
    }

    fn save(&mut self) {
        if self.clip_stack.len() < 256 {
            self.clip_stack
                .push((self.canvas.clip.clone(), self.fill_alpha, self.stroke_alpha));
        }
    }

    fn restore(&mut self) {
        if let Some((clip, fill_alpha, stroke_alpha)) = self.clip_stack.pop() {
            self.canvas.clip = clip;
            self.fill_alpha = fill_alpha;
            self.stroke_alpha = stroke_alpha;
        }
    }

    fn draw_text(&mut self, run: &TextRun) {
        text::render_text(self.canvas, &self.base, run, &mut self.type1_cache);
    }

    fn draw_image(&mut self, image: &Image, transform: &Matrix, fill_color: Color) {
        image::draw_image(
            self.canvas,
            &self.base,
            image,
            transform,
            fill_color,
            self.fill_alpha,
        );
    }

    fn set_graphics_state(&mut self, fill_alpha: f64, stroke_alpha: f64) {
        self.fill_alpha = fill_alpha;
        self.stroke_alpha = stroke_alpha;
    }

    fn fill_shading(&mut self, shading: &Shading, transform: &Matrix) {
        let full = transform.multiply(&self.base);
        let det = full.determinant();
        if det.abs() < 1e-12 {
            return;
        }
        let inverse = Matrix::new(
            full.d / det,
            -full.b / det,
            -full.c / det,
            full.a / det,
            -(full.d * full.e - full.c * full.f) / det,
            -(-full.b * full.e + full.a * full.f) / det,
        );
        let width = self.canvas.width;
        let height = self.canvas.height;
        let alpha = self.fill_alpha;
        for y in 0..height {
            for x in 0..width {
                let (px, py) = inverse.apply(x as f64 + 0.5, y as f64 + 0.5);
                let parameter = shading_parameter(shading, px, py);
                let Some(parameter) = parameter else {
                    continue;
                };
                let Some(color) = shading.color_at(parameter) else {
                    continue;
                };
                let (r, g, b) = color.to_rgb();
                let rgb = [
                    (r.clamp(0.0, 1.0) * 255.0).round() as u8,
                    (g.clamp(0.0, 1.0) * 255.0).round() as u8,
                    (b.clamp(0.0, 1.0) * 255.0).round() as u8,
                ];
                self.canvas.blend(x, y, rgb, alpha);
            }
        }
    }
}

fn shading_parameter(shading: &Shading, x: f64, y: f64) -> Option<f64> {
    match &shading.kind {
        ShadingKind::Axial { start, end } => {
            let dx = end[0] - start[0];
            let dy = end[1] - start[1];
            let length_squared = dx * dx + dy * dy;
            if length_squared < 1e-12 {
                return None;
            }
            Some(((x - start[0]) * dx + (y - start[1]) * dy) / length_squared)
        }
        ShadingKind::Radial {
            start,
            start_radius,
            end,
            end_radius,
        } => {
            let dcx = end[0] - start[0];
            let dcy = end[1] - start[1];
            let dr = end_radius - start_radius;
            let px = x - start[0];
            let py = y - start[1];
            let a = dcx * dcx + dcy * dcy - dr * dr;
            let b = -2.0 * (px * dcx + py * dcy + start_radius * dr);
            let c = px * px + py * py - start_radius * start_radius;
            if a.abs() < 1e-12 {
                if b.abs() < 1e-12 {
                    return None;
                }
                return Some(-c / b);
            }
            let discriminant = b * b - 4.0 * a * c;
            if discriminant < 0.0 {
                return None;
            }
            let root = discriminant.sqrt();
            let t1 = (-b + root) / (2.0 * a);
            let t2 = (-b - root) / (2.0 * a);
            Some(t1.max(t2))
        }
    }
}

fn color_to_rgb(color: Color) -> [u8; 3] {
    let (r, g, b) = color.to_rgb();
    [
        (r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (b.clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_page_with_rectangle() {
        let content = b"1 0 0 rg 10 10 80 80 re f";
        let objects: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R >>".to_vec(),
            {
                let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
                stream.extend_from_slice(content);
                stream.extend_from_slice(b"endstream");
                stream
            },
        ];
        let pdf = build_pdf(&objects);
        let doc = Document::open(pdf).expect("open");
        let pages = doc.pages().expect("pages");
        let rendered = render_page(&doc, &pages[0], 72.0).expect("render");
        assert_eq!(rendered.width, 100);
        assert_eq!(rendered.height, 100);
        // Center pixel is red (PDF rectangle covers 10..90 in user space).
        let index = (50 * rendered.width + 50) * 3;
        assert_eq!(&rendered.rgb[index..index + 3], &[255, 0, 0]);
        // Corner stays white.
        assert_eq!(&rendered.rgb[0..3], &[255, 255, 255]);
    }

    fn build_pdf(objects: &[Vec<u8>]) -> Vec<u8> {
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
            pdf.extend_from_slice(body);
            pdf.extend_from_slice(b"\nendobj\n");
        }
        let xref_offset = pdf.len();
        pdf.extend_from_slice(b"xref\n0 5\n");
        pdf.extend_from_slice(b"0000000000 65535 f \n");
        for offset in &offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(b"trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n");
        pdf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());
        pdf
    }
}
