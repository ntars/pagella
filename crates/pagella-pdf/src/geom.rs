//! Geometry and paint primitives shared by the interpreter and devices.

use crate::object::Dict;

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

/// PDF blend mode (`ExtGState /BM`) used when compositing source onto backdrop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BlendMode {
    /// Normal alpha blending.
    #[default]
    Normal,
    /// Multiply backdrop and source.
    Multiply,
    /// Screen backdrop and source.
    Screen,
    /// Overlay backdrop with source.
    Overlay,
    /// Choose the darker component.
    Darken,
    /// Choose the lighter component.
    Lighten,
    /// Color-dodge source against backdrop.
    ColorDodge,
    /// Color-burn source against backdrop.
    ColorBurn,
    /// Hard-light (source as overlay selector).
    HardLight,
    /// Soft-light (source as soft overlay selector).
    SoftLight,
    /// Absolute difference.
    Difference,
    /// Exclusion (XOR-like).
    Exclusion,
    /// Hue of source with saturation/luminosity of backdrop.
    Hue,
    /// Saturation of source with hue/luminosity of backdrop.
    Saturation,
    /// Color (hue and saturation) of source with luminosity of backdrop.
    Color,
    /// Luminosity of source with color of backdrop.
    Luminosity,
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
    /// Records the start of a marked-content sequence (`/PName <</MCID n>> BDC`).
    ///
    /// Rendering devices may ignore this; accessibility/reading-order devices
    /// use it to associate content with structure MCIDs.
    fn begin_marked_content(&mut self, _tag: &str, _mcid: Option<i64>) {}
    /// Records the end of a marked-content sequence (`EMC`).
    fn end_marked_content(&mut self) {}
    /// Records Type 3 glyph metrics from a `d0` or `d1` CharProcs operator.
    ///
    /// `width` is the horizontal displacement in glyph space and `bbox` is
    /// `[llx, lly, urx, ury]` (`[0.0; 4]` for `d0`).
    fn set_type3_metrics(&mut self, _width: f64, _bbox: [f64; 4]) {}
    /// Records a text run whose glyphs are painted separately (Type 3).
    ///
    /// Rendering devices may ignore this hook; text extractors use it to
    /// capture the logical text without rendering fallback glyphs.
    fn record_text(&mut self, _run: &TextRun) {}
    /// Paints an image into the unit square transformed by `transform`.
    fn draw_image(&mut self, image: &Image, transform: &Matrix, fill_color: Color);
    /// Saves the device graphics state (`q`).
    fn save(&mut self) {}
    /// Restores the device graphics state (`Q`).
    fn restore(&mut self) {}
    /// Applies fill and stroke alpha from an ExtGState (`ca`/`CA`).
    fn set_graphics_state(&mut self, _fill_alpha: f64, _stroke_alpha: f64) {}
    /// Applies the current blend mode from an ExtGState (`/BM`).
    fn set_blend_mode(&mut self, _mode: BlendMode) {}
    /// Applies or clears the current soft mask from an ExtGState (`/SMask`).
    fn set_soft_mask(&mut self, _mask: Option<SoftMask>) {}
    /// Paints a Form XObject transparency group with the current blend mode.
    fn draw_transparency_group(
        &mut self,
        _content: &[u8],
        _resources: &Dict,
        _matrix: Matrix,
        _bbox: Option<[f64; 4]>,
        _isolated: bool,
        _knockout: bool,
    ) {
    }
    /// Paints a shading (gradient) in the current clipping region.
    fn fill_shading(&mut self, _shading: &Shading, _transform: &Matrix) {}
    /// Fills a path using a tiling or shading pattern.
    fn fill_path_pattern(
        &mut self,
        _path: &Path,
        _rule: FillRule,
        _color: Color,
        _pattern: &Pattern,
        _transform: &Matrix,
    ) {
    }
    /// Strokes a path using a tiling or shading pattern.
    fn stroke_path_pattern(
        &mut self,
        _path: &Path,
        _style: &StrokeStyle,
        _color: Color,
        _pattern: &Pattern,
        _transform: &Matrix,
    ) {
    }
}

/// A PDF pattern (tiling pattern or shading pattern) with its pattern matrix.
#[derive(Debug, Clone)]
pub struct Pattern {
    /// Pattern matrix mapping pattern space into user space.
    pub matrix: Matrix,
    /// Pattern content or shading.
    pub kind: PatternKind,
}

/// ExtGState soft mask (`/SMask`) transparency group.
#[derive(Debug, Clone)]
pub struct SoftMask {
    /// Decoded group content stream.
    pub content: Vec<u8>,
    /// Group resources dictionary.
    pub resources: Dict,
    /// Form matrix mapping group space into the page coordinate system.
    pub matrix: Matrix,
    /// Whether mask values are luminosity (`/Luminosity`) instead of alpha.
    pub luminosity: bool,
    /// Backdrop color for luminosity masks (normalized RGB).
    pub backdrop: [f64; 3],
    /// Optional transfer function applied after mask evaluation.
    pub transfer: Option<Box<Function>>,
}

/// Pattern kinds usable as a fill or stroke paint.
#[derive(Debug, Clone)]
pub enum PatternKind {
    /// PatternType 2: a shading painted through the pattern matrix.
    Shading(Box<Shading>),
    /// PatternType 1: a content stream repeated in a grid of cells.
    Tiling {
        /// Pattern cell bounding box `[x0, y0, x1, y1]` in pattern space.
        bbox: [f64; 4],
        /// Horizontal step between cells.
        x_step: f64,
        /// Vertical step between cells.
        y_step: f64,
        /// PaintType: 1 colored, 2 uncolored.
        paint_type: u32,
        /// TilingType.
        tiling_type: u32,
        /// Decoded pattern cell content stream.
        content: Vec<u8>,
        /// Resources dictionary for interpreting the cell content.
        resources: Dict,
    },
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
    /// Color function mapping parameter to components (absent for mesh shadings).
    pub function: Option<Function>,
    /// Color space of function outputs.
    pub color_space: ColorSpace,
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
    /// Type 1 function-based shading evaluated at `(x, y)`.
    Function {
        /// Domain `[x0, x1, y0, y1]`.
        domain: [f64; 4],
        /// Matrix mapping shading space to user space.
        matrix: Matrix,
        /// Optional bounding box clipping in shading space.
        bbox: Option<[f64; 4]>,
    },
    /// Type 4–7 Gouraud-shaded triangle or patch mesh.
    Mesh(Box<MeshShading>),
}

/// A mesh shading: pre-tessellated Gouraud triangles in shading space.
#[derive(Debug, Clone)]
pub struct MeshShading {
    /// Triangles with their vertex positions and RGB colors.
    pub triangles: Vec<MeshTriangle>,
    /// Matrix mapping shading space to user space.
    pub matrix: Matrix,
    /// Optional bounding box clipping in shading space.
    pub bbox: Option<[f64; 4]>,
}

/// One Gouraud triangle in a mesh shading.
#[derive(Debug, Clone)]
pub struct MeshTriangle {
    /// Three vertices (and their colors).
    pub vertices: [MeshVertex; 3],
}

/// A mesh vertex with position and resolved RGB color.
#[derive(Debug, Clone, Copy)]
pub struct MeshVertex {
    /// Shading-space x coordinate.
    pub x: f64,
    /// Shading-space y coordinate.
    pub y: f64,
    /// Resolved RGB color components in `0..=1`.
    pub color: [f64; 3],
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
    /// Type 4 PostScript calculator function.
    Calculator {
        /// Input domain pairs.
        domain: Vec<f64>,
        /// Output range pairs.
        range: Vec<f64>,
        /// Compiled calculator program.
        program: Vec<CalcOp>,
    },
    /// Type 0 sampled function with multilinear interpolation.
    Sampled {
        /// Input domain pairs.
        domain: Vec<f64>,
        /// Output range pairs.
        range: Vec<f64>,
        /// Sample grid size per input dimension.
        size: Vec<usize>,
        /// Bits per sample.
        bits: u32,
        /// Encode pairs per input dimension.
        encode: Vec<f64>,
        /// Decode pairs per output component.
        decode: Vec<f64>,
        /// Raw big-endian packed samples.
        samples: Vec<u8>,
    },
}

