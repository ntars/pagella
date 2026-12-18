//! Geometry and paint primitives shared by the interpreter and devices.

use crate::fonts::Font;

/// A 2D affine matrix in PDF `[a b c d e f]` order.
///
/// Points are row vectors: `x' = a*x + c*y + e`, `y' = b*x + d*y + f`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Matrix {
    /// x scale / rotation component.
    pub a: f64,
    /// y shear / rotation component.
    pub b: f64,
    /// x shear / rotation component.
    pub c: f64,
    /// y scale / rotation component.
    pub d: f64,
    /// x translation.
    pub e: f64,
    /// y translation.
    pub f: f64,
}

impl Matrix {
    /// Identity matrix.
    #[must_use]
    pub const fn identity() -> Self {
        Self {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            e: 0.0,
            f: 0.0,
        }
    }

    /// Builds a matrix from `[a b c d e f]`.
    #[must_use]
    pub const fn new(a: f64, b: f64, c: f64, d: f64, e: f64, f: f64) -> Self {
        Self { a, b, c, d, e, f }
    }

    /// Translation matrix.
    #[must_use]
    pub const fn translate(tx: f64, ty: f64) -> Self {
        Self::new(1.0, 0.0, 0.0, 1.0, tx, ty)
    }

    /// Scale matrix.
    #[must_use]
    pub const fn scale(sx: f64, sy: f64) -> Self {
        Self::new(sx, 0.0, 0.0, sy, 0.0, 0.0)
    }

    /// Rotation matrix (radians, counter-clockwise).
    #[must_use]
    pub fn rotate(radians: f64) -> Self {
        let (sin, cos) = radians.sin_cos();
        Self::new(cos, sin, -sin, cos, 0.0, 0.0)
    }

    /// Multiplies two matrices (`self * other`), applying `other` first.
    #[must_use]
    pub fn multiply(&self, other: &Self) -> Self {
        Self {
            a: self.a * other.a + self.b * other.c,
            b: self.a * other.b + self.b * other.d,
            c: self.c * other.a + self.d * other.c,
            d: self.c * other.b + self.d * other.d,
            e: self.e * other.a + self.f * other.c + other.e,
            f: self.e * other.b + self.f * other.d + other.f,
        }
    }

    /// Applies the matrix to a point.
    #[must_use]
    pub fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }

    /// Returns the determinant.
    #[must_use]
    pub fn determinant(&self) -> f64 {
        self.a * self.d - self.b * self.c
    }
}

/// A color in one of the PDF device color spaces.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Color {
    /// DeviceGray, components in 0..=1.
    Gray(f64),
    /// DeviceRGB, components in 0..=1.
    Rgb(f64, f64, f64),
    /// DeviceCMYK, components in 0..=1.
    Cmyk(f64, f64, f64, f64),
}

impl Color {
    /// Converts to RGB components in 0..=1.
    #[must_use]
    pub fn to_rgb(self) -> (f64, f64, f64) {
        match self {
            Self::Gray(g) => (g, g, g),
            Self::Rgb(r, g, b) => (r, g, b),
            Self::Cmyk(c, m, y, k) => {
                let r = (1.0 - c) * (1.0 - k);
                let g = (1.0 - m) * (1.0 - k);
                let b = (1.0 - y) * (1.0 - k);
                (r, g, b)
            }
        }
    }
}

/// A path segment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Segment {
    /// Straight line to a point.
    Line(f64, f64),
    /// Cubic Bézier with two control points and an endpoint.
    Cubic((f64, f64), (f64, f64), (f64, f64)),
}

/// A subpath: start point, segments, and whether it is closed.
#[derive(Debug, Clone, PartialEq)]
pub struct Subpath {
    /// Start point.
    pub start: (f64, f64),
    /// Segments after the start point.
    pub segments: Vec<Segment>,
    /// Whether the subpath is closed.
    pub closed: bool,
}

/// A path in user space.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Path {
    /// Subpaths.
    pub subpaths: Vec<Subpath>,
}

impl Path {
    /// Creates an empty path.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            subpaths: Vec::new(),
        }
    }

    /// Returns `true` when the path has no subpaths.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.subpaths.is_empty()
    }

    /// Starts a new subpath at `(x, y)`.
    pub fn move_to(&mut self, x: f64, y: f64) {
        self.subpaths.push(Subpath {
            start: (x, y),
            segments: Vec::new(),
            closed: false,
        });
    }

    /// Adds a line to the current subpath.
    pub fn line_to(&mut self, x: f64, y: f64) {
        if let Some(subpath) = self.subpaths.last_mut() {
            subpath.segments.push(Segment::Line(x, y));
        } else {
            self.move_to(x, y);
        }
    }

    /// Adds a cubic Bézier to the current subpath.
    pub fn curve_to(&mut self, c1: (f64, f64), c2: (f64, f64), end: (f64, f64)) {
        if let Some(subpath) = self.subpaths.last_mut() {
            subpath.segments.push(Segment::Cubic(c1, c2, end));
        } else {
            self.move_to(end.0, end.1);
        }
    }

    /// Closes the current subpath.
    pub fn close(&mut self) {
        if let Some(subpath) = self.subpaths.last_mut() {
            subpath.closed = true;
        }
    }
}

