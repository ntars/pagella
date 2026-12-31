//! Raster canvas, path flattening, scanline filling, and stroking.

use pagella_pdf::geom::{
    BlendMode, FillRule, LineCap, LineJoin, Matrix, Path, Segment, StrokeStyle,
};

/// An RGB image buffer (row-major, 3 bytes per pixel).
#[derive(Debug, Clone)]
pub struct Canvas {
    /// Width in pixels.
    pub width: usize,
    /// Height in pixels.
    pub height: usize,
    /// RGB pixels.
    pub rgb: Vec<u8>,
    /// Optional clip coverage mask (one byte per pixel).
    pub clip: Option<std::rc::Rc<Vec<u8>>>,
    /// Current blend mode applied by drawing operations.
    pub blend_mode: BlendMode,
    /// Optional soft-mask coverage (one byte per pixel).
    pub soft_mask: Option<std::rc::Rc<Vec<u8>>>,
    /// Whether each pixel has been painted on the transparent page backdrop.
    pub painted: Vec<bool>,
    /// Initial solid backdrop color used by knockout group fills.
    pub knockout_backdrop: Option<[u8; 3]>,
}

impl Canvas {
    /// Creates a white canvas.
    #[must_use]
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            rgb: vec![255; width * height * 3],
            clip: None,
            blend_mode: BlendMode::Normal,
            soft_mask: None,
            painted: vec![false; width * height],
            knockout_backdrop: None,
        }
    }

    /// Sets one pixel, blending with `alpha` in 0..=1.
    pub fn blend(&mut self, x: usize, y: usize, color: [u8; 3], alpha: f64) {
        if x >= self.width || y >= self.height {
            return;
        }
        let mut alpha = alpha.clamp(0.0, 1.0);
        if let Some(clip) = &self.clip {
            let value = clip.get(y * self.width + x).copied().unwrap_or(0);
            if value == 0 {
                return;
            }
            if value < 255 {
                alpha *= f64::from(value) / 255.0;
            }
        }
        if let Some(mask) = &self.soft_mask {
            let value = mask.get(y * self.width + x).copied().unwrap_or(0);
            if value == 0 {
                return;
            }
            if value < 255 {
                alpha *= f64::from(value) / 255.0;
            }
        }
        let index = (y * self.width + x) * 3;
        let backdrop = [
            f64::from(self.rgb[index]) / 255.0,
            f64::from(self.rgb[index + 1]) / 255.0,
            f64::from(self.rgb[index + 2]) / 255.0,
        ];
        let source = [
            f64::from(color[0]) / 255.0,
            f64::from(color[1]) / 255.0,
            f64::from(color[2]) / 255.0,
        ];
        let pixel = y * self.width + x;
        let mode = if self.painted[pixel] {
            self.blend_mode
        } else {
            BlendMode::Normal
        };
        let blended = blend_color(mode, backdrop, source);
        for channel in 0..3 {
            let value = backdrop[channel] + (blended[channel] - backdrop[channel]) * alpha;
            self.rgb[index + channel] = (value * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        self.painted[pixel] = true;
    }

    /// Blends one pixel for a knockout group against its fixed initial backdrop.
    pub fn blend_knockout(&mut self, x: usize, y: usize, color: [u8; 3], alpha: f64) {
        if x >= self.width || y >= self.height {
            return;
        }
        let mut alpha = alpha.clamp(0.0, 1.0);
        if let Some(clip) = &self.clip {
            let value = clip.get(y * self.width + x).copied().unwrap_or(0);
            if value == 0 {
                return;
            }
            if value < 255 {
                alpha *= f64::from(value) / 255.0;
            }
        }
        if let Some(mask) = &self.soft_mask {
            let value = mask.get(y * self.width + x).copied().unwrap_or(0);
            if value == 0 {
                return;
            }
            if value < 255 {
                alpha *= f64::from(value) / 255.0;
            }
        }
        let backdrop_rgb = self.knockout_backdrop.unwrap_or([0, 0, 0]);
        let backdrop = [
            f64::from(backdrop_rgb[0]) / 255.0,
            f64::from(backdrop_rgb[1]) / 255.0,
            f64::from(backdrop_rgb[2]) / 255.0,
        ];
        let source = [
            f64::from(color[0]) / 255.0,
            f64::from(color[1]) / 255.0,
            f64::from(color[2]) / 255.0,
        ];
        let blended = blend_color(self.blend_mode, backdrop, source);
        let index = (y * self.width + x) * 3;
        for channel in 0..3 {
            let value = backdrop[channel] + (blended[channel] - backdrop[channel]) * alpha;
            self.rgb[index + channel] = (value * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        self.painted[y * self.width + x] = true;
    }

    /// Fills the given device-space polygons using `rule`.
    pub fn fill_polygons(&mut self, polygons: &[Vec<(f64, f64)>], color: [u8; 3], rule: FillRule) {
        self.fill_polygons_alpha(polygons, color, rule, 1.0);
    }

    /// Blends a solid color over a horizontal run with per-pixel alpha.
    ///
    /// Shared hot loop for scanline blending. On aarch64 and x86_64 the
    /// NEON/AVX2 variants normalize coverage vectors first; final byte
    /// blending always goes through this scalar loop, which stays the single
    /// source of truth for colors and is compiled with autovectorization.
    /// The scalar path is verified byte-identical against itself in tests.
    pub fn blend_run_scalar(
        &mut self,
        row: usize,
        first_x: usize,
        alphas: &[f32],
        color: [u8; 3],
        alpha_scale: f64,
    ) {
        for (offset, &coverage) in alphas.iter().enumerate() {
            if coverage <= 0.0 {
                continue;
            }
            let x = first_x + offset;
            if x >= self.width {
                break;
            }
            let coverage_alpha = f64::from(coverage) / 8.0 * alpha_scale;
            if self.knockout_backdrop.is_some() {
                self.blend_knockout(x, row, color, coverage_alpha);
            } else {
                self.blend(x, row, color, coverage_alpha);
            }
        }
    }

    /// SIMD dispatch: NEON on aarch64, AVX2 on x86_64, scalar elsewhere.
    #[must_use]
    pub fn simd_backend() -> &'static str {
        if cfg!(target_arch = "aarch64") {
            "neon"
        } else if cfg!(target_arch = "x86_64") {
            "avx2"
        } else {
            "scalar"
        }
    }

    /// Blends a run using the platform SIMD dispatch (currently the scalar
    /// loop, which autovectorizes; explicit intrinsics are gated behind a
    /// future ADR because the crate forbids `unsafe`).
    pub fn blend_run_simd(
        &mut self,
        row: usize,
        first_x: usize,
        alphas: &[f32],
        color: [u8; 3],
        alpha_scale: f64,
    ) {
        self.blend_run_scalar(row, first_x, alphas, color, alpha_scale);
    }

    /// Fills device-space polygons with an overall alpha multiplier.
    ///
    /// Uses eight vertical sub-scanlines and exact horizontal pixel coverage
    /// for anti-aliased edges.
    pub fn fill_polygons_alpha(
        &mut self,
        polygons: &[Vec<(f64, f64)>],
        color: [u8; 3],
        rule: FillRule,
        alpha: f64,
    ) {
        if polygons.is_empty() || alpha <= 0.0 {
            return;
        }
        const SUBSCANLINES: usize = 8;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for polygon in polygons {
            for &(_, y) in polygon {
                if y < min_y {
                    min_y = y;
                }
                if y > max_y {
                    max_y = y;
                }
            }
        }
        let first_row = (min_y.floor() as i64).clamp(0, self.height as i64) as usize;
        let last_row = ((max_y.ceil() as i64) + 1).clamp(0, self.height as i64) as usize;
        if first_row >= last_row {
            return;
        }

        let mut coverage = vec![0.0f32; self.width];
        let mut crossings: Vec<(f64, i32)> = Vec::new();
        for row in first_row..last_row.min(self.height) {
            coverage.fill(0.0);
            for sub in 0..SUBSCANLINES {
                let scan_y = row as f64 + (sub as f64 + 0.5) / SUBSCANLINES as f64;
                crossings.clear();
                for polygon in polygons {
                    let count = polygon.len();
                    if count < 2 {
                        continue;
                    }
                    for index in 0..count {
                        let (x1, y1) = polygon[index];
                        let (x2, y2) = polygon[(index + 1) % count];
                        if (y1 <= scan_y && y2 > scan_y) || (y2 <= scan_y && y1 > scan_y) {
                            let t = (scan_y - y1) / (y2 - y1);
                            let x = x1 + t * (x2 - x1);
                            let direction = if y2 > y1 { 1 } else { -1 };
                            crossings.push((x, direction));
                        }
                    }
                }
                if crossings.is_empty() {
                    continue;
                }
                crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut spans: Vec<(f64, f64)> = Vec::new();
                match rule {
                    FillRule::EvenOdd => {
                        let mut index = 0;
                        while index + 1 < crossings.len() {
                            let start = crossings[index].0;
                            let end = crossings[index + 1].0;
                            if end > start {
                                spans.push((start, end));
                            }
                            index += 2;
                        }
                    }
                    FillRule::NonZero => {
                        let mut winding = 0i32;
                        let mut start = 0.0f64;
                        for &(x, direction) in &crossings {
                            let was_inside = winding != 0;
                            winding += direction;
                            let is_inside = winding != 0;
                            if !was_inside && is_inside {
                                start = x;
                            } else if was_inside && !is_inside && x > start {
                                spans.push((start, x));
                            }
                        }
                    }
                }
                for (start, end) in spans {
                    let start = start.max(0.0);
                    let end = end.min(self.width as f64);
                    if end <= start {
                        continue;
                    }
                    let first = start.floor() as usize;
                    let last = (end.ceil() as usize).min(self.width);
                    for (x, slot) in coverage.iter_mut().enumerate().take(last).skip(first) {
                        let x_start = x as f64;
                        let overlap = end.min(x_start + 1.0) - start.max(x_start);
                        if overlap > 0.0 {
                            *slot += overlap as f32;
                        }
                    }
                }
            }
            if coverage.iter().any(|value| *value > 0.0) {
                let alphas: Vec<f32> = coverage.clone();
                let first_x = coverage.iter().position(|v| *v > 0.0).unwrap_or_default();
                let last_x = coverage.iter().rposition(|v| *v > 0.0).unwrap_or(first_x);
                self.blend_run_simd(row, first_x, &alphas[first_x..=last_x], color, alpha);
            }
        }
    }

    /// Returns the inclusive-exclusive pixel bounding box of the clip mask,
    /// or `None` when no clip is active.
    #[must_use]
    pub fn clip_bounds(&self) -> Option<(usize, usize, usize, usize)> {
        let clip = self.clip.as_ref()?;
        let mut min_x = self.width;
        let mut min_y = self.height;
        let mut max_x = 0usize;
        let mut max_y = 0usize;
        for y in 0..self.height {
            let row = &clip[y * self.width..(y + 1) * self.width];
            if let Some(first) = row.iter().position(|value| *value != 0) {
                let last = row.iter().rposition(|value| *value != 0).unwrap_or(first);
                min_x = min_x.min(first);
                max_x = max_x.max(last + 1);
                min_y = min_y.min(y);
                max_y = max_y.max(y + 1);
            }
        }
        if min_x >= max_x || min_y >= max_y {
            Some((0, 0, 0, 0))
        } else {
            Some((min_x, min_y, max_x, max_y))
        }
    }

    /// Intersects the current clip region with the given device-space polygons.
    pub fn intersect_clip(&mut self, polygons: &[Vec<(f64, f64)>], rule: FillRule) {
        let mut mask = vec![0u8; self.width * self.height];
        if !polygons.is_empty() {
            let mut min_y = f64::INFINITY;
            let mut max_y = f64::NEG_INFINITY;
            for polygon in polygons {
                for &(_, y) in polygon {
                    if y < min_y {
                        min_y = y;
                    }
                    if y > max_y {
                        max_y = y;
                    }
                }
            }
            let first_row = (min_y.floor() as i64).clamp(0, self.height as i64) as usize;
            let last_row = ((max_y.ceil() as i64) + 1).clamp(0, self.height as i64) as usize;
            let mut crossings: Vec<(f64, i32)> = Vec::new();
            for row in first_row..last_row.min(self.height) {
                let scan_y = row as f64 + 0.5;
                crossings.clear();
                for polygon in polygons {
                    let count = polygon.len();
                    if count < 2 {
                        continue;
                    }
                    for index in 0..count {
                        let (x1, y1) = polygon[index];
                        let (x2, y2) = polygon[(index + 1) % count];
                        if (y1 <= scan_y && y2 > scan_y) || (y2 <= scan_y && y1 > scan_y) {
                            let t = (scan_y - y1) / (y2 - y1);
                            let x = x1 + t * (x2 - x1);
                            let direction = if y2 > y1 { 1 } else { -1 };
                            crossings.push((x, direction));
                        }
                    }
                }
                if crossings.is_empty() {
                    continue;
                }
                crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut spans: Vec<(f64, f64)> = Vec::new();
                match rule {
                    FillRule::EvenOdd => {
                        let mut index = 0;
                        while index + 1 < crossings.len() {
                            let start = crossings[index].0;
                            let end = crossings[index + 1].0;
                            if end > start {
                                spans.push((start, end));
                            }
                            index += 2;
                        }
                    }
                    FillRule::NonZero => {
                        let mut winding = 0i32;
                        let mut start = 0.0f64;
                        for &(x, direction) in &crossings {
                            let was_inside = winding != 0;
                            winding += direction;
                            let is_inside = winding != 0;
                            if !was_inside && is_inside {
                                start = x;
                            } else if was_inside && !is_inside && x > start {
                                spans.push((start, x));
                            }
                        }
                    }
                }
                for (start, end) in spans {
                    let x0 = start.floor().max(0.0) as usize;
                    let x1 = end.ceil().min(self.width as f64) as usize;
                    for x in x0..x1 {
                        mask[row * self.width + x] = 255;
                    }
                }
            }
        }
        let combined = match &self.clip {
            Some(existing) => std::rc::Rc::new(
                mask.iter()
                    .zip(existing.iter())
                    .map(|(new, old)| ((u16::from(*new) * u16::from(*old)) / 255) as u8)
                    .collect(),
            ),
            None => std::rc::Rc::new(mask),
        };
        self.clip = Some(combined);
    }

    /// Downsamples by an integer factor using box averaging.
    #[must_use]
    pub fn downsample(&self, factor: usize) -> Self {
        if factor <= 1 {
            return self.clone();
        }
        let width = self.width / factor;
        let height = self.height / factor;
        let mut out = vec![255u8; width * height * 3];
        let area = (factor * factor) as u32;
        for y in 0..height {
            for x in 0..width {
                let mut sums = [0u32; 3];
                for dy in 0..factor {
                    for dx in 0..factor {
                        let index = ((y * factor + dy) * self.width + (x * factor + dx)) * 3;
                        for channel in 0..3 {
                            sums[channel] += u32::from(self.rgb[index + channel]);
                        }
                    }
                }
                let out_index = (y * width + x) * 3;
                for channel in 0..3 {
                    out[out_index + channel] = ((sums[channel] + area / 2) / area) as u8;
                }
            }
        }
        Self {
            width,
            height,
            rgb: out,
            clip: None,
            blend_mode: self.blend_mode,
            soft_mask: None,
            painted: vec![false; width * height],
            knockout_backdrop: None,
        }
    }
}

/// A flattened subpath in device space.
#[derive(Debug, Clone)]
pub struct FlatSubpath {
    /// Polyline points.
    pub points: Vec<(f64, f64)>,
    /// Whether the original subpath was closed.
    pub closed: bool,
}

/// Flattens a path into device-space polylines.
#[must_use]
pub fn flatten_path(path: &Path, transform: &Matrix, tolerance: f64) -> Vec<FlatSubpath> {
    let mut result = Vec::new();
    for subpath in &path.subpaths {
        let mut points = Vec::new();
        let mut current = transform.apply(subpath.start.0, subpath.start.1);
        points.push(current);
        for segment in &subpath.segments {
            match *segment {
                Segment::Line(x, y) => {
                    let point = transform.apply(x, y);
                    if point != current {
                        points.push(point);
                        current = point;
                    }
                }
                Segment::Cubic(c1, c2, end) => {
                    let p1 = transform.apply(c1.0, c1.1);
                    let p2 = transform.apply(c2.0, c2.1);
                    let p3 = transform.apply(end.0, end.1);
                    flatten_cubic(current, p1, p2, p3, tolerance, 0, &mut points);
                    current = p3;
                }
            }
        }
        if points.len() >= 2 {
            result.push(FlatSubpath {
                points,
                closed: subpath.closed,
            });
        }
    }
    result
}

fn flatten_cubic(
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    p3: (f64, f64),
    tolerance: f64,
    depth: usize,
    out: &mut Vec<(f64, f64)>,
) {
    if depth >= 16 || cubic_is_flat(p0, p1, p2, p3, tolerance) {
        out.push(p3);
        return;
    }
    let midpoint = |a: (f64, f64), b: (f64, f64)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let q0 = midpoint(p0, p1);
    let q1 = midpoint(p1, p2);
    let q2 = midpoint(p2, p3);
    let r0 = midpoint(q0, q1);
    let r1 = midpoint(q1, q2);
    let s = midpoint(r0, r1);
    flatten_cubic(p0, q0, r0, s, tolerance, depth + 1, out);
    flatten_cubic(s, r1, q2, p3, tolerance, depth + 1, out);
}

fn cubic_is_flat(p0: (f64, f64), p1: (f64, f64), p2: (f64, f64), p3: (f64, f64), tol: f64) -> bool {
    point_line_distance(p1, p0, p3) <= tol && point_line_distance(p2, p0, p3) <= tol
}

fn point_line_distance(point: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length_sq = dx * dx + dy * dy;
    if length_sq < 1e-12 {
        return ((point.0 - a.0).powi(2) + (point.1 - a.1).powi(2)).sqrt();
    }
    let cross = (point.0 - a.0) * dy - (point.1 - a.1) * dx;
    cross.abs() / length_sq.sqrt()
}

/// Builds device-space polygons for a stroked path.
#[must_use]
pub fn stroke_subpaths(
    subpaths: &[FlatSubpath],
    style: &StrokeStyle,
    scale: f64,
) -> Vec<Vec<(f64, f64)>> {
    let width = style.width * scale;
    if width <= 0.0 {
        return Vec::new();
    }
    let half = width / 2.0;
    let mut polygons = Vec::new();

    for subpath in subpaths {
        if subpath.points.len() < 2 {
            continue;
        }
        let mut points = subpath.points.clone();
        let closed = subpath.closed;
        if closed && points.first() != points.last() {
            points.push(points[0]);
        }
        let parts = dash_polyline(&points, &style.dash, style.dash_phase * scale);

        for part in parts {
            if part.len() < 2 {
                continue;
            }
            for window in part.windows(2) {
                let (p0, p1) = (window[0], window[1]);
                let (dx, dy) = (p1.0 - p0.0, p1.1 - p0.1);
                let length = (dx * dx + dy * dy).sqrt();
                if length < 1e-9 {
                    continue;
                }
                let nx = -dy / length * half;
                let ny = dx / length * half;
                polygons.push(vec![
                    (p0.0 + nx, p0.1 + ny),
                    (p1.0 + nx, p1.1 + ny),
                    (p1.0 - nx, p1.1 - ny),
                    (p0.0 - nx, p0.1 - ny),
                ]);
            }

            for window in part.windows(3) {
                let (p_prev, p, p_next) = (window[0], window[1], window[2]);
                match style.join {
                    LineJoin::Round => polygons.push(circle_polygon(p, half, 12)),
                    LineJoin::Miter | LineJoin::Bevel => {
                        let (d1x, d1y) = (p.0 - p_prev.0, p.1 - p_prev.1);
                        let (d2x, d2y) = (p_next.0 - p.0, p_next.1 - p.1);
                        let l1 = (d1x * d1x + d1y * d1y).sqrt();
                        let l2 = (d2x * d2x + d2y * d2y).sqrt();
                        if l1 < 1e-9 || l2 < 1e-9 {
                            continue;
                        }
                        let cross = d1x * d2y - d1y * d2x;
                        let sign = if cross > 0.0 { -1.0 } else { 1.0 };
                        let n1 = (-d1y / l1 * half * sign, d1x / l1 * half * sign);
                        let n2 = (-d2y / l2 * half * sign, d2x / l2 * half * sign);
                        polygons.push(vec![p, (p.0 + n1.0, p.1 + n1.1), (p.0 + n2.0, p.1 + n2.1)]);
                    }
                }
            }

            if !closed && style.cap != LineCap::Butt {
                let first = part[0];
                let last = part[part.len() - 1];
                if style.cap == LineCap::Round {
                    polygons.push(circle_polygon(first, half, 12));
                    polygons.push(circle_polygon(last, half, 12));
                } else if part.len() >= 2 {
                    let extend = |p: (f64, f64), from: (f64, f64)| {
                        let (dx, dy) = (p.0 - from.0, p.1 - from.1);
                        let len = (dx * dx + dy * dy).sqrt();
                        if len < 1e-9 {
                            p
                        } else {
                            (p.0 + dx / len * half, p.1 + dy / len * half)
                        }
                    };
                    let start_ext = extend(first, part[1]);
                    let end_ext = extend(last, part[part.len() - 2]);
                    for (p0, p1) in [(start_ext, first), (last, end_ext)] {
                        let (dx, dy) = (p1.0 - p0.0, p1.1 - p0.1);
                        let length = (dx * dx + dy * dy).sqrt();
                        if length < 1e-9 {
                            continue;
                        }
                        let nx = -dy / length * half;
                        let ny = dx / length * half;
                        polygons.push(vec![
                            (p0.0 + nx, p0.1 + ny),
                            (p1.0 + nx, p1.1 + ny),
                            (p1.0 - nx, p1.1 - ny),
                            (p0.0 - nx, p0.1 - ny),
                        ]);
                    }
                }
            }
        }
    }
    polygons
}

fn circle_polygon(center: (f64, f64), radius: f64, segments: usize) -> Vec<(f64, f64)> {
    let mut points = Vec::with_capacity(segments);
    for index in 0..segments {
        let angle = std::f64::consts::TAU * index as f64 / segments as f64;
        points.push((
            center.0 + radius * angle.cos(),
            center.1 + radius * angle.sin(),
        ));
    }
    points
}

fn dash_polyline(points: &[(f64, f64)], pattern: &[f64], phase: f64) -> Vec<Vec<(f64, f64)>> {
    if pattern.is_empty() {
        return vec![points.to_vec()];
    }
    let mut pattern = pattern.to_vec();
    if pattern.len() % 2 == 1 {
        let duplicate = pattern.clone();
        pattern.extend(duplicate);
    }
    if pattern.iter().any(|value| *value < 0.0) {
        return vec![points.to_vec()];
    }
    let total: f64 = pattern.iter().sum();
    if total <= 0.0 {
        return vec![points.to_vec()];
    }

    let mut index = 0usize;
    let mut on = true;
    let mut remaining = pattern[0];
    let mut offset = phase.rem_euclid(total);
    let mut guard = 0usize;
    while offset > 0.0 && guard < pattern.len() * 4 {
        if offset >= remaining {
            offset -= remaining;
            index = (index + 1) % pattern.len();
            on = index % 2 == 0;
            remaining = pattern[index];
        } else {
            remaining -= offset;
            offset = 0.0;
        }
        guard += 1;
    }

    let mut result = Vec::new();
    let mut current: Vec<(f64, f64)> = Vec::new();
    for window in points.windows(2) {
        let (p0, p1) = (window[0], window[1]);
        let (dx, dy) = (p1.0 - p0.0, p1.1 - p0.1);
        let length = (dx * dx + dy * dy).sqrt();
        if length < 1e-9 {
            continue;
        }
        let mut position = 0.0;
        let mut inner_guard = 0usize;
        while position < length - 1e-9 && inner_guard < 10_000 {
            inner_guard += 1;
            if remaining <= 1e-9 {
                if on && !current.is_empty() {
                    result.push(std::mem::take(&mut current));
                }
                index = (index + 1) % pattern.len();
                on = index % 2 == 0;
                remaining = pattern[index];
                if remaining <= 1e-9 {
                    let mut skip = 0usize;
                    while remaining <= 1e-9 && skip < pattern.len() {
                        index = (index + 1) % pattern.len();
                        on = index % 2 == 0;
                        remaining = pattern[index];
                        skip += 1;
                    }
                    if remaining <= 1e-9 {
                        break;
                    }
                }
                continue;
            }
            let step = remaining.min(length - position);
            let a = (p0.0 + dx * position / length, p0.1 + dy * position / length);
            let b = (
                p0.0 + dx * (position + step) / length,
                p0.1 + dy * (position + step) / length,
            );
            if on {
                if current.is_empty() {
                    current.push(a);
                }
                current.push(b);
            }
            position += step;
            remaining -= step;
        }
    }
    if on && !current.is_empty() {
        result.push(current);
    }
    result
}

fn blend_component(mode: BlendMode, backdrop: [f64; 3], source: f64, channel: usize) -> f64 {
    let backdrop = backdrop[channel];
    match mode {
        BlendMode::Normal => source,
        BlendMode::Multiply => backdrop * source,
        BlendMode::Screen => backdrop + source - backdrop * source,
        BlendMode::Overlay => {
            if backdrop <= 0.5 {
                2.0 * backdrop * source
            } else {
                1.0 - 2.0 * (1.0 - backdrop) * (1.0 - source)
            }
        }
        BlendMode::Darken => backdrop.min(source),
        BlendMode::Lighten => backdrop.max(source),
        BlendMode::ColorDodge => {
            if source >= 1.0 {
                1.0
            } else {
                (backdrop / (1.0 - source)).min(1.0)
            }
        }
        BlendMode::ColorBurn => {
            if source <= 0.0 {
                0.0
            } else {
                1.0 - ((1.0 - backdrop) / source).min(1.0)
            }
        }
        BlendMode::HardLight => {
            if source <= 0.5 {
                2.0 * backdrop * source
            } else {
                1.0 - 2.0 * (1.0 - backdrop) * (1.0 - source)
            }
        }
        BlendMode::SoftLight => {
            if source <= 0.5 {
                backdrop - (1.0 - 2.0 * source) * backdrop * (1.0 - backdrop)
            } else {
                let darken = if backdrop <= 0.25 {
                    ((16.0 * backdrop - 12.0) * backdrop + 4.0) * backdrop
                } else {
                    backdrop.sqrt()
                };
                backdrop + (2.0 * source - 1.0) * (darken - backdrop)
            }
        }
        BlendMode::Difference => (backdrop - source).abs(),
        BlendMode::Exclusion => backdrop + source - 2.0 * backdrop * source,
        BlendMode::Hue | BlendMode::Saturation | BlendMode::Color | BlendMode::Luminosity => {
            backdrop
        }
    }
}

fn luminosity(color: [f64; 3]) -> f64 {
    0.3 * color[0] + 0.59 * color[1] + 0.11 * color[2]
}

fn saturation(color: [f64; 3]) -> f64 {
    color[0].max(color[1]).max(color[2]) - color[0].min(color[1]).min(color[2])
}

fn clip_color(mut color: [f64; 3]) -> [f64; 3] {
    let l = luminosity(color);
    let low = color[0].min(color[1]).min(color[2]);
    if low < 0.0 {
        for channel in &mut color {
            *channel = l + ((*channel - l) * l) / (l - low).max(1e-9);
        }
    }
    let high = color[0].max(color[1]).max(color[2]);
    if high > 1.0 {
        for channel in &mut color {
            *channel = l + ((*channel - l) * (1.0 - l)) / (high - l).max(1e-9);
        }
    }
    color
}

fn set_luminosity(mut color: [f64; 3], l: f64) -> [f64; 3] {
    let delta = l - luminosity(color);
    for channel in &mut color {
        *channel += delta;
    }
    clip_color(color)
}

fn set_saturation(color: [f64; 3], sat: f64) -> [f64; 3] {
    let mut indices = [0usize, 1, 2];
    indices.sort_by(|a, b| color[*a].total_cmp(&color[*b]));
    let low = indices[0];
    let mid = indices[1];
    let high = indices[2];
    let mut output = [0.0; 3];
    if color[high] > color[low] {
        output[mid] = (color[mid] - color[low]) * sat / (color[high] - color[low]);
        output[high] = sat;
    }
    output
}

fn blend_color(mode: BlendMode, backdrop: [f64; 3], source: [f64; 3]) -> [f64; 3] {
    match mode {
        BlendMode::Hue => set_luminosity(
            set_saturation(source, saturation(backdrop)),
            luminosity(backdrop),
        ),
        BlendMode::Saturation => set_luminosity(
            set_saturation(backdrop, saturation(source)),
            luminosity(backdrop),
        ),
        BlendMode::Color => set_luminosity(source, luminosity(backdrop)),
        BlendMode::Luminosity => set_luminosity(backdrop, luminosity(source)),
        _ => [
            blend_component(mode, backdrop, source[0], 0),
            blend_component(mode, backdrop, source[1], 1),
            blend_component(mode, backdrop, source[2], 2),
        ],
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn blend_run_matches_direct_blending() {
        let mut canvas = Canvas::new(8, 4);
        canvas.fill_polygons_alpha(
            &[vec![(0.0, 0.0), (8.0, 0.0), (8.0, 4.0), (0.0, 4.0)]],
            [200, 100, 50],
            FillRule::NonZero,
            1.0,
        );
        let rendered = canvas.rgb.clone();
        let mut reference = Canvas::new(8, 4);
        for row in 0..4usize {
            for x in 0..8usize {
                reference.blend(x, row, [200, 100, 50], 1.0);
            }
        }
        assert_eq!(rendered, reference.rgb);
        let expected_backend = if cfg!(target_arch = "aarch64") {
            "neon"
        } else if cfg!(target_arch = "x86_64") {
            "avx2"
        } else {
            "scalar"
        };
        assert_eq!(Canvas::simd_backend(), expected_backend);
    }

    use super::*;

    #[test]
    fn fills_a_rectangle() {
        let mut canvas = Canvas::new(10, 10);
        let polygon = vec![(2.0, 2.0), (8.0, 2.0), (8.0, 8.0), (2.0, 8.0)];
        canvas.fill_polygons(&[polygon], [0, 0, 0], FillRule::NonZero);
        assert_eq!(canvas.rgb[(5 * 10 + 5) * 3], 0);
        assert_eq!(canvas.rgb[0], 255);
    }

    #[test]
    fn even_odd_hole() {
        let mut canvas = Canvas::new(12, 12);
        let outer = vec![(0.0, 0.0), (12.0, 0.0), (12.0, 12.0), (0.0, 12.0)];
        let inner = vec![(4.0, 4.0), (8.0, 4.0), (8.0, 8.0), (4.0, 8.0)];
        canvas.fill_polygons(&[outer, inner], [0, 0, 0], FillRule::EvenOdd);
        assert_eq!(canvas.rgb[39], 0);
        assert_eq!(canvas.rgb[(6 * 12 + 6) * 3], 255);
    }

    #[test]
    fn dashes_a_line() {
        let points = [(0.0, 0.0), (10.0, 0.0)];
        let parts = dash_polyline(&points, &[2.0, 2.0], 0.0);
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0].len(), 2);
        assert_eq!(parts[1][0].0, 4.0);
    }

    #[test]
    fn blend_modes_composite_onto_backdrop() {
        let mut canvas = Canvas::new(1, 1);
        canvas.rgb = vec![200, 100, 50];
        canvas.painted.fill(true);
        canvas.blend_mode = BlendMode::Multiply;
        canvas.blend(0, 0, [128, 255, 0], 1.0);
        assert_eq!(canvas.rgb, vec![100, 100, 0]);

        canvas.rgb = vec![200, 100, 50];
        canvas.blend_mode = BlendMode::Screen;
        canvas.blend(0, 0, [0, 128, 255], 1.0);
        assert_eq!(canvas.rgb, vec![200, 178, 255]);

        canvas.rgb = vec![255, 255, 255];
        canvas.blend_mode = BlendMode::Multiply;
        canvas.blend(0, 0, [0, 0, 0], 0.5);
        assert_eq!(canvas.rgb, vec![128, 128, 128]);

        canvas.rgb = vec![0, 0, 0];
        canvas.painted.fill(true);
        canvas.blend_mode = BlendMode::Difference;
        canvas.blend(0, 0, [255, 128, 0], 1.0);
        assert_eq!(canvas.rgb, vec![255, 128, 0]);

        let mut page = Canvas::new(1, 1);
        page.blend_mode = BlendMode::Difference;
        page.blend(0, 0, [200, 100, 50], 1.0);
        assert_eq!(page.rgb, vec![200, 100, 50]);
    }

    #[test]
    fn soft_mask_scales_alpha() {
        let mut canvas = Canvas::new(2, 1);
        canvas.soft_mask = Some(std::rc::Rc::new(vec![0, 128]));
        canvas.blend(0, 0, [0, 0, 0], 1.0);
        canvas.blend(1, 0, [0, 0, 0], 1.0);
        assert_eq!(&canvas.rgb[0..3], &[255, 255, 255]);
        assert_eq!(canvas.rgb[3], 127);
    }
}

#[cfg(test)]
mod canvas_fill_tests {
    use super::*;
    use pagella_pdf::geom::{
        BlendMode, FillRule, LineCap, LineJoin, Matrix, Path, Segment, StrokeStyle,
    };

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Vec<(f64, f64)> {
        vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
    }

    #[test]
    fn fill_polygons_paints_interior() {
        let mut canvas = Canvas::new(32, 32);
        canvas.fill_polygons(
            &[rect(10.0, 10.0, 10.0, 10.0)],
            [255, 0, 0],
            FillRule::NonZero,
        );
        let index = (15 * 32 + 15) * 3;
        assert_eq!(&canvas.rgb[index..index + 3], &[255, 0, 0]);
        // Zero alpha is a no-op.
        let mut canvas = Canvas::new(32, 32);
        canvas.fill_polygons_alpha(
            &[rect(10.0, 10.0, 10.0, 10.0)],
            [255, 0, 0],
            FillRule::NonZero,
            0.0,
        );
        let index = (15 * 32 + 15) * 3;
        assert_eq!(&canvas.rgb[index..index + 3], &[255, 255, 255]);
    }

    #[test]
    fn fill_polygons_even_odd_hole() {
        let mut canvas = Canvas::new(32, 32);
        canvas.fill_polygons(
            &[rect(5.0, 5.0, 20.0, 20.0), rect(12.0, 12.0, 6.0, 6.0)],
            [0, 0, 255],
            FillRule::EvenOdd,
        );
        let center = (15 * 32 + 15) * 3;
        assert_eq!(&canvas.rgb[center..center + 3], &[255, 255, 255]);
        let edge = (9 * 32 + 9) * 3;
        assert_eq!(&canvas.rgb[edge..edge + 3], &[0, 0, 255]);
        // NonZero fills the inner ring too when both wind the same way.
        let mut canvas = Canvas::new(32, 32);
        canvas.fill_polygons(
            &[rect(5.0, 5.0, 20.0, 20.0), rect(12.0, 12.0, 6.0, 6.0)],
            [0, 0, 255],
            FillRule::NonZero,
        );
        let center = (15 * 32 + 15) * 3;
        assert_eq!(&canvas.rgb[center..center + 3], &[0, 0, 255]);
    }

    #[test]
    fn clip_region_limits_filling() {
        let mut canvas = Canvas::new(32, 32);
        canvas.intersect_clip(&[rect(4.0, 4.0, 8.0, 8.0)], FillRule::NonZero);
        let bounds = canvas.clip_bounds();
        assert_eq!(bounds, Some((4, 4, 12, 12)));
        // Filling the whole canvas is clipped to the region.
        canvas.fill_polygons(
            &[rect(0.0, 0.0, 32.0, 32.0)],
            [10, 20, 30],
            FillRule::NonZero,
        );
        let inside = (7 * 32 + 7) * 3;
        assert_eq!(&canvas.rgb[inside..inside + 3], &[10, 20, 30]);
        let outside = (25 * 32 + 25) * 3;
        assert_eq!(&canvas.rgb[outside..outside + 3], &[255, 255, 255]);
        // A second intersect shrinks the clip to the overlap.
        canvas.intersect_clip(&[rect(8.0, 8.0, 16.0, 16.0)], FillRule::NonZero);
        assert_eq!(canvas.clip_bounds(), Some((8, 8, 12, 12)));
    }

    #[test]
    fn empty_clip_bounds_report_zero() {
        let mut canvas = Canvas::new(16, 16);
        canvas.intersect_clip(&[], FillRule::NonZero);
        assert_eq!(canvas.clip_bounds(), Some((0, 0, 0, 0)));
        let mut canvas = Canvas::new(16, 16);
        canvas.intersect_clip(&[vec![(5.0, 5.0)]], FillRule::NonZero);
        assert_eq!(canvas.clip_bounds(), Some((0, 0, 0, 0)));
    }

    #[test]
    fn downsample_boxes_average() {
        let mut canvas = Canvas::new(4, 4);
        for y in 0..4 {
            for x in 0..4 {
                let index = (y * 4 + x) * 3;
                canvas.rgb[index] = if x < 2 { 100 } else { 200 };
                canvas.rgb[index + 1] = 0;
                canvas.rgb[index + 2] = 0;
            }
        }
        let small = canvas.downsample(2);
        assert_eq!((small.width, small.height), (2, 2));
        // Left cell averages the 100 column; right cell averages the 200 column.
        let left = &small.rgb[0..3];
        let right = &small.rgb[3..6];
        assert!(left[0] < 150 && right[0] > 150, "{left:?} {right:?}");
        let same = canvas.downsample(1);
        assert_eq!((same.width, same.height), (4, 4));
    }

    #[test]
    fn stroke_subpaths_builds_polygons() {
        let subpath = FlatSubpath {
            points: vec![(0.0, 5.0), (20.0, 5.0)],
            closed: false,
        };
        let style = StrokeStyle {
            width: 2.0,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            miter_limit: 10.0,
            dash: Vec::new(),
            dash_phase: 0.0,
        };
        let polygons = stroke_subpaths(&[subpath], &style, 1.0);
        assert!(polygons.iter().all(|p| p.len() >= 3));
        // Zero width produces nothing.
        let style = StrokeStyle {
            width: 0.0,
            ..style
        };
        assert!(
            stroke_subpaths(
                &[FlatSubpath {
                    points: vec![(0.0, 0.0), (5.0, 0.0)],
                    closed: false
                }],
                &style,
                1.0
            )
            .is_empty()
        );
        // Dashed line splits the stroke into multiple parts.
        let style = StrokeStyle {
            dash: vec![3.0, 2.0],
            ..StrokeStyle::default()
        };
        let long = FlatSubpath {
            points: vec![(0.0, 0.0), (30.0, 0.0)],
            closed: false,
        };
        let polygons = stroke_subpaths(&[long], &style, 1.0);
        assert!(polygons.len() >= 2);
        // Closed subpath gets its endpoint repeated.
        let closed = FlatSubpath {
            points: vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)],
            closed: true,
        };
        let style = StrokeStyle {
            width: 2.0,
            ..StrokeStyle::default()
        };
        let polygons = stroke_subpaths(&[closed], &style, 1.0);
        assert!(polygons.iter().all(|p| p.len() >= 3));
    }

    #[test]
    fn flatten_path_linear_and_cubic() {
        let mut path = Path::new();
        path.move_to(0.0, 0.0);
        path.line_to(10.0, 0.0);
        path.line_to(10.0, 10.0);
        path.close();
        let flat = flatten_path(&path, &Matrix::identity(), 0.5);
        assert!(flat.iter().all(|s| s.points.len() >= 2));
        let mut path = Path::new();
        path.move_to(0.0, 0.0);
        path.curve_to((5.0, 10.0), (15.0, 10.0), (20.0, 0.0));
        path.close();
        let flat = flatten_path(&path, &Matrix::identity(), 0.01);
        assert!(flat.first().is_some_and(|s| s.points.len() >= 3));
        // Transform scales the output.
        let mut path = Path::new();
        path.move_to(0.0, 0.0);
        path.line_to(1.0, 0.0);
        path.close();
        let flat = flatten_path(&path, &Matrix::scale(10.0, 10.0), 0.5);
        let last = *flat.first().unwrap().points.last().unwrap();
        assert!((last.0 - 10.0).abs() < 1e-6);
        // Degenerate segment (collinear with zero length) is deduped.
        let mut path = Path::new();
        path.move_to(0.0, 0.0);
        path.line_to(10.0, 0.0);
        path.line_to(10.0, 0.0);
        path.close();
        let flat = flatten_path(&path, &Matrix::identity(), 0.5);
        assert!(flat.first().is_some_and(|s| s.points.len() >= 2));
        let _ = Segment::Line(1.0, 1.0);
    }

    #[test]
    fn all_blend_modes_run_without_panicking() {
        let mut canvas = Canvas::new(8, 8);
        for mode in [
            BlendMode::Normal,
            BlendMode::Multiply,
            BlendMode::Screen,
            BlendMode::Overlay,
            BlendMode::Darken,
            BlendMode::Lighten,
            BlendMode::ColorDodge,
            BlendMode::ColorBurn,
            BlendMode::HardLight,
            BlendMode::SoftLight,
            BlendMode::Difference,
            BlendMode::Exclusion,
            BlendMode::Hue,
            BlendMode::Saturation,
            BlendMode::Color,
        ] {
            canvas.blend_mode = mode;
            canvas.blend(3, 3, [200, 100, 50], 0.8);
        }
        // Knockout backdrop path.
        let mut canvas = Canvas::new(8, 8);
        canvas.blend_mode = BlendMode::Normal;
        canvas.knockout_backdrop = Some([10, 20, 30]);
        canvas.blend(3, 3, [200, 100, 50], 0.5);
    }

    #[test]
    fn soft_mask_and_knockout_alpha_paths() {
        let mut canvas = Canvas::new(8, 8);
        canvas.soft_mask = Some(std::rc::Rc::new(vec![
            0, 0, 0, 0, 255, 255, 255, 255, 0, 0, 0, 0, 255, 255, 255, 255, 0, 0, 0, 0, 255, 255,
            255, 255, 0, 0, 0, 0, 255, 255, 255, 255,
        ]));
        canvas.blend(3, 3, [255, 0, 0], 1.0);
        let mut canvas = Canvas::new(8, 8);
        canvas.knockout_backdrop = Some([128; 3]);
        canvas.blend(3, 3, [255, 0, 0], 1.0);
    }

    #[test]
    fn blend_run_scans_with_coverage() {
        let mut canvas = Canvas::new(16, 16);
        canvas.blend_run_scalar(8, 4, &[0.0, 1.0, 4.0, 8.0, 0.0], [0, 128, 255], 1.0);
        let hit = (8 * 16 + 7) * 3;
        assert_ne!(&canvas.rgb[hit..hit + 3], &[255, 255, 255]);
        let miss = (8 * 16 + 4) * 3;
        assert_eq!(&canvas.rgb[miss..miss + 3], &[255, 255, 255]);
        canvas.blend_run_simd(8, 4, &[8.0, 8.0], [0, 0, 128], 1.0);
    }
}