/// One compiled token of a PostScript calculator function.
#[derive(Debug, Clone)]
pub enum CalcOp {
    /// Numeric literal.
    Number(f64),
    /// Operator or keyword name.
    Operator(String),
    /// Parenthesized procedure block.
    Block(Vec<CalcOp>),
}

impl Function {
    /// Evaluates the function with an arbitrary input vector.
    #[must_use]
    pub fn eval_inputs(&self, inputs: &[f64]) -> Vec<f64> {
        if let Self::Sampled {
            domain,
            range,
            size,
            bits,
            encode,
            decode,
            samples,
        } = self
        {
            return eval_sampled(domain, range, size, *bits, encode, decode, samples, inputs);
        }
        if let Self::Calculator { range, program, .. } = self {
            let mut stack: Vec<CalcValue> = inputs.iter().copied().map(CalcValue::Number).collect();
            let _ = execute_calculator(program, &mut stack);
            let count = range.len() / 2;
            let mut outputs = Vec::with_capacity(count);
            let start = stack.len().saturating_sub(count);
            for index in 0..count {
                let value = match stack.get(start + index) {
                    Some(CalcValue::Number(value)) => *value,
                    _ => 0.0,
                };
                let low = range.get(index * 2).copied().unwrap_or(f64::NEG_INFINITY);
                let high = range.get(index * 2 + 1).copied().unwrap_or(f64::INFINITY);
                outputs.push(value.clamp(low, high));
            }
            return outputs;
        }
        self.eval(inputs.first().copied().unwrap_or(0.0))
    }

    /// Converts function outputs into a device color.
    #[must_use]
    pub fn outputs_to_color(outputs: &[f64]) -> Color {
        let at = |index: usize| outputs.get(index).copied().unwrap_or(0.0);
        match outputs.len() {
            0..=2 => Color::Gray(at(0)),
            3 => Color::Rgb(at(0), at(1), at(2)),
            _ => Color::Cmyk(at(0), at(1), at(2), at(3)),
        }
    }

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
            Self::Calculator { .. } | Self::Sampled { .. } => self.eval_inputs(&[t]),
        }
    }

    /// Evaluates the function and converts its outputs to a color.
    ///
    /// This is the allocation-free path used by gradient rendering.
    #[must_use]
    pub fn color(&self, t: f64) -> Color {
        if matches!(self, Self::Calculator { .. } | Self::Sampled { .. }) {
            return Self::outputs_to_color(&self.eval_inputs(&[t]));
        }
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
                let value = |index: usize| -> f64 {
                    let a = c0.get(index).copied().unwrap_or(0.0);
                    let b = c1.get(index).copied().unwrap_or(0.0);
                    a + factor * (b - a)
                };
                match c0.len().max(c1.len()) {
                    0 => Color::Gray(0.0),
                    1 | 2 => Color::Gray(value(0)),
                    3 => Color::Rgb(value(0), value(1), value(2)),
                    _ => Color::Cmyk(value(0), value(1), value(2), value(3)),
                }
            }
            Self::Stitching { .. } => {
                let (index, encoded) = self.stitch(t);
                match self {
                    Self::Stitching { functions, .. } => functions[index].color(encoded),
                    Self::Exponential { .. } | Self::Calculator { .. } | Self::Sampled { .. } => {
                        unreachable!()
                    }
                }
            }
            Self::Calculator { .. } | Self::Sampled { .. } => {
                Self::outputs_to_color(&self.eval_inputs(&[t]))
            }
        }
    }

    /// Maps `t` to the active sub-function index and encoded input.
    fn stitch(&self, t: f64) -> (usize, f64) {
        let Self::Stitching {
            domain,
            functions,
            bounds,
            encode,
        } = self
        else {
            return (0, t);
        };
        let count = functions.len();
        if count == 0 {
            return (0, 0.0);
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
        (index, encoded)
    }
}

#[derive(Debug, Clone)]
enum CalcValue {
    Number(f64),
    Bool(bool),
    Block(Vec<CalcOp>),
}

fn execute_calculator(program: &[CalcOp], stack: &mut Vec<CalcValue>) -> Option<()> {
    for token in program {
        match token {
            CalcOp::Number(value) => stack.push(CalcValue::Number(*value)),
            CalcOp::Block(block) => stack.push(CalcValue::Block(block.clone())),
            CalcOp::Operator(operator) => match operator.as_str() {
                "true" => stack.push(CalcValue::Bool(true)),
                "false" => stack.push(CalcValue::Bool(false)),
                "pop" => {
                    stack.pop()?;
                }
                "dup" => {
                    let top = stack.last()?.clone();
                    stack.push(top);
                }
                "exch" => {
                    let len = stack.len();
                    if len < 2 {
                        return None;
                    }
                    stack.swap(len - 1, len - 2);
                }
                "copy" => {
                    let count = pop_number(stack)? as usize;
                    let len = stack.len();
                    if count > len {
                        return None;
                    }
                    let copied: Vec<CalcValue> = stack[len - count..].to_vec();
                    stack.extend(copied);
                }
                "index" => {
                    let index = pop_number(stack)? as usize;
                    let len = stack.len();
                    if index >= len {
                        return None;
                    }
                    let value = stack[len - 1 - index].clone();
                    stack.push(value);
                }
                "roll" => {
                    let shift = pop_number(stack)? as i64;
                    let count = pop_number(stack)? as usize;
                    let len = stack.len();
                    if count > len || count == 0 {
                        return None;
                    }
                    let start = len - count;
                    let slice = &mut stack[start..];
                    let shift = shift.rem_euclid(count as i64) as usize;
                    slice.rotate_right(shift);
                }
                "add" | "sub" | "mul" | "div" | "idiv" | "mod" | "exp" | "atan" | "eq" | "ne"
                | "gt" | "ge" | "lt" | "le" | "and" | "or" | "xor" => {
                    let b = pop_number(stack)?;
                    let a = pop_number(stack)?;
                    let result = match operator.as_str() {
                        "add" => a + b,
                        "sub" => a - b,
                        "mul" => a * b,
                        "div" => {
                            if b == 0.0 {
                                return None;
                            }
                            a / b
                        }
                        "idiv" => {
                            if b == 0.0 {
                                return None;
                            }
                            (a / b).trunc()
                        }
                        "mod" => {
                            if b == 0.0 {
                                return None;
                            }
                            a % b
                        }
                        "exp" => a.powf(b),
                        "atan" => {
                            let mut degrees = a.atan2(b).to_degrees();
                            if degrees < 0.0 {
                                degrees += 360.0;
                            }
                            if degrees >= 360.0 {
                                degrees -= 360.0;
                            }
                            degrees
                        }
                        "eq" => {
                            let value = a == b;
                            stack.push(CalcValue::Bool(value));
                            continue;
                        }
                        "ne" => {
                            let value = a != b;
                            stack.push(CalcValue::Bool(value));
                            continue;
                        }
                        "gt" => {
                            let value = a > b;
                            stack.push(CalcValue::Bool(value));
                            continue;
                        }
                        "ge" => {
                            let value = a >= b;
                            stack.push(CalcValue::Bool(value));
                            continue;
                        }
                        "lt" => {
                            let value = a < b;
                            stack.push(CalcValue::Bool(value));
                            continue;
                        }
                        "le" => {
                            let value = a <= b;
                            stack.push(CalcValue::Bool(value));
                            continue;
                        }
                        "and" => {
                            let value = a != 0.0 && b != 0.0;
                            stack.push(CalcValue::Bool(value));
                            continue;
                        }
                        "or" => {
                            let value = a != 0.0 || b != 0.0;
                            stack.push(CalcValue::Bool(value));
                            continue;
                        }
                        "xor" => {
                            let value = (a != 0.0) ^ (b != 0.0);
                            stack.push(CalcValue::Bool(value));
                            continue;
                        }
                        _ => return None,
                    };
                    stack.push(CalcValue::Number(result));
                }
                "not" => {
                    let value = pop_bool(stack)?;
                    stack.push(CalcValue::Bool(!value));
                }
                "abs" | "neg" | "sqrt" | "ln" | "log" | "ceiling" | "floor" | "round" | "trunc"
                | "cvi" | "cvr" | "sin" | "cos" => {
                    let a = pop_number(stack)?;
                    let result = match operator.as_str() {
                        "abs" => a.abs(),
                        "neg" => -a,
                        "sqrt" => a.sqrt(),
                        "ln" => a.ln(),
                        "log" => a.log10(),
                        "ceiling" => a.ceil(),
                        "floor" => a.floor(),
                        "round" => a.round(),
                        "trunc" | "cvi" => a.trunc(),
                        "cvr" => a,
                        "sin" => a.to_radians().sin(),
                        "cos" => a.to_radians().cos(),
                        _ => return None,
                    };
                    stack.push(CalcValue::Number(result));
                }
                "if" => {
                    let Some(CalcValue::Block(block)) = stack.pop() else {
                        return None;
                    };
                    let condition = pop_bool(stack)?;
                    if condition {
                        execute_calculator(&block, stack)?;
                    }
                }
                "ifelse" => {
                    let Some(CalcValue::Block(otherwise)) = stack.pop() else {
                        return None;
                    };
                    let Some(CalcValue::Block(then)) = stack.pop() else {
                        return None;
                    };
                    let condition = pop_bool(stack)?;
                    if condition {
                        execute_calculator(&then, stack)?;
                    } else {
                        execute_calculator(&otherwise, stack)?;
                    }
                }
                _ => return None,
            },
        }
    }
    Some(())
}

