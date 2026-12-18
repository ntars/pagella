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
    Color, Device, FillRule, Image, Matrix, Path, Pattern, PatternKind, Shading, ShadingKind,
    StrokeStyle, TextRun,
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
            document,
            base,
            type1_cache: HashMap::new(),
            clip_stack: Vec::new(),
            fill_alpha: 1.0,
            stroke_alpha: 1.0,
            pattern_depth: 0,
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
    document: &'a Document,
    base: Matrix,
    type1_cache: HashMap<usize, Rc<type1::Type1Font>>,
    clip_stack: Vec<ClipSave>,
    fill_alpha: f64,
    stroke_alpha: f64,
    pattern_depth: usize,
}

impl PageDevice<'_> {
    fn paint_pattern(
        &mut self,
        polygons: &[Vec<(f64, f64)>],
        rule: FillRule,
        color: Color,
        pattern: &Pattern,
        transform: &Matrix,
    ) {
        if polygons.is_empty() || self.pattern_depth >= 8 {
            return;
        }
        let saved_clip = self.canvas.clip.clone();
        self.canvas.intersect_clip(polygons, rule);
        if self.canvas.clip_bounds() == Some((0, 0, 0, 0)) {
            self.canvas.clip = saved_clip;
            return;
        }
        match &pattern.kind {
            PatternKind::Shading(shading) => {
                let ctm = pattern.matrix.multiply(transform);
                self.fill_shading(shading.as_ref(), &ctm);
            }
            PatternKind::Tiling {
                bbox,
                x_step,
                y_step,
                paint_type,
                content,
                resources,
                ..
            } => {
                let pattern_paint = if *paint_type == 2 { Some(color) } else { None };
                let effective = pattern.matrix.multiply(transform);
                let full = effective.multiply(&self.base);
                if let Some(inverse) = invert_matrix(&full) {
                    let (cx0, cy0, cx1, cy1) = self.canvas.clip_bounds().unwrap_or((
                        0,
                        0,
                        self.canvas.width,
                        self.canvas.height,
                    ));
                    let corners = [
                        inverse.apply(cx0 as f64, cy0 as f64),
                        inverse.apply(cx1 as f64, cy0 as f64),
                        inverse.apply(cx0 as f64, cy1 as f64),
                        inverse.apply(cx1 as f64, cy1 as f64),
                    ];
                    let pmin_x = corners.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
                    let pmax_x = corners
                        .iter()
                        .map(|p| p.0)
                        .fold(f64::NEG_INFINITY, f64::max);
                    let pmin_y = corners.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
                    let pmax_y = corners
                        .iter()
                        .map(|p| p.1)
                        .fold(f64::NEG_INFINITY, f64::max);
                    let bx0 = bbox[0].min(bbox[2]);
                    let bx1 = bbox[0].max(bbox[2]);
                    let by0 = bbox[1].min(bbox[3]);
                    let by1 = bbox[1].max(bbox[3]);
                    let step_x = x_step.abs();
                    let step_y = y_step.abs();
                    if step_x > 1e-9 && step_y > 1e-9 {
                        let i_min = ((pmin_x - bx1) / step_x).floor() as i64 - 1;
                        let i_max = ((pmax_x - bx0) / step_x).ceil() as i64 + 1;
                        let j_min = ((pmin_y - by1) / step_y).floor() as i64 - 1;
                        let j_max = ((pmax_y - by0) / step_y).ceil() as i64 + 1;
                        let count = (i_max - i_min + 1).saturating_mul(j_max - j_min + 1).max(0);
                        if count <= 20_000 {
                            for j in j_min..=j_max {
                                for i in i_min..=i_max {
                                    self.paint_tiling_tile(
                                        bbox,
                                        &effective,
                                        i as f64 * x_step,
                                        j as f64 * y_step,
                                        *paint_type,
                                        pattern_paint,
                                        content,
                                        resources,
                                    );
                                }
                            }
                        } else if (bx1 - bx0).abs() <= 64.0 && (by1 - by0).abs() <= 64.0 {
                            let coarse_x = (bx1 - bx0).abs() * 0.5;
                            let coarse_y = (by1 - by0).abs() * 0.5;
                            if coarse_x > 1e-9 && coarse_y > 1e-9 {
                                let cx0 = ((pmin_x - bx1) / coarse_x).floor() as i64 - 1;
                                let cx1 = ((pmax_x - bx0) / coarse_x).ceil() as i64 + 1;
                                let cy0 = ((pmin_y - by1) / coarse_y).floor() as i64 - 1;
                                let cy1 = ((pmax_y - by0) / coarse_y).ceil() as i64 + 1;
                                let coarse_count =
                                    (cx1 - cx0 + 1).saturating_mul(cy1 - cy0 + 1).max(0);
                                if coarse_count <= 4096 {
                                    for j in cy0..=cy1 {
                                        for i in cx0..=cx1 {
                                            self.paint_tiling_tile(
                                                bbox,
                                                &effective,
                                                i as f64 * coarse_x,
                                                j as f64 * coarse_y,
                                                *paint_type,
                                                pattern_paint,
                                                content,
                                                resources,
                                            );
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        self.canvas.clip = saved_clip;
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_tiling_tile(
        &mut self,
        bbox: &[f64; 4],
        effective: &Matrix,
        tx: f64,
        ty: f64,
        paint_type: u32,
        paint: Option<Color>,
        content: &[u8],
        resources: &pagella_pdf::object::Dict,
    ) {
        let bx0 = bbox[0].min(bbox[2]);
        let bx1 = bbox[0].max(bbox[2]);
        let by0 = bbox[1].min(bbox[3]);
        let by1 = bbox[1].max(bbox[3]);
        let tile_ctm = Matrix::translate(tx, ty).multiply(effective);
        self.save();
        let mut bbox_path = Path::new();
        bbox_path.move_to(bx0, by0);
        bbox_path.line_to(bx1, by0);
        bbox_path.line_to(bx1, by1);
        bbox_path.line_to(bx0, by1);
        bbox_path.close();
        self.clip_path(&bbox_path, FillRule::NonZero, &tile_ctm);
        self.pattern_depth += 1;
        if paint_type == 2 {
            pagella_pdf::content::interpret_stream_with_paint(
                self.document,
                resources,
                content,
                self,
                tile_ctm,
                paint,
            );
        } else {
            pagella_pdf::content::interpret_stream(
                self.document,
                resources,
                content,
                self,
                tile_ctm,
            );
        }
        self.pattern_depth -= 1;
        self.restore();
    }
}

fn fill_mesh_triangle(
    canvas: &mut Canvas,
    triangle: &pagella_pdf::geom::MeshTriangle,
    full: &Matrix,
    bbox: Option<[f64; 4]>,
    inverse_bbox: Option<&Matrix>,
    alpha: f64,
    clip_bounds: (usize, usize, usize, usize),
) {
    let mut points = [(0.0f64, 0.0f64, [0.0f64; 3]); 3];
    for (slot, vertex) in points.iter_mut().zip(triangle.vertices.iter()) {
        let (x, y) = full.apply(vertex.x, vertex.y);
        *slot = (x, y, vertex.color);
    }
    let area = (points[1].0 - points[0].0) * (points[2].1 - points[0].1)
        - (points[2].0 - points[0].0) * (points[1].1 - points[0].1);
    if area.abs() < 1e-12 {
        return;
    }
    let (mut min_x, mut min_y, mut max_x, mut max_y) = clip_bounds;
    let floor_x = points
        .iter()
        .map(|p| p.0)
        .fold(f64::INFINITY, f64::min)
        .floor();
    let floor_y = points
        .iter()
        .map(|p| p.1)
        .fold(f64::INFINITY, f64::min)
        .floor();
    let ceil_x = points
        .iter()
        .map(|p| p.0)
        .fold(f64::NEG_INFINITY, f64::max)
        .ceil();
    let ceil_y = points
        .iter()
        .map(|p| p.1)
        .fold(f64::NEG_INFINITY, f64::max)
        .ceil();
    min_x = min_x.max(floor_x.max(0.0) as usize);
    min_y = min_y.max(floor_y.max(0.0) as usize);
    max_x = max_x.min(ceil_x.max(0.0) as usize);
    max_y = max_y.min(ceil_y.max(0.0) as usize);
    if min_x >= max_x || min_y >= max_y {
        return;
    }
    let inverse_area = 1.0 / area;
    for y in min_y..max_y {
        for x in min_x..max_x {
            let px = x as f64 + 0.5;
            let py = y as f64 + 0.5;
            let w0 = ((points[1].0 - px) * (points[2].1 - py)
                - (points[2].0 - px) * (points[1].1 - py))
                * inverse_area;
            let w1 = ((points[2].0 - px) * (points[0].1 - py)
                - (points[0].0 - px) * (points[2].1 - py))
                * inverse_area;
            let w2 = 1.0 - w0 - w1;
            if w0 < -1e-9 || w1 < -1e-9 || w2 < -1e-9 {
                continue;
            }
            if let (Some(bbox), Some(inverse)) = (bbox, inverse_bbox) {
                let (sx, sy) = inverse.apply(px, py);
                if sx < bbox[0] || sx > bbox[2] || sy < bbox[1] || sy > bbox[3] {
                    continue;
                }
            }
            let r =
                (w0 * points[0].2[0] + w1 * points[1].2[0] + w2 * points[2].2[0]).clamp(0.0, 1.0);
            let g =
                (w0 * points[0].2[1] + w1 * points[1].2[1] + w2 * points[2].2[1]).clamp(0.0, 1.0);
            let b =
                (w0 * points[0].2[2] + w1 * points[1].2[2] + w2 * points[2].2[2]).clamp(0.0, 1.0);
            let rgb = [
                (r * 255.0).round() as u8,
                (g * 255.0).round() as u8,
                (b * 255.0).round() as u8,
            ];
            canvas.blend(x, y, rgb, alpha);
        }
    }
}

fn invert_matrix(matrix: &Matrix) -> Option<Matrix> {
    let det = matrix.determinant();
    if det.abs() < 1e-12 {
        return None;
    }
    Some(Matrix::new(
        matrix.d / det,
        -matrix.b / det,
        -matrix.c / det,
        matrix.a / det,
        -(matrix.d * matrix.e - matrix.c * matrix.f) / det,
        -(-matrix.b * matrix.e + matrix.a * matrix.f) / det,
    ))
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
        let alpha = self.fill_alpha;
        if let ShadingKind::Mesh(mesh) = &shading.kind {
            let full = mesh.matrix.multiply(transform).multiply(&self.base);
            let inverse_bbox = mesh.bbox.as_ref().and_then(|_| invert_matrix(&full));
            let clip_bounds =
                self.canvas
                    .clip_bounds()
                    .unwrap_or((0, 0, self.canvas.width, self.canvas.height));
            for triangle in &mesh.triangles {
                fill_mesh_triangle(
                    self.canvas,
                    triangle,
                    &full,
                    mesh.bbox,
                    inverse_bbox.as_ref(),
                    alpha,
                    clip_bounds,
                );
            }
            return;
        }
        if let ShadingKind::Function {
            domain,
            matrix,
            bbox,
        } = &shading.kind
        {
            let full = matrix.multiply(transform).multiply(&self.base);
            let Some(inverse) = invert_matrix(&full) else {
                return;
            };
            let (mut min_x, mut min_y, mut max_x, mut max_y) = self
                .canvas
                .clip_bounds()
                .unwrap_or((0, 0, self.canvas.width, self.canvas.height));
            if let Some(bbox) = bbox {
                let corners = [
                    full.apply(bbox[0], bbox[1]),
                    full.apply(bbox[2], bbox[1]),
                    full.apply(bbox[0], bbox[3]),
                    full.apply(bbox[2], bbox[3]),
                ];
                min_x = min_x.max(
                    corners
                        .iter()
                        .map(|p| p.0)
                        .fold(f64::INFINITY, f64::min)
                        .floor()
                        .max(0.0) as usize,
                );
                min_y = min_y.max(
                    corners
                        .iter()
                        .map(|p| p.1)
                        .fold(f64::INFINITY, f64::min)
                        .floor()
                        .max(0.0) as usize,
                );
                max_x = max_x.min(
                    corners
                        .iter()
                        .map(|p| p.0)
                        .fold(f64::NEG_INFINITY, f64::max)
                        .ceil()
                        .max(0.0) as usize,
                );
                max_y = max_y.min(
                    corners
                        .iter()
                        .map(|p| p.1)
                        .fold(f64::NEG_INFINITY, f64::max)
                        .ceil()
                        .max(0.0) as usize,
                );
            }
            for y in min_y..max_y {
                for x in min_x..max_x {
                    let (sx, sy) = inverse.apply(x as f64 + 0.5, y as f64 + 0.5);
                    if sx < domain[0] || sx > domain[1] || sy < domain[2] || sy > domain[3] {
                        continue;
                    }
                    if let Some(bbox) = bbox {
                        if sx < bbox[0] || sx > bbox[2] || sy < bbox[1] || sy > bbox[3] {
                            continue;
                        }
                    }
                    let Some(function) = shading.function.as_ref() else {
                        continue;
                    };
                    let outputs = function.eval_inputs(&[sx, sy]);
                    let color = shading.color_space.to_color(&outputs);
                    let (r, g, b) = color.to_rgb();
                    let rgb = [
                        (r.clamp(0.0, 1.0) * 255.0).round() as u8,
                        (g.clamp(0.0, 1.0) * 255.0).round() as u8,
                        (b.clamp(0.0, 1.0) * 255.0).round() as u8,
                    ];
                    self.canvas.blend(x, y, rgb, alpha);
                }
            }
            return;
        }
        let full = transform.multiply(&self.base);
        let Some(inverse) = invert_matrix(&full) else {
            return;
        };
        let (mut min_x, mut min_y, mut max_x, mut max_y) =
            self.canvas
                .clip_bounds()
                .unwrap_or((0, 0, self.canvas.width, self.canvas.height));
        if let Some(bounds) = shading_device_bounds(shading, &full) {
            min_x = min_x.max(bounds.0.floor().max(0.0) as usize);
            min_y = min_y.max(bounds.1.floor().max(0.0) as usize);
            max_x = max_x.min(bounds.2.ceil().max(0.0) as usize);
            max_y = max_y.min(bounds.3.ceil().max(0.0) as usize);
        }
        for y in min_y..max_y {
            for x in min_x..max_x {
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

    fn fill_path_pattern(
        &mut self,
        path: &Path,
        rule: FillRule,
        color: Color,
        pattern: &Pattern,
        transform: &Matrix,
    ) {
        let full = transform.multiply(&self.base);
        let subpaths = flatten_path(path, &full, 0.2);
        if subpaths.is_empty() {
            return;
        }
        let polygons: Vec<Vec<(f64, f64)>> =
            subpaths.into_iter().map(|subpath| subpath.points).collect();
        self.paint_pattern(&polygons, rule, color, pattern, transform);
    }

    fn stroke_path_pattern(
        &mut self,
        path: &Path,
        style: &StrokeStyle,
        color: Color,
        pattern: &Pattern,
        transform: &Matrix,
    ) {
        let full = transform.multiply(&self.base);
        let subpaths = flatten_path(path, &full, 0.2);
        if subpaths.is_empty() {
            return;
        }
        let scale = full.determinant().abs().sqrt();
        let polygons = stroke_subpaths(&subpaths, style, scale);
        self.paint_pattern(&polygons, FillRule::NonZero, color, pattern, transform);
    }
}

/// Conservative device-space bounds of a radial shading; `None` for axial.
fn shading_device_bounds(shading: &Shading, transform: &Matrix) -> Option<(f64, f64, f64, f64)> {
    if shading.extend[0] || shading.extend[1] {
        return None;
    }
    let ShadingKind::Radial {
        start,
        start_radius,
        end,
        end_radius,
    } = &shading.kind
    else {
        return None;
    };
    let min_x = (start[0] - start_radius).min(end[0] - end_radius);
    let max_x = (start[0] + start_radius).max(end[0] + end_radius);
    let min_y = (start[1] - start_radius).min(end[1] - end_radius);
    let max_y = (start[1] + start_radius).max(end[1] + end_radius);
    let corners = [
        transform.apply(min_x, min_y),
        transform.apply(max_x, min_y),
        transform.apply(min_x, max_y),
        transform.apply(max_x, max_y),
    ];
    let min_x = corners
        .iter()
        .map(|point| point.0)
        .fold(f64::INFINITY, f64::min);
    let max_x = corners
        .iter()
        .map(|point| point.0)
        .fold(f64::NEG_INFINITY, f64::max);
    let min_y = corners
        .iter()
        .map(|point| point.1)
        .fold(f64::INFINITY, f64::min);
    let max_y = corners
        .iter()
        .map(|point| point.1)
        .fold(f64::NEG_INFINITY, f64::max);
    Some((min_x, min_y, max_x, max_y))
}

fn shading_parameter(shading: &Shading, x: f64, y: f64) -> Option<f64> {
    match &shading.kind {
        ShadingKind::Function { .. } | ShadingKind::Mesh(_) => None,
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