/// Fill rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FillRule {
    /// Non-zero winding rule.
    NonZero,
    /// Even-odd rule.
    EvenOdd,
}

/// Line cap style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineCap {
    /// Butt cap.
    Butt,
    /// Round cap.
    Round,
    /// Projecting square cap.
    Square,
}

/// Line join style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineJoin {
    /// Miter join.
    Miter,
    /// Round join.
    Round,
    /// Bevel join.
    Bevel,
}

/// Stroke style.
#[derive(Debug, Clone, PartialEq)]
pub struct StrokeStyle {
    /// Line width in user space units.
    pub width: f64,
    /// Line cap.
    pub cap: LineCap,
    /// Line join.
    pub join: LineJoin,
    /// Miter limit.
    pub miter_limit: f64,
    /// Dash pattern (empty for solid).
    pub dash: Vec<f64>,
    /// Dash phase.
    pub dash_phase: f64,
}

impl Default for StrokeStyle {
    fn default() -> Self {
        Self {
            width: 1.0,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            miter_limit: 10.0,
            dash: Vec::new(),
            dash_phase: 0.0,
        }
    }
}

/// A text run passed to a device.
#[derive(Debug, Clone)]
pub struct TextRun {
    /// Text bytes after string decoding.
    pub bytes: Vec<u8>,
    /// Resource name of the font (`/F1` -> `F1`).
    pub font_name: String,
    /// Font size in text space units.
    pub font_size: f64,
    /// Text rendering matrix (text space -> device space).
    pub transform: Matrix,
    /// Fill color (used for render modes 0, 2, 4, 6).
    pub fill_color: Color,
    /// Stroke color (used for render modes 1, 2, 5, 6).
    pub stroke_color: Color,
    /// Text rendering mode 0..=7.
    pub render_mode: u8,
    /// Font metrics used to decode and measure the run.
    pub font: Option<Font>,
    /// Character spacing (`Tc`) in unscaled text space units.
    pub char_spacing: f64,
    /// Word spacing (`Tw`) in unscaled text space units.
    pub word_spacing: f64,
    /// Fill alpha from the graphics state (`ca`).
    pub fill_alpha: f64,
    /// Stroke alpha from the graphics state (`CA`).
    pub stroke_alpha: f64,
}

/// A decoded image ready for painting into the unit square.
#[derive(Debug, Clone)]
pub struct Image {
    /// Pixel width.
    pub width: usize,
    /// Pixel height.
    pub height: usize,
    /// RGB pixels, row-major (top row first).
    pub rgb: Vec<u8>,
    /// Optional alpha mask, one byte per pixel.
    pub alpha: Option<Vec<u8>>,
    /// Whether this is a stencil mask painted with the current fill color.
    pub is_mask: bool,
    /// Whether interpolation is requested.
    pub interpolate: bool,
}

/// A sink for interpreted page operators.
pub trait Device {
    /// Fills a path.
    fn fill_path(&mut self, path: &Path, rule: FillRule, color: Color, transform: &Matrix);
    /// Strokes a path.
    fn stroke_path(&mut self, path: &Path, style: &StrokeStyle, color: Color, transform: &Matrix);
    /// Sets a clipping path (may be ignored by simple devices).
    fn clip_path(&mut self, path: &Path, rule: FillRule, transform: &Matrix);
    /// Draws a text run.
    fn draw_text(&mut self, run: &TextRun);
    /// Paints an image into the unit square transformed by `transform`.
    fn draw_image(&mut self, image: &Image, transform: &Matrix, fill_color: Color);
    /// Saves the device graphics state (`q`).
    fn save(&mut self) {}
    /// Restores the device graphics state (`Q`).
    fn restore(&mut self) {}
    /// Applies fill and stroke alpha from an ExtGState (`ca`/`CA`).
    fn set_graphics_state(&mut self, _fill_alpha: f64, _stroke_alpha: f64) {}
    /// Paints a shading (gradient) in the current clipping region.
    fn fill_shading(&mut self, _shading: &Shading, _transform: &Matrix) {}
}