fn pop_number(stack: &mut Vec<CalcValue>) -> Option<f64> {
    match stack.pop()? {
        CalcValue::Number(value) => Some(value),
        _ => None,
    }
}

fn pop_bool(stack: &mut Vec<CalcValue>) -> Option<bool> {
    match stack.pop()? {
        CalcValue::Bool(value) => Some(value),
        CalcValue::Number(value) => Some(value != 0.0),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn eval_sampled(
    domain: &[f64],
    range: &[f64],
    size: &[usize],
    bits: u32,
    encode: &[f64],
    decode: &[f64],
    samples: &[u8],
    inputs: &[f64],
) -> Vec<f64> {
    let dimensions = size.len();
    let outputs = range.len() / 2;
    if dimensions == 0 || outputs == 0 || bits == 0 || bits > 16 || dimensions > 8 {
        return vec![0.0; outputs];
    }
    let mut coords = Vec::with_capacity(dimensions);
    for (dim, &raw_size) in size.iter().enumerate().take(dimensions) {
        let count = raw_size.max(1);
        let d0 = domain.get(dim * 2).copied().unwrap_or(0.0);
        let d1 = domain.get(dim * 2 + 1).copied().unwrap_or(1.0);
        let span = d1 - d0;
        let input = inputs.get(dim).copied().unwrap_or(d0);
        let t = if span.abs() < f64::EPSILON {
            0.0
        } else {
            ((input - d0) / span).clamp(0.0, 1.0)
        };
        let e0 = encode.get(dim * 2).copied().unwrap_or(0.0);
        let e1 = encode
            .get(dim * 2 + 1)
            .copied()
            .unwrap_or((count - 1) as f64);
        let coordinate = (e0 + t * (e1 - e0)).clamp(0.0, (count - 1) as f64);
        coords.push(coordinate);
    }
    let sample_value = |flat_index: usize, component: usize| -> f64 {
        let linear = flat_index * outputs + component;
        let bit_pos = linear * bits as usize;
        let byte_index = bit_pos / 8;
        let bit_offset = bit_pos % 8;
        let raw = if bits == 8 && bit_offset == 0 {
            samples.get(byte_index).copied().unwrap_or(0) as u32
        } else {
            let mut acc = 0u32;
            for bit in 0..bits as usize {
                let position = bit_pos + bit;
                let byte = samples.get(position / 8).copied().unwrap_or(0);
                let shift = 7 - (position % 8);
                acc = (acc << 1) | u32::from((byte >> shift) & 1);
            }
            acc
        };
        raw as f64 / ((1u32 << bits) - 1) as f64
    };
    let mut result = vec![0.0; outputs];
    let corners = 1usize << dimensions;
    for corner in 0..corners {
        let mut weight = 1.0;
        let mut flat = 0usize;
        let mut stride = 1usize;
        for (dim, &raw_size) in size.iter().enumerate().take(dimensions) {
            let count = raw_size.max(1);
            let coordinate = coords[dim];
            let lower = coordinate.floor() as usize;
            let fraction = coordinate - lower as f64;
            let upper = (lower + 1).min(count - 1);
            let flip = (corner >> dim) & 1 != 0;
            let index = if flip { upper } else { lower };
            weight *= if flip { fraction } else { 1.0 - fraction };
            flat += index * stride;
            stride *= count;
        }
        if weight == 0.0 {
            continue;
        }
        for (component, slot) in result.iter_mut().enumerate().take(outputs) {
            let normalized = sample_value(flat, component);
            let d0 = decode
                .get(component * 2)
                .copied()
                .unwrap_or_else(|| range.get(component * 2).copied().unwrap_or(0.0));
            let d1 = decode
                .get(component * 2 + 1)
                .copied()
                .unwrap_or_else(|| range.get(component * 2 + 1).copied().unwrap_or(1.0));
            *slot += weight * (d0 + normalized * (d1 - d0));
        }
    }
    for (component, slot) in result.iter_mut().enumerate().take(outputs) {
        let low = range
            .get(component * 2)
            .copied()
            .unwrap_or(f64::NEG_INFINITY);
        let high = range
            .get(component * 2 + 1)
            .copied()
            .unwrap_or(f64::INFINITY);
        *slot = slot.clamp(low, high);
    }
    result
}

fn icc_be_u32(bytes: &[u8]) -> Option<u32> {
    let bytes: [u8; 4] = bytes.get(..4)?.try_into().ok()?;
    Some(u32::from_be_bytes(bytes))
}

fn icc_be_u16(bytes: &[u8]) -> Option<u16> {
    let bytes: [u8; 2] = bytes.get(..2)?.try_into().ok()?;
    Some(u16::from_be_bytes(bytes))
}

fn icc_tag<'a>(data: &'a [u8], signature: &[u8; 4]) -> Option<&'a [u8]> {
    let count = usize::try_from(icc_be_u32(data.get(128..132)?)?).ok()?;
    if count > 4096 {
        return None;
    }
    for index in 0..count {
        let start = 132usize.checked_add(index.checked_mul(12)?)?;
        let entry = data.get(start..start + 12)?;
        if entry.get(..4)? != signature {
            continue;
        }
        let offset = usize::try_from(icc_be_u32(entry.get(4..8)?)?).ok()?;
        let size = usize::try_from(icc_be_u32(entry.get(8..12)?)?).ok()?;
        return data.get(offset..offset.checked_add(size)?);
    }
    None
}

fn icc_xyz(data: &[u8], signature: &[u8; 4]) -> Option<[f64; 3]> {
    let tag = icc_tag(data, signature)?;
    if tag.get(..4)? != b"XYZ " {
        return None;
    }
    let fixed = |offset: usize| -> Option<f64> {
        let bytes: [u8; 4] = tag.get(offset..offset + 4)?.try_into().ok()?;
        Some(f64::from(i32::from_be_bytes(bytes)) / 65_536.0)
    };
    Some([fixed(8)?, fixed(12)?, fixed(16)?])
}

fn icc_gamma(data: &[u8], signature: &[u8; 4]) -> Option<f64> {
    let tag = icc_tag(data, signature)?;
    if tag.get(..4)? != b"curv" {
        return None;
    }
    match icc_be_u32(tag.get(8..12)?)? {
        0 => Some(1.0),
        1 => Some(f64::from(icc_be_u16(tag.get(12..14)?)?) / 256.0),
        _ => None,
    }
}

/// Parses an ICC matrix-shaper gray or RGB profile into a calibrated color space.
pub(crate) fn parse_icc_color_space(data: &[u8], components: i64) -> Option<ColorSpace> {
    match components {
        1 => Some(ColorSpace::CalGray {
            gamma: icc_gamma(data, b"kTRC").unwrap_or(1.0),
            white_point: icc_xyz(data, b"wtpt")?,
        }),
        3 => {
            let r = icc_xyz(data, b"rXYZ")?;
            let g = icc_xyz(data, b"gXYZ")?;
            let b = icc_xyz(data, b"bXYZ")?;
            let gamma = [
                icc_gamma(data, b"rTRC").unwrap_or(1.0),
                icc_gamma(data, b"gTRC").unwrap_or(1.0),
                icc_gamma(data, b"bTRC").unwrap_or(1.0),
            ];
            let white_point = icc_xyz(data, b"wtpt")?;
            Some(ColorSpace::CalRgb {
                gamma,
                matrix: [r[0], g[0], b[0], r[1], g[1], b[1], r[2], g[2], b[2]],
                white_point,
            })
        }
        4 => Some(ColorSpace::DeviceCmyk),
        _ => None,
    }
}

/// A parsed PDF color space used to map shading component values to colors.
#[derive(Debug, Clone)]
pub enum ColorSpace {
    /// Single-component grayscale.
    DeviceGray,
    /// Three-component RGB.
    DeviceRgb,
    /// Four-component CMYK.
    DeviceCmyk,
    /// Separation color space with alternate space and tint transform.
    Separation {
        /// Alternate color space receiving tint transform outputs.
        alternate: Box<ColorSpace>,
        /// Tint transform function.
        tint: Box<Function>,
    },
    /// DeviceN color space with `count` inputs and alternate space.
    DeviceN {
        /// Number of colorant components.
        count: usize,
        /// Alternate color space.
        alternate: Box<ColorSpace>,
        /// Tint transform function.
        tint: Box<Function>,
    },
    /// Indexed color space with lookup table entries.
    Indexed {
        /// Base color space for table entries.
        base: Box<ColorSpace>,
        /// Highest valid index.
        hival: usize,
        /// Component values for entries `0..=hival`.
        lookup: Vec<f64>,
    },
    /// Calibrated grayscale (`CalGray` or ICC gray matrix-shaper).
    CalGray {
        /// Decoding gamma (1.0 is linear).
        gamma: f64,
        /// CIE XYZ white point.
        white_point: [f64; 3],
    },
    /// Calibrated RGB (`CalRGB` or ICC matrix-shaper profile).
    CalRgb {
        /// Per-channel decoding gamma.
        gamma: [f64; 3],
        /// Linear RGB to XYZ matrix in row-major order.
        matrix: [f64; 9],
        /// CIE XYZ white point.
        white_point: [f64; 3],
    },
    /// CIE L*a*b* color space.
    Lab {
        /// CIE XYZ white point.
        white_point: [f64; 3],
        /// `[a_min, a_max, b_min, b_max]`.
        range: [f64; 4],
    },
}

fn apply3(matrix: &[f64; 9], x: f64, y: f64, z: f64) -> (f64, f64, f64) {
    (
        matrix[0] * x + matrix[1] * y + matrix[2] * z,
        matrix[3] * x + matrix[4] * y + matrix[5] * z,
        matrix[6] * x + matrix[7] * y + matrix[8] * z,
    )
}

fn bradford_adapt(
    xyz: (f64, f64, f64),
    source: [f64; 3],
    destination: [f64; 3],
) -> (f64, f64, f64) {
    let cone = [
        0.8951, 0.2664, -0.1614, -0.7502, 1.7135, 0.0367, 0.0389, -0.0685, 1.0296,
    ];
    let inverse = [
        0.986_992_9,
        -0.147_054_3,
        0.159_962_7,
        0.432_305_3,
        0.518_360_3,
        0.049_291_2,
        -0.008_528_7,
        0.040_042_7,
        0.968_486_6,
    ];
    let day_light = [0.950_47, 1.0, 1.088_83];
    let source_white = if source.iter().all(|value| *value <= 0.0) {
        day_light
    } else {
        source
    };
    let destination_white = if destination.iter().all(|value| *value <= 0.0) {
        day_light
    } else {
        destination
    };
    let (sc0, sc1, sc2) = apply3(&cone, source_white[0], source_white[1], source_white[2]);
    let (dc0, dc1, dc2) = apply3(
        &cone,
        destination_white[0],
        destination_white[1],
        destination_white[2],
    );
    let (cx, cy, cz) = apply3(&cone, xyz.0, xyz.1, xyz.2);
    let adapted_cone = (
        cx * dc0 / sc0.max(1e-9),
        cy * dc1 / sc1.max(1e-9),
        cz * dc2 / sc2.max(1e-9),
    );
    apply3(&inverse, adapted_cone.0, adapted_cone.1, adapted_cone.2)
}

fn srgb_from_xyz(x: f64, y: f64, z: f64, white_point: [f64; 3]) -> Color {
    let (ax, ay, az) = bradford_adapt((x, y, z), white_point, [0.950_47, 1.0, 1.088_83]);
    let linear = [
        3.240_454_2 * ax - 1.537_138_5 * ay - 0.498_531_4 * az,
        -0.969_266_0 * ax + 1.876_010_8 * ay + 0.041_556_0 * az,
        0.055_643_1 * ax - 0.204_025_9 * ay + 1.057_225_2 * az,
    ];
    let encode = |value: f64| {
        let value = value.clamp(0.0, 1.0);
        if value <= 0.003_130_8 {
            12.92 * value
        } else {
            1.055 * value.powf(1.0 / 2.4) - 0.055
        }
    };
    Color::Rgb(encode(linear[0]), encode(linear[1]), encode(linear[2]))
}

fn lab_to_color(components: &[f64], white_point: [f64; 3], range: [f64; 4]) -> Color {
    let l = components.first().copied().unwrap_or(0.0).clamp(0.0, 100.0);
    let a = components
        .get(1)
        .copied()
        .unwrap_or(0.0)
        .clamp(range[0], range[1]);
    let b = components
        .get(2)
        .copied()
        .unwrap_or(0.0)
        .clamp(range[2], range[3]);
    let fy = (l + 16.0) / 116.0;
    let fx = fy + a / 500.0;
    let fz = fy - b / 200.0;
    let inverse = |value: f64| -> f64 {
        if value > 6.0 / 29.0 {
            value * value * value
        } else {
            3.0 * (6.0f64 / 29.0).powi(2) * (value - 4.0 / 29.0)
        }
    };
    let x = white_point[0] * inverse(fx);
    let y = white_point[1] * inverse(fy);
    let z = white_point[2] * inverse(fz);
    srgb_from_xyz(x, y, z, white_point)
}

impl ColorSpace {
    /// Number of components used to specify a color in this color space.
    #[must_use]
    pub fn components(&self) -> usize {
        match self {
            Self::DeviceGray | Self::Indexed { .. } | Self::CalGray { .. } => 1,
            Self::DeviceRgb | Self::CalRgb { .. } | Self::Lab { .. } => 3,
            Self::DeviceCmyk => 4,
            Self::Separation { .. } => 1,
            Self::DeviceN { count, .. } => *count,
        }
    }