/// A PDF shading dictionary (axial or radial gradient).
#[derive(Debug, Clone)]
pub struct Shading {
    /// Geometry of the gradient.
    pub kind: ShadingKind,
    /// Parameter domain, usually `[0, 1]`.
    pub domain: [f64; 2],
    /// Whether the gradient extends beyond each end.
    pub extend: [bool; 2],
    /// Color function mapping parameter to components.
    pub function: Function,
}

/// Shading geometry.
#[derive(Debug, Clone)]
pub enum ShadingKind {
    /// Type 2 axial shading from `start` to `end`.
    Axial {
        /// Start point.
        start: [f64; 2],
        /// End point.
        end: [f64; 2],
    },
    /// Type 3 radial shading between two circles.
    Radial {
        /// Center of the starting circle.
        start: [f64; 2],
        /// Radius of the starting circle.
        start_radius: f64,
        /// Center of the ending circle.
        end: [f64; 2],
        /// Radius of the ending circle.
        end_radius: f64,
    },
}

/// A PDF color function (type 2 exponential or type 3 stitching).
#[derive(Debug, Clone)]
pub enum Function {
    /// Type 2 exponential interpolation.
    Exponential {
        /// Input domain.
        domain: [f64; 2],
        /// Output at `t = 0`.
        c0: Vec<f64>,
        /// Output at `t = 1`.
        c1: Vec<f64>,
        /// Exponent.
        exponent: f64,
    },
    /// Type 3 stitching of sub-functions.
    Stitching {
        /// Input domain.
        domain: [f64; 2],
        /// Sub-functions.
        functions: Vec<Function>,
        /// Bounds splitting the domain.
        bounds: Vec<f64>,
        /// Encode pairs for each sub-function.
        encode: Vec<f64>,
    },
}

impl Function {
    /// Evaluates the function at `t`.
    #[must_use]
    pub fn eval(&self, t: f64) -> Vec<f64> {
        match self {
            Self::Exponential {
                domain,
                c0,
                c1,
                exponent,
            } => {
                let span = domain[1] - domain[0];
                let x = if span.abs() < f64::EPSILON {
                    0.0
                } else {
                    ((t - domain[0]) / span).clamp(0.0, 1.0)
                };
                let factor = if (*exponent - 1.0).abs() < f64::EPSILON {
                    x
                } else {
                    x.powf(*exponent)
                };
                let count = c0.len().max(c1.len());
                (0..count)
                    .map(|index| {
                        let a = c0.get(index).copied().unwrap_or(0.0);
                        let b = c1.get(index).copied().unwrap_or(0.0);
                        a + factor * (b - a)
                    })
                    .collect()
            }
            Self::Stitching {
                domain,
                functions,
                bounds,
                encode,
            } => {
                let count = functions.len();
                if count == 0 {
                    return Vec::new();
                }
                let t = t.clamp(domain[0], domain[1]);
                let mut index = 0usize;
                while index + 1 < count {
                    let bound = bounds.get(index).copied().unwrap_or(domain[1]);
                    if t > bound {
                        index += 1;
                    } else {
                        break;
                    }
                }
                let lower = if index == 0 {
                    domain[0]
                } else {
                    bounds.get(index - 1).copied().unwrap_or(domain[0])
                };
                let upper = if index < bounds.len() {
                    bounds.get(index).copied().unwrap_or(domain[1])
                } else {
                    domain[1]
                };
                let local = if (upper - lower).abs() < f64::EPSILON {
                    0.0
                } else {
                    (t - lower) / (upper - lower)
                };
                let encoded = if encode.len() >= (index + 1) * 2 {
                    encode[index * 2] + local * (encode[index * 2 + 1] - encode[index * 2])
                } else {
                    local
                };
                functions[index].eval(encoded)
            }
        }
    }

    /// Evaluates the function and converts its outputs to a color.
    #[must_use]
    pub fn color(&self, t: f64) -> Color {
        let outputs = self.eval(t);
        let at = |index: usize| outputs.get(index).copied().unwrap_or(0.0);
        match outputs.len() {
            0 => Color::Gray(0.0),
            1 => Color::Gray(at(0)),
            2 => Color::Gray(at(0)),
            3 => Color::Rgb(at(0), at(1), at(2)),
            _ => Color::Cmyk(at(0), at(1), at(2), at(3)),
        }
    }
}

impl Shading {
    /// Returns the color at parameter `t`, honoring the extend flags.
    #[must_use]
    pub fn color_at(&self, t: f64) -> Option<Color> {
        if t < self.domain[0] {
            if !self.extend[0] {
                return None;
            }
            return Some(self.function.color(self.domain[0]));
        }
        if t > self.domain[1] {
            if !self.extend[1] {
                return None;
            }
            return Some(self.function.color(self.domain[1]));
        }
        Some(self.function.color(t))
    }
}