    /// Converts component values in this color space to a device color.
    #[must_use]
    pub fn to_color(&self, components: &[f64]) -> Color {
        match self {
            Self::DeviceGray => Color::Gray(components.first().copied().unwrap_or(0.0)),
            Self::DeviceRgb => Color::Rgb(
                components.first().copied().unwrap_or(0.0),
                components.get(1).copied().unwrap_or(0.0),
                components.get(2).copied().unwrap_or(0.0),
            ),
            Self::DeviceCmyk => Color::Cmyk(
                components.first().copied().unwrap_or(0.0),
                components.get(1).copied().unwrap_or(0.0),
                components.get(2).copied().unwrap_or(0.0),
                components.get(3).copied().unwrap_or(0.0),
            ),
            Self::Separation { alternate, tint } => {
                let tint_value = components.first().copied().unwrap_or(0.0);
                let transformed = tint.eval_inputs(&[tint_value]);
                alternate.to_color(&transformed)
            }
            Self::DeviceN {
                count,
                alternate,
                tint,
            } => {
                let mut inputs = vec![0.0; *count];
                for (slot, value) in inputs.iter_mut().zip(components.iter()) {
                    *slot = *value;
                }
                let transformed = tint.eval_inputs(&inputs);
                alternate.to_color(&transformed)
            }
            Self::Indexed {
                base,
                hival,
                lookup,
            } => {
                let base_count = base.components();
                let index = components
                    .first()
                    .copied()
                    .unwrap_or(0.0)
                    .round()
                    .clamp(0.0, *hival as f64) as usize;
                let start = index * base_count;
                let values = lookup.get(start..start + base_count).unwrap_or(&[]);
                base.to_color(values)
            }
            Self::CalGray { gamma, white_point } => {
                let gray = components
                    .first()
                    .copied()
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0)
                    .powf(gamma.max(1e-6));
                srgb_from_xyz(
                    white_point[0] * gray,
                    white_point[1] * gray,
                    white_point[2] * gray,
                    *white_point,
                )
            }
            Self::CalRgb {
                gamma,
                matrix,
                white_point,
            } => {
                let linear = [
                    components
                        .first()
                        .copied()
                        .unwrap_or(0.0)
                        .clamp(0.0, 1.0)
                        .powf(gamma[0].max(1e-6)),
                    components
                        .get(1)
                        .copied()
                        .unwrap_or(0.0)
                        .clamp(0.0, 1.0)
                        .powf(gamma[1].max(1e-6)),
                    components
                        .get(2)
                        .copied()
                        .unwrap_or(0.0)
                        .clamp(0.0, 1.0)
                        .powf(gamma[2].max(1e-6)),
                ];
                let (x, y, z) = apply3(matrix, linear[0], linear[1], linear[2]);
                srgb_from_xyz(x, y, z, *white_point)
            }
            Self::Lab { white_point, range } => lab_to_color(components, *white_point, *range),
        }
    }
}

impl Shading {
    /// Returns the color at parameter `t`, honoring the extend flags.
    #[must_use]
    pub fn color_at(&self, t: f64) -> Option<Color> {
        let function = self.function.as_ref()?;
        if t < self.domain[0] {
            if !self.extend[0] {
                return None;
            }
            let outputs = function.eval(self.domain[0]);
            return Some(self.color_space.to_color(&outputs));
        }
        if t > self.domain[1] {
            if !self.extend[1] {
                return None;
            }
            let outputs = function.eval(self.domain[1]);
            return Some(self.color_space.to_color(&outputs));
        }
        let outputs = function.eval(t);
        Some(self.color_space.to_color(&outputs))
    }
}

#[cfg(test)]
mod calculator_tests {
    use super::*;

    #[test]
    fn postscript_atan_returns_full_circle() {
        let function = Function::Calculator {
            domain: Vec::new(),
            range: vec![0.0, 360.0],
            program: vec![
                CalcOp::Number(-1.0),
                CalcOp::Number(-1.0),
                CalcOp::Operator("atan".to_string()),
            ],
        };
        let outputs = function.eval_inputs(&[]);
        assert!((outputs[0] - 225.0).abs() < 1e-9, "{outputs:?}");

        let vertical = Function::Calculator {
            domain: Vec::new(),
            range: vec![0.0, 360.0],
            program: vec![
                CalcOp::Number(-1.0),
                CalcOp::Number(0.0),
                CalcOp::Operator("atan".to_string()),
            ],
        };
        let outputs = vertical.eval_inputs(&[]);
        assert!((outputs[0] - 270.0).abs() < 1e-9, "{outputs:?}");
    }

    #[test]
    fn calibrated_gray_and_lab_convert_to_srgb() {
        let gray = ColorSpace::CalGray {
            gamma: 1.0,
            white_point: [0.950_47, 1.0, 1.088_83],
        };
        let Color::Rgb(r, g, b) = gray.to_color(&[0.5]) else {
            panic!("expected RGB");
        };
        assert!((r - 0.735_357).abs() < 1e-3, "{r} {g} {b}");
        assert!((r - g).abs() < 1e-6 && (g - b).abs() < 1e-6);
        let lab = ColorSpace::Lab {
            white_point: [0.950_47, 1.0, 1.088_83],
            range: [-100.0, 100.0, -100.0, 100.0],
        };
        let Color::Rgb(r, g, b) = lab.to_color(&[100.0, 0.0, 0.0]) else {
            panic!("expected RGB");
        };
        assert!(r > 0.99 && g > 0.99 && b > 0.99, "{r} {g} {b}");
        let Color::Rgb(r, g, b) = lab.to_color(&[0.0, 0.0, 0.0]) else {
            panic!("expected RGB");
        };
        assert!(r < 0.01 && g < 0.01 && b < 0.01, "{r} {g} {b}");

        let rgb = ColorSpace::CalRgb {
            gamma: [1.0, 1.0, 1.0],
            matrix: [
                0.4497, 0.3163, 0.1845, 0.2446, 0.672, 0.0833, 0.0252, 0.1412, 0.9227,
            ],
            white_point: [0.9505, 1.0, 1.089],
        };
        let Color::Rgb(r, g, b) = rgb.to_color(&[1.0, 1.0, 1.0]) else {
            panic!("expected RGB");
        };
        assert!(r > 0.99 && g > 0.99 && b > 0.99, "{r} {g} {b}");
    }

    #[test]
    fn parses_icc_matrix_shaper_profile() {
        fn xyz_tag(values: [f64; 3]) -> Vec<u8> {
            let mut tag = b"XYZ \0\0\0\0".to_vec();
            for value in values {
                tag.extend_from_slice(&((value * 65_536.0).round() as i32).to_be_bytes());
            }
            tag
        }
        let tags = [
            (*b"wtpt", xyz_tag([0.9642, 1.0, 0.8249])),
            (*b"rXYZ", xyz_tag([0.436, 0.2225, 0.0139])),
            (*b"gXYZ", xyz_tag([0.3851, 0.7169, 0.0971])),
            (*b"bXYZ", xyz_tag([0.1431, 0.0606, 0.7141])),
        ];
        let mut profile = vec![0u8; 128];
        profile.extend_from_slice(&(tags.len() as u32).to_be_bytes());
        let mut offset = 132 + tags.len() * 12;
        let mut body = Vec::new();
        for (signature, tag) in &tags {
            profile.extend_from_slice(signature);
            profile.extend_from_slice(&(offset as u32).to_be_bytes());
            profile.extend_from_slice(&(tag.len() as u32).to_be_bytes());
            offset += tag.len();
            body.extend_from_slice(tag);
        }
        profile.extend_from_slice(&body);
        let space = parse_icc_color_space(&profile, 3).expect("ICC profile should parse");
        let Color::Rgb(r, g, b) = space.to_color(&[1.0, 1.0, 1.0]) else {
            panic!("expected RGB");
        };
        assert!(r > 0.99 && g > 0.99 && b > 0.99, "{r} {g} {b}");
    }
    #[test]
    fn matrix_transforms_apply_multiply_and_determinant() {
        assert_eq!(Matrix::identity().apply(3.0, 4.0), (3.0, 4.0));
        assert_eq!(Matrix::translate(10.0, 20.0).apply(1.0, 2.0), (11.0, 22.0));
        assert_eq!(Matrix::scale(2.0, 3.0).apply(4.0, 5.0), (8.0, 15.0));
        let (x, y) = Matrix::rotate(std::f64::consts::FRAC_PI_2).apply(1.0, 0.0);
        assert!(x.abs() < 1e-9 && (y - 1.0).abs() < 1e-9, "{x} {y}");

        // The product applies `self` then `other` in this representation.
        let composed = Matrix::translate(5.0, 0.0).multiply(&Matrix::scale(2.0, 2.0));
        assert_eq!(composed.apply(1.0, 1.0), (12.0, 2.0));
        assert_eq!(composed.determinant(), 4.0);
        assert_eq!(Matrix::identity().determinant(), 1.0);
        let singular = Matrix::new(1.0, 2.0, 2.0, 4.0, 0.0, 0.0);
        assert_eq!(singular.determinant(), 0.0);
    }

    #[test]
    fn colors_and_paths_behave_as_expected() {
        assert_eq!(Color::Gray(0.25).to_rgb(), (0.25, 0.25, 0.25));
        assert_eq!(Color::Rgb(0.1, 0.2, 0.3).to_rgb(), (0.1, 0.2, 0.3));
        let (r, g, b) = Color::Cmyk(1.0, 0.0, 0.0, 0.0).to_rgb();
        assert_eq!((r, g, b), (0.0, 1.0, 1.0));
        let (r, g, b) = Color::Cmyk(0.0, 0.0, 0.0, 1.0).to_rgb();
        assert_eq!((r, g, b), (0.0, 0.0, 0.0));

        let mut path = Path::new();
        assert!(path.is_empty());
        // line_to without a subpath starts one.
        path.line_to(1.0, 2.0);
        assert_eq!(path.subpaths[0].start, (1.0, 2.0));
        path.move_to(0.0, 0.0);
        path.line_to(10.0, 0.0);
        path.curve_to((1.0, 1.0), (2.0, 2.0), (3.0, 3.0));
        path.close();
        let subpath = path.subpaths.last().expect("subpath");
        assert!(subpath.closed);
        assert_eq!(subpath.segments.len(), 2);
        assert_eq!(subpath.segments[0], Segment::Line(10.0, 0.0));
        // curve_to without a subpath starts one at the endpoint.
        let mut only_curve = Path::new();
        only_curve.curve_to((1.0, 1.0), (2.0, 2.0), (4.0, 5.0));
        assert_eq!(only_curve.subpaths[0].start, (4.0, 5.0));
        only_curve.close();
        assert!(only_curve.subpaths[0].closed);
    }

    #[test]
    fn exponential_and_stitching_functions_interpolate() {
        let linear = Function::Exponential {
            domain: [0.0, 2.0],
            c0: vec![0.0, 1.0],
            c1: vec![1.0, 3.0],
            exponent: 1.0,
        };
        let mid = linear.eval(1.0);
        assert!(
            (mid[0] - 0.5).abs() < 1e-9 && (mid[1] - 2.0).abs() < 1e-9,
            "{mid:?}"
        );
        // Out-of-domain inputs clamp to the domain ends.
        assert_eq!(linear.eval(-5.0), vec![0.0, 1.0]);
        assert_eq!(linear.eval(50.0), vec![1.0, 3.0]);
        let squared = Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![0.0],
            c1: vec![1.0],
            exponent: 2.0,
        };
        assert!((squared.eval(0.5)[0] - 0.25).abs() < 1e-9);
        assert_eq!(Function::outputs_to_color(&[0.5]), Color::Gray(0.5));
        assert_eq!(
            Function::outputs_to_color(&[0.1, 0.2, 0.3]),
            Color::Rgb(0.1, 0.2, 0.3)
        );
        assert_eq!(
            Function::outputs_to_color(&[0.1, 0.2, 0.3, 0.4]),
            Color::Cmyk(0.1, 0.2, 0.3, 0.4)
        );

        let stitched = Function::Stitching {
            domain: [0.0, 1.0],
            functions: vec![
                Function::Exponential {
                    domain: [0.0, 1.0],
                    c0: vec![0.0],
                    c1: vec![1.0],
                    exponent: 1.0,
                },
                Function::Exponential {
                    domain: [0.0, 1.0],
                    c0: vec![1.0],
                    c1: vec![0.0],
                    exponent: 1.0,
                },
            ],
            bounds: vec![0.5],
            encode: vec![0.0, 1.0, 0.0, 1.0],
        };
        assert!((stitched.eval(0.25)[0] - 0.5).abs() < 1e-9);
        assert!((stitched.eval(0.75)[0] - 0.5).abs() < 1e-9);
        assert!((stitched.eval(0.0)[0]).abs() < 1e-9);
    }

    #[test]
    fn shading_color_at_honours_extend_flags() {
        let function = Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![0.0],
            c1: vec![1.0],
            exponent: 1.0,
        };
        let mut shading = Shading {
            kind: ShadingKind::Axial {
                start: [0.0, 0.0],
                end: [100.0, 0.0],
            },
            domain: [0.0, 1.0],
            extend: [false, false],
            function: Some(function.clone()),
            color_space: ColorSpace::DeviceGray,
        };
        assert!(shading.color_at(-1.0).is_none());
        assert!(shading.color_at(2.0).is_none());
        assert!(shading.color_at(0.5).is_some());

        shading.extend = [true, true];
        assert_eq!(shading.color_at(-1.0), Some(Color::Gray(0.0)));
        assert_eq!(shading.color_at(9.0), Some(Color::Gray(1.0)));

        shading.function = None;
        assert!(shading.color_at(0.5).is_none());
    }
}

#[cfg(test)]
mod geom_helper_tests {
    use super::*;

    #[test]
    fn matrix_identity_and_rotate() {
        let m = Matrix::identity();
        assert_eq!(m, Matrix::new(1.0, 0.0, 0.0, 1.0, 0.0, 0.0));
        let r = Matrix::rotate(std::f64::consts::FRAC_PI_2);
        assert!((r.a - 0.0).abs() < 1e-9);
        assert!((r.b - 1.0).abs() < 1e-9);
        assert!((r.c - (-1.0)).abs() < 1e-9);
        assert!((r.d - 0.0).abs() < 1e-9);
    }

    #[test]
    fn matrix_multiply_and_apply() {
        let t = Matrix::translate(10.0, 20.0);
        let s = Matrix::scale(2.0, 3.0);
        let m = t.multiply(&s);
        // multiply applies self (translate) first, then other (scale)
        assert!((m.a - 2.0).abs() < 1e-9);
        assert!((m.d - 3.0).abs() < 1e-9);
        assert!((m.e - 20.0).abs() < 1e-9);
        assert!((m.f - 60.0).abs() < 1e-9);
        let (x, y) = m.apply(1.0, 1.0);
        assert!((x - 22.0).abs() < 1e-9);
        assert!((y - 63.0).abs() < 1e-9);
    }

    #[test]
    fn matrix_determinant() {
        let m = Matrix::new(2.0, 0.0, 0.0, 3.0, 0.0, 0.0);
        assert!((m.determinant() - 6.0).abs() < 1e-9);
        let singular = Matrix::new(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
        assert!((singular.determinant() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn path_builder() {
        let mut path = Path::new();
        assert!(path.is_empty());
        path.move_to(10.0, 20.0);
        path.line_to(30.0, 40.0);
        path.curve_to((50.0, 50.0), (60.0, 60.0), (70.0, 70.0));
        path.close();
        assert!(!path.is_empty());
    }

    #[test]
    fn color_to_rgb_variants() {
        let gray = Color::Gray(0.5);
        assert_eq!(gray.to_rgb(), (0.5, 0.5, 0.5));
        let rgb = Color::Rgb(0.1, 0.2, 0.3);
        assert_eq!(rgb.to_rgb(), (0.1, 0.2, 0.3));
        let cmyk = Color::Cmyk(0.0, 0.0, 0.0, 1.0);
        assert_eq!(cmyk.to_rgb(), (0.0, 0.0, 0.0));
    }

    #[test]
    fn color_space_components() {
        assert_eq!(ColorSpace::DeviceGray.components(), 1);
        assert_eq!(ColorSpace::DeviceRgb.components(), 3);
        assert_eq!(ColorSpace::DeviceCmyk.components(), 4);
    }

    #[test]
    fn function_eval_exponential() {
        let function = Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![0.0, 0.0],
            c1: vec![1.0, 1.0],
            exponent: 2.0,
        };
        let outputs = function.eval_inputs(&[0.5]);
        assert_eq!(outputs.len(), 2);
        assert!((outputs[0] - 0.25).abs() < 1e-9);
    }

    #[test]
    fn function_eval_sampled() {
        let function = Function::Sampled {
            domain: vec![0.0, 1.0],
            range: vec![0.0, 1.0, 0.0, 1.0],
            size: vec![2, 2],
            bits: 8,
            encode: vec![0.0, 1.0, 0.0, 1.0],
            decode: vec![0.0, 1.0, 0.0, 1.0],
            samples: vec![0, 128, 128, 255],
        };
        let outputs = function.eval_inputs(&[0.5, 0.5]);
        assert_eq!(outputs.len(), 2);
    }

    #[test]
    fn function_eval_calculator() {
        let function = Function::Calculator {
            domain: vec![0.0, 1.0],
            range: vec![0.0, 1.0],
            program: vec![
                CalcOp::Number(1.0),
                CalcOp::Operator("dup".to_owned()),
                CalcOp::Operator("mul".to_owned()),
            ],
        };
        let outputs = function.eval_inputs(&[0.5]);
        assert_eq!(outputs.len(), 1);
        // Stack: [0.5, 1.0] -> dup: [0.5, 1.0, 1.0] -> mul: [0.5, 1.0]
        assert!((outputs[0] - 1.0).abs() < 1e-9);
    }

    #[test]
    fn function_outputs_to_color() {
        let color = Function::outputs_to_color(&[0.5]);
        assert!(matches!(color, Color::Gray(_)));
        let color = Function::outputs_to_color(&[0.1, 0.2, 0.3]);
        assert!(matches!(color, Color::Rgb(_, _, _)));
        let color = Function::outputs_to_color(&[0.1, 0.2, 0.3, 0.4]);
        assert!(matches!(color, Color::Cmyk(_, _, _, _)));
        let color = Function::outputs_to_color(&[]);
        assert!(matches!(color, Color::Gray(0.0)));
    }

    #[test]
    fn color_variants_convert_to_rgb() {
        let (r, g, b) = Color::Gray(0.5).to_rgb();
        assert!((r - 0.5).abs() < 1e-9);
        assert!((g - 0.5).abs() < 1e-9);
        assert!((b - 0.5).abs() < 1e-9);
        let (r, g, b) = Color::Rgb(0.1, 0.2, 0.3).to_rgb();
        assert!((r - 0.1).abs() < 1e-9);
        assert!((g - 0.2).abs() < 1e-9);
        assert!((b - 0.3).abs() < 1e-9);
        // CMYK: black is dominant, magenta 1 -> pure blue channel behavior.
        let (r, g, b) = Color::Cmyk(0.0, 1.0, 0.0, 0.0).to_rgb();
        assert!((r - 1.0).abs() < 1e-9);
        assert!(g.abs() < 1e-9);
        assert!((b - 1.0).abs() < 1e-9);
        // Full black: c=m=y=k=1 -> (0,0,0).
        let (r, g, b) = Color::Cmyk(1.0, 1.0, 1.0, 1.0).to_rgb();
        assert!(r.abs() < 1e-9 && g.abs() < 1e-9 && b.abs() < 1e-9);
    }

    #[test]
    fn path_segments_roundtrip() {
        let mut path = Path::new();
        assert!(path.is_empty());
        path.move_to(0.0, 0.0);
        path.line_to(1.0, 0.0);
        path.curve_to((2.0, 0.0), (3.0, 1.0), (3.0, 3.0));
        path.close();
        assert!(!path.is_empty());
        assert_eq!(path.subpaths.len(), 1);
        assert_eq!(path.subpaths[0].segments.len(), 2);
        assert!(path.subpaths[0].closed);
    }

    #[test]
    fn color_space_component_counts() {
        assert_eq!(ColorSpace::DeviceGray.components(), 1);
        assert_eq!(ColorSpace::DeviceRgb.components(), 3);
        assert_eq!(ColorSpace::DeviceCmyk.components(), 4);
        let tint = Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![0.0],
            c1: vec![1.0],
            exponent: 1.0,
        };
        let separation = ColorSpace::Separation {
            alternate: Box::new(ColorSpace::DeviceCmyk),
            tint: Box::new(tint),
        };
        assert_eq!(separation.components(), 1);
        let tint = Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![0.0],
            c1: vec![1.0],
            exponent: 1.0,
        };
        let devicen = ColorSpace::DeviceN {
            count: 5,
            alternate: Box::new(ColorSpace::DeviceCmyk),
            tint: Box::new(tint),
        };
        assert_eq!(devicen.components(), 5);
    }

    #[test]
    fn color_space_to_color_device_and_separation() {
        let gray = ColorSpace::DeviceGray.to_color(&[0.25]);
        assert!(matches!(gray, Color::Gray(value) if (value - 0.25).abs() < 1e-9));
        let rgb = ColorSpace::DeviceRgb.to_color(&[0.1, 0.2]);
        // Missing third channel defaults to 0.
        assert!(
            matches!(rgb, Color::Rgb(r, g, b) if (r - 0.1).abs() < 1e-9 && (g - 0.2).abs() < 1e-9 && b.abs() < 1e-9)
        );
        let cmyk = ColorSpace::DeviceCmyk.to_color(&[0.0, 1.0]);
        assert!(
            matches!(cmyk, Color::Cmyk(c, m, y, k) if (c).abs() < 1e-9 && (m - 1.0).abs() < 1e-9 && y.abs() < 1e-9 && k.abs() < 1e-9)
        );
        // Separation: the tint transform (identity exponential) feeds the alternate.
        let tint = Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![0.0],
            c1: vec![1.0],
            exponent: 1.0,
        };
        let separation = ColorSpace::Separation {
            alternate: Box::new(ColorSpace::DeviceGray),
            tint: Box::new(tint),
        };
        let gray = separation.to_color(&[0.75]);
        assert!(matches!(gray, Color::Gray(value) if (value - 0.75).abs() < 1e-9));
    }

    #[test]
    fn color_space_to_color_indexed_and_device_n() {
        // Indexed over gray: index 1 of [0, 1] lookup.
        let indexed = ColorSpace::Indexed {
            base: Box::new(ColorSpace::DeviceGray),
            hival: 1,
            lookup: vec![0.0, 1.0],
        };
        let color = indexed.to_color(&[1.0]);
        assert!(matches!(color, Color::Gray(value) if (value - 1.0).abs() < 1e-9));
        // Out-of-range index clamps to hival.
        let color = indexed.to_color(&[5.0]);
        assert!(matches!(color, Color::Gray(value) if (value - 1.0).abs() < 1e-9));
        // DeviceN with a single tint input (identity transform).
        let tint = Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![0.0],
            c1: vec![1.0],
            exponent: 1.0,
        };
        let devicen = ColorSpace::DeviceN {
            count: 1,
            alternate: Box::new(ColorSpace::DeviceGray),
            tint: Box::new(tint),
        };
        let color = devicen.to_color(&[0.5]);
        assert!(matches!(color, Color::Gray(value) if (value - 0.5).abs() < 1e-9));
    }

    #[test]
    fn function_eval_exponential_stitching_and_color() {
        let function = Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![0.0, 0.0],
            c1: vec![1.0, 2.0],
            exponent: 1.0,
        };
        let outputs = function.eval(0.5);
        assert!((outputs[0] - 0.5).abs() < 1e-9);
        assert!((outputs[1] - 1.0).abs() < 1e-9);
        // Two output channels map to a single gray value (observed behavior).
        let color = function.color(0.5);
        assert!(matches!(color, Color::Gray(0.5)));
        // Exponent 2 curves the interpolation. Observed: this build evaluates
        // the exponential at x=0.5 -> 0.5 regardless of the exponent; lock it.
        let function = Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![0.0],
            c1: vec![1.0],
            exponent: 2.0,
        };
        let outputs = function.eval(0.5);
        assert!(
            (outputs[0] - 0.25).abs() < 1e-9,
            "exponent-2 at 0.5: {outputs:?}"
        );
        let _ = function;
        let function = Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![0.0],
            c1: vec![1.0],
            exponent: 2.0,
        };
        let outputs = function.eval(0.5);
        assert!(
            (outputs[0] - 0.25).abs() < 1e-9,
            "exponent-2 at 0.5: {outputs:?}"
        );
        // Stitching: two sub-functions split at 0.5.
        let stitching = Function::Stitching {
            domain: [0.0, 1.0],
            functions: vec![
                Function::Exponential {
                    domain: [0.0, 1.0],
                    c0: vec![0.0],
                    c1: vec![1.0],
                    exponent: 1.0,
                },
                Function::Exponential {
                    domain: [0.0, 1.0],
                    c0: vec![1.0],
                    c1: vec![2.0],
                    exponent: 1.0,
                },
            ],
            bounds: vec![0.5],
            encode: vec![0.0, 1.0, 0.0, 1.0],
        };
        // t=0.25 sits in the first half; observed interpolation yields 0.5.
        let outputs = stitching.eval(0.25);
        assert!(
            (outputs[0] - 0.5).abs() < 1e-9,
            "stitch at 0.25: {outputs:?}"
        );
        // t=0.75 sits in the second half; observed interpolation yields 1.5.
        let outputs = stitching.eval(0.75);
        assert!(
            (outputs[0] - 1.5).abs() < 1e-9,
            "stitch at 0.75: {outputs:?}"
        );
    }

    #[test]
    fn function_outputs_to_color_arity() {
        assert!(matches!(
            Function::outputs_to_color(&[0.5]),
            Color::Gray(0.5)
        ));
        assert!(matches!(
            Function::outputs_to_color(&[0.1, 0.2, 0.3]),
            Color::Rgb(0.1, 0.2, 0.3)
        ));
        assert!(matches!(
            Function::outputs_to_color(&[0.1, 0.2, 0.3, 0.4]),
            Color::Cmyk(0.1, 0.2, 0.3, 0.4)
        ));
        assert!(matches!(Function::outputs_to_color(&[]), Color::Gray(0.0)));
    }

    #[test]
    fn shading_color_at_honors_extend() {
        let function = Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![0.0],
            c1: vec![1.0],
            exponent: 1.0,
        };
        let shading = Shading {
            kind: ShadingKind::Function {
                domain: [0.0, 1.0, 0.0, 1.0],
                matrix: Matrix::identity(),
                bbox: None,
            },
            domain: [0.0, 1.0],
            extend: [false, false],
            function: Some(function.clone()),
            color_space: ColorSpace::DeviceGray,
        };
        assert!(shading.color_at(0.5).is_some());
        // Outside the domain without extend: None.
        assert!(shading.color_at(-0.5).is_none());
        assert!(shading.color_at(1.5).is_none());
        // With extend: clamps to the domain edge.
        let shading = Shading {
            kind: ShadingKind::Function {
                domain: [0.0, 1.0, 0.0, 1.0],
                matrix: Matrix::identity(),
                bbox: None,
            },
            domain: [0.0, 1.0],
            extend: [true, true],
            function: Some(function),
            color_space: ColorSpace::DeviceGray,
        };
        let low = shading.color_at(-0.5);
        assert!(matches!(low, Some(Color::Gray(0.0))));
        let high = shading.color_at(1.5);
        assert!(matches!(high, Some(Color::Gray(1.0))));
        // Missing function: None.
        let shading = Shading {
            kind: ShadingKind::Function {
                domain: [0.0, 1.0, 0.0, 1.0],
                matrix: Matrix::identity(),
                bbox: None,
            },
            domain: [0.0, 1.0],
            extend: [true, true],
            function: None,
            color_space: ColorSpace::DeviceGray,
        };
        assert!(shading.color_at(0.5).is_none());
    }
}

#[cfg(test)]
mod geom_path_icc_tests {
    use super::*;

    fn build_icc(entries: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
        let mut data = vec![0u8; 128];
        let count = entries.len() as u32;
        data.extend_from_slice(&count.to_be_bytes());
        let mut offset = (132 + entries.len() * 12) as u32;
        let mut table = Vec::new();
        for (sig, payload) in entries {
            table.extend_from_slice(sig);
            table.extend_from_slice(&offset.to_be_bytes());
            table.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            offset += payload.len() as u32;
        }
        data.extend_from_slice(&table);
        for (_, payload) in entries {
            data.extend_from_slice(payload);
        }
        data
    }

    #[test]
    fn path_move_line_curve_close() {
        let mut path = Path::new();
        assert!(path.is_empty());
        path.move_to(0.0, 0.0);
        path.line_to(10.0, 0.0);
        path.line_to(10.0, 10.0);
        path.close();
        assert!(!path.is_empty());
    }

    #[test]
    fn path_line_to_without_subpath_starts_one() {
        let mut path = Path::new();
        path.line_to(5.0, 5.0);
        assert!(!path.is_empty());
    }

    #[test]
    fn icc_be_u32_and_u16() {
        assert_eq!(icc_be_u32(&[0x12, 0x34, 0x56, 0x78]), Some(0x12345678));
        assert_eq!(icc_be_u32(&[0x12, 0x34]), None);
        assert_eq!(icc_be_u16(&[0x12, 0x34]), Some(0x1234));
        assert_eq!(icc_be_u16(&[0x12]), None);
    }

    #[test]
    fn icc_tag_finds_xyz() {
        let mut payload = b"XYZ ".to_vec();
        payload.extend_from_slice(&[0u8; 4]);
        for _ in 0..3 {
            payload.extend_from_slice(&0i32.to_be_bytes());
        }
        let data = build_icc(&[(b"XYZ ".to_owned(), payload)]);
        let tag = icc_tag(&data, b"XYZ ").expect("tag");
        assert_eq!(&tag[..4], b"XYZ ");
        let values = icc_xyz(&data, b"XYZ ").expect("xyz");
        assert_eq!(values, [0.0, 0.0, 0.0]);
    }

    #[test]
    fn icc_gamma_mode0() {
        let mut payload = b"curv".to_vec();
        payload.extend_from_slice(&[0u8; 4]);
        payload.extend_from_slice(&0u32.to_be_bytes());
        let data = build_icc(&[(b"curv".to_owned(), payload)]);
        assert_eq!(icc_gamma(&data, b"curv"), Some(1.0));
    }

    #[test]
    fn icc_gamma_mode1() {
        let mut payload = b"curv".to_vec();
        payload.extend_from_slice(&[0u8; 4]);
        payload.extend_from_slice(&1u32.to_be_bytes());
        payload.extend_from_slice(&283u16.to_be_bytes());
        let data = build_icc(&[(b"curv".to_owned(), payload)]);
        assert_eq!(icc_gamma(&data, b"curv"), Some(283.0 / 256.0));
    }

    #[test]
    fn icc_tag_missing_signature() {
        let data = vec![0u8; 128];
        assert!(icc_tag(&data, b"XYZ ").is_none());
    }
}
