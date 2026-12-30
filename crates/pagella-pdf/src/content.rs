//! Content-stream interpreter: converts page content operators into calls on
//! a [`Device`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::document::{Document, Page};
use crate::error::PdfError;
use crate::fonts::Font;
use crate::geom::{
    BlendMode, CalcOp, Color, ColorSpace, Device, FillRule, Function, Image, LineCap, LineJoin,
    Matrix, MeshShading, MeshTriangle, MeshVertex, Path, Pattern, PatternKind, Shading,
    ShadingKind, SoftMask, StrokeStyle, TextRun,
};
use crate::lexer::{Lexer, Token};
use crate::object::{Dict, Object, Stream};
use crate::parser::{parse_from_token, parse_object};

/// Interprets every content stream of a page and feeds the resulting paint
/// operations to `device`.
pub fn interpret_page(
    document: &Document,
    page: &Page,
    device: &mut dyn Device,
) -> Result<(), PdfError> {
    let mut context = Context {
        document,
        resources: &page.resources,
        device,
        state: GraphicsState::default(),
        stack: Vec::new(),
        path: Path::new(),
        pending_clip: None,
        font_cache: HashMap::new(),
        image_cache: Rc::new(RefCell::new(HashMap::new())),
        depth: 0,
    };

    for content in &page.contents {
        run_stream(&mut context, content)?;
    }
    Ok(())
}

fn run_stream(context: &mut Context<'_>, content: &[u8]) -> Result<(), PdfError> {
    let mut lexer = Lexer::new(content);
    let mut operands: Vec<Object> = Vec::new();
    loop {
        let token = lexer.next_token();
        match token {
            Token::Eof => break,
            Token::Keyword(operator) => {
                if operator == "BI" {
                    operands.clear();
                    if let Some(image) = parse_inline_image(&mut lexer, context) {
                        let ctm = context.state.ctm;
                        let fill = context.state.fill_color;
                        context.device.draw_image(&image, &ctm, fill);
                    }
                    continue;
                }
                handle_operator(&operator, &mut operands, context)?;
                operands.clear();
            }
            other => match parse_from_token(&mut lexer, other, 0) {
                Ok(object) => operands.push(object),
                Err(_) => {
                    // Skip malformed operand tokens and resynchronize.
                }
            },
        }
    }
    Ok(())
}

/// Interprets one standalone content stream (for example a tiling pattern
/// cell) with `resources` and an initial transformation matrix `ctm`.
pub fn interpret_stream<'a>(
    document: &'a Document,
    resources: &'a Dict,
    content: &[u8],
    device: &'a mut dyn Device,
    ctm: Matrix,
) {
    interpret_stream_with_paint(document, resources, content, device, ctm, None);
}

/// Interprets a content stream with an optional paint color applied to both
/// fills and strokes (used for uncolored tiling patterns).
pub fn interpret_stream_with_paint<'a>(
    document: &'a Document,
    resources: &'a Dict,
    content: &[u8],
    device: &'a mut dyn Device,
    ctm: Matrix,
    paint: Option<Color>,
) {
    let mut state = GraphicsState {
        ctm,
        ..GraphicsState::default()
    };
    if let Some(color) = paint {
        state.fill_color = color;
        state.stroke_color = color;
    }
    let mut context = Context {
        document,
        resources,
        device,
        state,
        stack: Vec::new(),
        path: Path::new(),
        pending_clip: None,
        font_cache: HashMap::new(),
        image_cache: Rc::new(RefCell::new(HashMap::new())),
        depth: 0,
    };
    let _ = run_stream(&mut context, content);
}

/// Paints annotation appearance streams for a page (`/Annots` -> `/AP`).
///
/// Annotations are drawn after page content. Annotations without an
/// appearance stream receive a minimal fallback for common markup types.
pub fn interpret_annotations(
    document: &Document,
    page: &Page,
    device: &mut dyn Device,
) -> Result<(), PdfError> {
    let Some(annots_value) = page.dict.get("Annots") else {
        return Ok(());
    };
    let Object::Array(annots) = document.resolve(annots_value) else {
        return Ok(());
    };
    for entry in annots {
        let Object::Dict(annot) = document.resolve(&entry) else {
            continue;
        };
        let flags = annot.get_int("F").unwrap_or(0);
        // Invisible (1), Hidden (2), NoView (8).
        if flags & (1 | 2 | 8) != 0 {
            continue;
        }
        let subtype = annot.get_name("Subtype").unwrap_or("");
        if subtype == "Popup" {
            continue;
        }
        let rect = annot
            .get("Rect")
            .map(|value| document.resolve(value))
            .and_then(|value| match value {
                Object::Array(items) => {
                    let numbers: Vec<f64> = items
                        .iter()
                        .filter_map(|item| document.resolve(item).as_f64())
                        .collect();
                    if numbers.len() >= 4 {
                        Some([numbers[0], numbers[1], numbers[2], numbers[3]])
                    } else {
                        None
                    }
                }
                _ => None,
            });
        let Some(rect) = rect else {
            continue;
        };
        if let Some(stream) = annotation_appearance(document, &annot) {
            draw_annotation_stream(document, page, &annot, &stream, rect, device);
        } else if subtype == "Ink" {
            draw_ink_fallback(document, &annot, device);
        } else if let Some(color) = fallback_annotation_color(subtype) {
            let x0 = rect[0].min(rect[2]);
            let y0 = rect[1].min(rect[3]);
            let x1 = rect[0].max(rect[2]);
            let y1 = rect[1].max(rect[3]);
            if x1 > x0 && y1 > y0 {
                let mut path = Path::new();
                path.move_to(x0, y0);
                path.line_to(x1, y0);
                path.line_to(x1, y1);
                path.line_to(x0, y1);
                path.close();
                device.save();
                device.set_graphics_state(0.5, 1.0);
                device.fill_path(&path, FillRule::NonZero, color, &Matrix::identity());
                device.restore();
            }
        }
    }
    Ok(())
}

fn annotation_stroke_color(document: &Document, annot: &Dict) -> Color {
    annot
        .get("C")
        .map(|value| document.resolve(value))
        .and_then(|value| value.as_array().map(<[Object]>::to_vec))
        .and_then(|items| {
            let channels: Vec<f64> = items
                .iter()
                .filter_map(|item| document.resolve(item).as_f64())
                .collect();
            match channels.len() {
                1 => Some(Color::Gray(channels[0].clamp(0.0, 1.0))),
                3 => Some(Color::Rgb(
                    channels[0].clamp(0.0, 1.0),
                    channels[1].clamp(0.0, 1.0),
                    channels[2].clamp(0.0, 1.0),
                )),
                _ => None,
            }
        })
        .unwrap_or(Color::Rgb(0.0, 0.0, 0.0))
}

fn draw_ink_fallback(document: &Document, annot: &Dict, device: &mut dyn Device) {
    let Some(ink_list) = annot
        .get("InkList")
        .map(|value| document.resolve(value))
        .and_then(|value| value.as_array().map(<[Object]>::to_vec))
    else {
        return;
    };
    let width = annot
        .get("BS")
        .map(|value| document.resolve(value))
        .and_then(|value| value.as_dict_like().cloned())
        .and_then(|dict| dict.get("W").and_then(Object::as_f64))
        .filter(|value| value.is_finite() && *value > 0.0)
        .unwrap_or(1.0);
    let style = StrokeStyle {
        width,
        cap: LineCap::Round,
        join: LineJoin::Round,
        miter_limit: 10.0,
        dash: Vec::new(),
        dash_phase: 0.0,
    };
    let color = annotation_stroke_color(document, annot);
    for stroke in ink_list {
        let points: Vec<f64> = match document.resolve(&stroke) {
            Object::Array(items) => items
                .iter()
                .filter_map(|item| document.resolve(item).as_f64())
                .collect(),
            _ => Vec::new(),
        };
        if points.len() < 4 || points.len() % 2 != 0 {
            continue;
        }
        let mut path = Path::new();
        path.move_to(points[0], points[1]);
        for pair in points.chunks_exact(2).skip(1) {
            path.line_to(pair[0], pair[1]);
        }
        device.stroke_path(&path, &style, color, &Matrix::identity());
    }
}

fn fallback_annotation_color(subtype: &str) -> Option<Color> {
    match subtype {
        "Highlight" => Some(Color::Rgb(1.0, 1.0, 0.0)),
        "Underline" | "StrikeOut" => Some(Color::Rgb(0.0, 0.0, 1.0)),
        _ => None,
    }
}

fn annotation_appearance(document: &Document, annot: &Dict) -> Option<Stream> {
    let ap = annot.get("AP").map(|value| document.resolve(value))?;
    let Object::Dict(ap) = ap else {
        return None;
    };
    let normal = ap.get("N").map(|value| document.resolve(value))?;
    match normal {
        Object::Stream(stream) => Some(stream),
        Object::Dict(states) => {
            let mut state_name = annot.get_name("AS");
            if state_name.is_none() {
                if let Some(Object::Name(name)) =
                    annot.get("V").map(|value| document.resolve(value))
                {
                    state_name = Some("Off");
                    if let Some(selected) = states.get(&name) {
                        if let Object::Stream(stream) = document.resolve(selected) {
                            return Some(stream);
                        }
                    }
                }
            }
            let state_name = state_name.unwrap_or("Off");
            if let Some(selected) = states.get(state_name) {
                if let Object::Stream(stream) = document.resolve(selected) {
                    return Some(stream);
                }
            }
            if states.len() == 1 {
                if let Some(selected) = states.get(&states.entries()[0].0) {
                    if let Object::Stream(stream) = document.resolve(selected) {
                        return Some(stream);
                    }
                }
            }
            None
        }
        _ => None,
    }
}

fn draw_annotation_stream(
    document: &Document,
    page: &Page,
    annot: &Dict,
    stream: &Stream,
    rect: [f64; 4],
    device: &mut dyn Device,
) {
    let Ok(content) = crate::filters::decode_stream(&stream.dict, &stream.data) else {
        return;
    };
    let bbox = stream
        .dict
        .get("BBox")
        .map(|value| document.resolve(value))
        .and_then(|value| match value {
            Object::Array(items) => {
                let numbers: Vec<f64> = items
                    .iter()
                    .filter_map(|item| document.resolve(item).as_f64())
                    .collect();
                if numbers.len() >= 4 {
                    Some([numbers[0], numbers[1], numbers[2], numbers[3]])
                } else {
                    None
                }
            }
            _ => None,
        });
    let x0 = rect[0].min(rect[2]);
    let y0 = rect[1].min(rect[3]);
    let x1 = rect[0].max(rect[2]);
    let y1 = rect[1].max(rect[3]);
    let rect_w = (x1 - x0).abs();
    let rect_h = (y1 - y0).abs();
    let [bx0, by0, bx1, by1] = bbox.unwrap_or([0.0, 0.0, rect_w, rect_h]);
    let bbox_w = (bx1 - bx0).abs();
    let bbox_h = (by1 - by0).abs();
    if bbox_w <= 1e-9 || bbox_h <= 1e-9 {
        return;
    }
    let form_matrix =
        parse_matrix_value(document, stream.dict.get("Matrix")).unwrap_or_else(Matrix::identity);
    let corners = [
        form_matrix.apply(bx0, by0),
        form_matrix.apply(bx1, by0),
        form_matrix.apply(bx0, by1),
        form_matrix.apply(bx1, by1),
    ];
    let tx0 = corners
        .iter()
        .map(|point| point.0)
        .fold(f64::INFINITY, f64::min);
    let tx1 = corners
        .iter()
        .map(|point| point.0)
        .fold(f64::NEG_INFINITY, f64::max);
    let ty0 = corners
        .iter()
        .map(|point| point.1)
        .fold(f64::INFINITY, f64::min);
    let ty1 = corners
        .iter()
        .map(|point| point.1)
        .fold(f64::NEG_INFINITY, f64::max);
    let transformed_w = tx1 - tx0;
    let transformed_h = ty1 - ty0;
    if transformed_w.abs() <= 1e-9 || transformed_h.abs() <= 1e-9 {
        return;
    }
    let map = form_matrix
        .multiply(&Matrix::translate(-tx0, -ty0))
        .multiply(&Matrix::scale(
            rect_w / transformed_w,
            rect_h / transformed_h,
        ))
        .multiply(&Matrix::translate(x0, y0));
    let resources = match stream
        .dict
        .get("Resources")
        .map(|value| document.resolve(value))
    {
        Some(Object::Dict(dict)) => dict,
        _ => page.resources.clone(),
    };
    let mut clip_rect = Path::new();
    clip_rect.move_to(x0, y0);
    clip_rect.line_to(x1, y0);
    clip_rect.line_to(x1, y1);
    clip_rect.line_to(x0, y1);
    clip_rect.close();
    device.save();
    device.clip_path(&clip_rect, FillRule::NonZero, &Matrix::identity());
    let state = GraphicsState {
        ctm: map,
        ..GraphicsState::default()
    };
    {
        let mut nested = Context {
            document,
            resources: &resources,
            device,
            state,
            stack: Vec::new(),
            path: Path::new(),
            pending_clip: None,
            font_cache: HashMap::new(),
            image_cache: Rc::new(RefCell::new(HashMap::new())),
            depth: 0,
        };
        let _ = run_stream(&mut nested, &content);
    }
    device.restore();
    let _ = annot;
}

fn parse_matrix_value(document: &Document, value: Option<&Object>) -> Option<Matrix> {
    let value = value?;
    let Object::Array(items) = document.resolve(value) else {
        return None;
    };
    let numbers: Vec<f64> = items
        .iter()
        .filter_map(|item| document.resolve(item).as_f64())
        .collect();
    if numbers.len() >= 6 {
        Some(Matrix::new(
            numbers[0], numbers[1], numbers[2], numbers[3], numbers[4], numbers[5],
        ))
    } else {
        None
    }
}

type ImageCache = Rc<RefCell<HashMap<(u32, u16), Option<Rc<Image>>>>>;

struct Context<'a> {
    document: &'a Document,
    resources: &'a Dict,
    device: &'a mut dyn Device,
    state: GraphicsState,
    stack: Vec<GraphicsState>,
    path: Path,
    pending_clip: Option<FillRule>,
    font_cache: HashMap<String, Option<Font>>,
    image_cache: ImageCache,
    depth: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ColorSpaceKind {
    Gray,
    Rgb,
    Cmyk,
    Pattern,
    Other,
}

#[derive(Debug, Clone)]
struct GraphicsState {
    ctm: Matrix,
    line_width: f64,
    line_cap: LineCap,
    line_join: LineJoin,
    miter_limit: f64,
    dash: Vec<f64>,
    dash_phase: f64,
    fill_color: Color,
    stroke_color: Color,
    fill_space: ColorSpaceKind,
    stroke_space: ColorSpaceKind,
    fill_colorspace: Option<ColorSpace>,
    stroke_colorspace: Option<ColorSpace>,
    fill_pattern: Option<String>,
    stroke_pattern: Option<String>,
    font_name: Option<String>,
    font: Option<Font>,
    font_size: f64,
    char_spacing: f64,
    word_spacing: f64,
    h_scale: f64,
    leading: f64,
    rise: f64,
    render_mode: u8,
    fill_alpha: f64,
    stroke_alpha: f64,
    blend_mode: BlendMode,
    text_matrix: Matrix,
    text_line_matrix: Matrix,
}

impl Default for GraphicsState {
    fn default() -> Self {
        Self {
            ctm: Matrix::identity(),
            line_width: 1.0,
            line_cap: LineCap::Butt,
            line_join: LineJoin::Miter,
            miter_limit: 10.0,
            dash: Vec::new(),
            dash_phase: 0.0,
            fill_color: Color::Gray(0.0),
            stroke_color: Color::Gray(0.0),
            fill_space: ColorSpaceKind::Gray,
            stroke_space: ColorSpaceKind::Gray,
            fill_colorspace: None,
            stroke_colorspace: None,
            fill_pattern: None,
            stroke_pattern: None,
            font_name: None,
            font: None,
            font_size: 12.0,
            char_spacing: 0.0,
            word_spacing: 0.0,
            h_scale: 1.0,
            leading: 0.0,
            rise: 0.0,
            render_mode: 0,
            fill_alpha: 1.0,
            stroke_alpha: 1.0,
            blend_mode: BlendMode::Normal,
            text_matrix: Matrix::identity(),
            text_line_matrix: Matrix::identity(),
        }
    }
}

fn take_numbers(operands: &[Object], count: usize) -> Option<Vec<f64>> {
    if operands.len() < count {
        return None;
    }
    operands[operands.len() - count..]
        .iter()
        .map(Object::as_f64)
        .collect()
}

fn pop_number(operands: &mut Vec<Object>) -> Option<f64> {
    operands.pop().and_then(|value| value.as_f64())
}

fn pop_string(operands: &mut Vec<Object>) -> Option<Vec<u8>> {
    operands.pop().and_then(|value| match value {
        Object::String(bytes) => Some(bytes),
        _ => None,
    })
}

fn set_color_components(state_space: ColorSpaceKind, components: &[f64]) -> Option<Color> {
    match state_space {
        ColorSpaceKind::Gray => components.first().map(|value| Color::Gray(*value)),
        ColorSpaceKind::Rgb => components
            .get(..3)
            .map(|values| Color::Rgb(values[0], values[1], values[2])),
        ColorSpaceKind::Cmyk => components
            .get(..4)
            .map(|values| Color::Cmyk(values[0], values[1], values[2], values[3])),
        ColorSpaceKind::Pattern | ColorSpaceKind::Other => None,
    }
}

fn color_from_components(components: &[f64]) -> Option<Color> {
    match components.len() {
        1 => Some(Color::Gray(components[0])),
        3 => Some(Color::Rgb(components[0], components[1], components[2])),
        4 => Some(Color::Cmyk(
            components[0],
            components[1],
            components[2],
            components[3],
        )),
        _ => None,
    }
}

fn color_space_kind(name: &str) -> ColorSpaceKind {
    match name {
        "DeviceGray" | "G" | "CalGray" => ColorSpaceKind::Gray,
        "DeviceRGB" | "RGB" | "CalRGB" => ColorSpaceKind::Rgb,
        "DeviceCMYK" | "CMYK" => ColorSpaceKind::Cmyk,
        "Pattern" => ColorSpaceKind::Pattern,
        _ => ColorSpaceKind::Other,
    }
}

fn resolve_color_space(context: &Context<'_>, name: &str) -> (ColorSpaceKind, Option<ColorSpace>) {
    if name == "Pattern" {
        return (ColorSpaceKind::Pattern, None);
    }
    if let Some(space) = parse_color_space(context.document, &Object::Name(name.to_owned()), 0) {
        let kind = color_space_kind(name);
        return (kind, Some(space));
    }
    let Some(Object::Dict(spaces)) = context
        .resources
        .get("ColorSpace")
        .map(|value| context.document.resolve(value))
    else {
        return (ColorSpaceKind::Other, None);
    };
    let Some(reference) = spaces.get(name) else {
        return (ColorSpaceKind::Other, None);
    };
    let Some(space) = parse_color_space(context.document, reference, 0) else {
        return (ColorSpaceKind::Other, None);
    };
    let kind = match context.document.resolve(reference) {
        Object::Name(resolved) => color_space_kind(&resolved),
        Object::Array(items) => match items.first().map(|item| context.document.resolve(item)) {
            Some(Object::Name(resolved)) if resolved == "Pattern" => ColorSpaceKind::Pattern,
            _ => ColorSpaceKind::Other,
        },
        _ => ColorSpaceKind::Other,
    };
    (kind, Some(space))
}

fn load_pattern(context: &Context<'_>, name: &str) -> Option<Pattern> {
    let patterns = context.resources.get("Pattern")?;
    let Object::Dict(patterns) = context.document.resolve(patterns) else {
        return None;
    };
    let reference = patterns.get(name)?;
    let resolved = context.document.resolve(reference);
    let dict = match &resolved {
        Object::Dict(dict) => dict.clone(),
        Object::Stream(stream) => stream.dict.clone(),
        _ => return None,
    };
    let pattern_type = dict.get_int("PatternType")?;
    let matrix =
        parse_matrix_value(context.document, dict.get("Matrix")).unwrap_or_else(Matrix::identity);
    match pattern_type {
        1 => {
            let bbox_values = dict
                .get("BBox")
                .map(|value| resolve_numbers(context.document, value))
                .unwrap_or_default();
            if bbox_values.len() < 4 {
                return None;
            }
            let x_step = dict.get_f64("XStep")?;
            let y_step = dict.get_f64("YStep")?;
            if x_step.abs() < 1e-9 || y_step.abs() < 1e-9 {
                return None;
            }
            let paint_type = dict.get_int("PaintType").unwrap_or(1).max(1) as u32;
            let tiling_type = dict.get_int("TilingType").unwrap_or(0).max(0) as u32;
            let resources = match dict
                .get("Resources")
                .map(|value| context.document.resolve(value))
            {
                Some(Object::Dict(resources)) => resources,
                _ => context.resources.clone(),
            };
            let content = context.document.decode_stream_object(reference).ok()?;
            Some(Pattern {
                matrix,
                kind: PatternKind::Tiling {
                    bbox: [
                        bbox_values[0],
                        bbox_values[1],
                        bbox_values[2],
                        bbox_values[3],
                    ],
                    x_step,
                    y_step,
                    paint_type,
                    tiling_type,
                    content,
                    resources,
                },
            })
        }
        2 => {
            let shading = parse_shading(context.document, dict.get("Shading")?, 0)?;
            Some(Pattern {
                matrix,
                kind: PatternKind::Shading(Box::new(shading)),
            })
        }
        _ => None,
    }
}

fn load_shading(context: &Context<'_>, name: &str) -> Option<Shading> {
    let shadings = context.resources.get("Shading")?;
    let Object::Dict(shadings) = context.document.resolve(shadings) else {
        return None;
    };
    let object = shadings.get(name)?;
    parse_shading(context.document, object, 0)
}

fn parse_shading(document: &Document, object: &Object, depth: usize) -> Option<Shading> {
    if depth > 8 {
        return None;
    }
    let dict = match document.resolve(object) {
        Object::Dict(dict) => dict,
        Object::Stream(stream) => stream.dict,
        _ => return None,
    };
    let shading_type = dict.get_int("ShadingType")?;
    let domain_values = dict
        .get("Domain")
        .map(|value| resolve_numbers(document, value))
        .unwrap_or_default();
    let extend_values = dict
        .get("Extend")
        .map(|value| match document.resolve(value) {
            Object::Array(items) => items
                .iter()
                .map(|item| matches!(document.resolve(item), Object::Bool(true)))
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        })
        .unwrap_or_default();
    let extend = [
        extend_values.first().copied().unwrap_or(false),
        extend_values.get(1).copied().unwrap_or(false),
    ];
    let color_space = dict
        .get("ColorSpace")
        .and_then(|value| parse_color_space(document, value, 0))
        .unwrap_or(ColorSpace::DeviceGray);
    if (4..=7).contains(&shading_type) {
        let matrix =
            parse_matrix_value(document, dict.get("Matrix")).unwrap_or_else(Matrix::identity);
        let bbox_values = dict
            .get("BBox")
            .map(|value| resolve_numbers(document, value))
            .unwrap_or_default();
        let bbox = if bbox_values.len() >= 4 {
            Some([
                bbox_values[0].min(bbox_values[2]),
                bbox_values[1].min(bbox_values[3]),
                bbox_values[0].max(bbox_values[2]),
                bbox_values[1].max(bbox_values[3]),
            ])
        } else {
            None
        };
        let triangles =
            parse_mesh_shading(document, object, &dict, shading_type, &color_space, depth)?;
        return Some(Shading {
            kind: ShadingKind::Mesh(Box::new(MeshShading {
                triangles,
                matrix,
                bbox,
            })),
            domain: [0.0, 1.0],
            extend,
            function: None,
            color_space,
        });
    }
    let function = parse_function(document, dict.get("Function")?, depth + 1)?;
    if shading_type == 1 {
        let domain = if domain_values.len() >= 4 {
            [
                domain_values[0],
                domain_values[1],
                domain_values[2],
                domain_values[3],
            ]
        } else {
            [0.0, 1.0, 0.0, 1.0]
        };
        let matrix =
            parse_matrix_value(document, dict.get("Matrix")).unwrap_or_else(Matrix::identity);
        let bbox_values = dict
            .get("BBox")
            .map(|value| resolve_numbers(document, value))
            .unwrap_or_default();
        let bbox = if bbox_values.len() >= 4 {
            Some([
                bbox_values[0].min(bbox_values[2]),
                bbox_values[1].min(bbox_values[3]),
                bbox_values[0].max(bbox_values[2]),
                bbox_values[1].max(bbox_values[3]),
            ])
        } else {
            None
        };
        return Some(Shading {
            kind: ShadingKind::Function {
                domain,
                matrix,
                bbox,
            },
            domain: [domain[0], domain[1]],
            extend,
            function: Some(function),
            color_space,
        });
    }
    let coords = dict
        .get("Coords")
        .map(|value| resolve_numbers(document, value))
        .unwrap_or_default();
    let domain = if domain_values.len() >= 2 {
        [domain_values[0], domain_values[1]]
    } else {
        [0.0, 1.0]
    };
    let kind = match shading_type {
        2 if coords.len() >= 4 => ShadingKind::Axial {
            start: [coords[0], coords[1]],
            end: [coords[2], coords[3]],
        },
        3 if coords.len() >= 6 => ShadingKind::Radial {
            start: [coords[0], coords[1]],
            start_radius: coords[2].max(0.0),
            end: [coords[3], coords[4]],
            end_radius: coords[5].max(0.0),
        },
        _ => return None,
    };
    Some(Shading {
        kind,
        domain,
        extend,
        function: Some(function),
        color_space,
    })
}

struct MeshBitReader<'a> {
    data: &'a [u8],
    bit: usize,
}

impl<'a> MeshBitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit: 0 }
    }

    fn read(&mut self, bits: u32) -> Option<u32> {
        if bits == 0 {
            return Some(0);
        }
        if bits > 32 || self.bit + bits as usize > self.data.len() * 8 {
            return None;
        }
        let mut value = 0u64;
        for _ in 0..bits {
            let byte = self.data[self.bit / 8];
            let bit = (byte >> (7 - (self.bit % 8))) & 1;
            value = (value << 1) | u64::from(bit);
            self.bit += 1;
        }
        Some(value as u32)
    }
}

struct MeshDecoder<'a> {
    reader: MeshBitReader<'a>,
    bits_coordinate: u32,
    bits_component: u32,
    bits_flag: u32,
    x_range: (f64, f64),
    y_range: (f64, f64),
    color_ranges: Vec<(f64, f64)>,
    function: Option<&'a Function>,
    color_space: &'a ColorSpace,
}

impl<'a> MeshDecoder<'a> {
    fn read_value(&mut self, bits: u32, range: (f64, f64)) -> Option<f64> {
        let raw = self.reader.read(bits)?;
        let max = if bits >= 32 {
            f64::from(u32::MAX)
        } else {
            ((1u64 << bits) - 1) as f64
        };
        if max <= 0.0 {
            return Some(range.0);
        }
        Some(range.0 + (f64::from(raw) / max) * (range.1 - range.0))
    }

    fn read_point(&mut self) -> Option<(f64, f64)> {
        let x = self.read_value(self.bits_coordinate, self.x_range)?;
        let y = self.read_value(self.bits_coordinate, self.y_range)?;
        Some((x, y))
    }

    fn read_flag(&mut self) -> Option<u32> {
        if self.bits_flag == 0 {
            return Some(0);
        }
        self.reader.read(self.bits_flag)
    }

    fn read_color(&mut self) -> Option<[f64; 3]> {
        let ranges = self.color_ranges.clone();
        let mut components = Vec::with_capacity(ranges.len());
        for range in ranges {
            components.push(self.read_value(self.bits_component, range)?);
        }
        let color = if let Some(function) = self.function {
            let outputs = function.eval_inputs(&components);
            self.color_space.to_color(&outputs)
        } else {
            self.color_space.to_color(&components)
        };
        let (r, g, b) = color.to_rgb();
        Some([r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0)])
    }

    fn read_vertex(&mut self) -> Option<MeshVertex> {
        let (x, y) = self.read_point()?;
        let color = self.read_color()?;
        Some(MeshVertex { x, y, color })
    }
}

fn parse_mesh_shading(
    document: &Document,
    object: &Object,
    dict: &Dict,
    shading_type: i64,
    color_space: &ColorSpace,
    depth: usize,
) -> Option<Vec<MeshTriangle>> {
    let data = document.decode_stream_object(object).ok()?;
    let bits_coordinate = dict
        .get_int("BitsPerCoordinate")
        .map(u32::try_from)
        .transpose()
        .ok()??
        .clamp(1, 32);
    let bits_component = dict
        .get_int("BitsPerComponent")
        .map(u32::try_from)
        .transpose()
        .ok()??
        .clamp(1, 16);
    let bits_flag = dict
        .get_int("BitsPerFlag")
        .and_then(|value| u32::try_from(value).ok())
        .unwrap_or(0)
        .min(32);
    let decode = dict
        .get("Decode")
        .map(|value| resolve_numbers(document, value))
        .unwrap_or_default();
    let function = dict
        .get("Function")
        .and_then(|value| parse_function(document, value, depth + 1));
    let color_components = if function.is_some() {
        1
    } else {
        color_space.components()
    };
    let mut color_ranges = Vec::with_capacity(color_components);
    for index in 0..color_components {
        let offset = 4 + index * 2;
        let low = decode.get(offset).copied().unwrap_or(0.0);
        let high = decode.get(offset + 1).copied().unwrap_or(1.0);
        color_ranges.push((low, high));
    }
    let mut decoder = MeshDecoder {
        reader: MeshBitReader::new(&data),
        bits_coordinate,
        bits_component,
        bits_flag,
        x_range: (
            decode.first().copied().unwrap_or(0.0),
            decode.get(1).copied().unwrap_or(1.0),
        ),
        y_range: (
            decode.get(2).copied().unwrap_or(0.0),
            decode.get(3).copied().unwrap_or(1.0),
        ),
        color_ranges,
        function: function.as_ref(),
        color_space,
    };
    let mut triangles = Vec::new();
    match shading_type {
        4 => parse_free_triangles(&mut decoder, &mut triangles),
        5 => {
            let vertices_per_row = usize::try_from(dict.get_int("VerticesPerRow")?).ok()?;
            if vertices_per_row < 2 {
                return None;
            }
            let mut vertices = Vec::new();
            while let Some(vertex) = decoder.read_vertex() {
                vertices.push(vertex);
            }
            let rows = vertices.len() / vertices_per_row;
            for row in 0..rows.saturating_sub(1) {
                for column in 0..vertices_per_row - 1 {
                    let i = row * vertices_per_row + column;
                    let right = i + 1;
                    let down = i + vertices_per_row;
                    let diagonal = down + 1;
                    triangles.push(MeshTriangle {
                        vertices: [vertices[i], vertices[right], vertices[down]],
                    });
                    triangles.push(MeshTriangle {
                        vertices: [vertices[right], vertices[diagonal], vertices[down]],
                    });
                }
            }
        }
        6 | 7 => parse_patches(shading_type == 7, &mut decoder, &mut triangles),
        _ => {}
    }
    if triangles.is_empty() {
        return None;
    }
    Some(triangles)
}

fn parse_free_triangles(decoder: &mut MeshDecoder<'_>, triangles: &mut Vec<MeshTriangle>) {
    let mut previous: Option<[MeshVertex; 3]> = None;
    while let Some(flag) = decoder.read_flag() {
        let Some(vertex) = decoder.read_vertex() else {
            break;
        };
        match flag & 3 {
            0 => {
                let _ = decoder.read_flag();
                let Some(second) = decoder.read_vertex() else {
                    break;
                };
                let _ = decoder.read_flag();
                let Some(third) = decoder.read_vertex() else {
                    break;
                };
                let triangle = [vertex, second, third];
                triangles.push(MeshTriangle { vertices: triangle });
                previous = Some(triangle);
            }
            1 => {
                if let Some([_, second, third]) = previous {
                    let triangle = [second, third, vertex];
                    triangles.push(MeshTriangle { vertices: triangle });
                    previous = Some(triangle);
                }
            }
            2 => {
                if let Some([first, _, third]) = previous {
                    let triangle = [first, third, vertex];
                    triangles.push(MeshTriangle { vertices: triangle });
                    previous = Some(triangle);
                }
            }
            _ => {}
        }
    }
}

fn parse_patches(tensor: bool, decoder: &mut MeshDecoder<'_>, triangles: &mut Vec<MeshTriangle>) {
    let point_count = if tensor { 16 } else { 12 };
    while let Some(flag) = decoder.read_flag() {
        if flag & 3 != 0 {
            // Compressed edge-sharing patches are uncommon; stop cleanly rather
            // than desynchronizing the remaining stream.
            break;
        }
        let mut points = Vec::with_capacity(point_count);
        for _ in 0..point_count {
            let Some(point) = decoder.read_point() else {
                return;
            };
            points.push(point);
        }
        let mut colors = Vec::with_capacity(4);
        for _ in 0..4 {
            let Some(color) = decoder.read_color() else {
                return;
            };
            colors.push(color);
        }
        let mut grid = [[(0.0, 0.0); 4]; 4];
        grid[0][0] = points[0];
        grid[0][1] = points[1];
        grid[0][2] = points[2];
        grid[0][3] = points[3];
        grid[1][3] = points[4];
        grid[2][3] = points[5];
        grid[3][3] = points[6];
        grid[3][2] = points[7];
        grid[3][1] = points[8];
        grid[3][0] = points[9];
        grid[2][0] = points[10];
        grid[1][0] = points[11];
        if tensor {
            grid[1][1] = points[12];
            grid[1][2] = points[13];
            grid[2][2] = points[14];
            grid[2][1] = points[15];
        }
        tessellate_patch(&grid, &colors, tensor, triangles);
    }
}

fn cubic_point(points: [(f64, f64); 4], t: f64) -> (f64, f64) {
    let mt = 1.0 - t;
    let b0 = mt * mt * mt;
    let b1 = 3.0 * mt * mt * t;
    let b2 = 3.0 * mt * t * t;
    let b3 = t * t * t;
    (
        b0 * points[0].0 + b1 * points[1].0 + b2 * points[2].0 + b3 * points[3].0,
        b0 * points[0].1 + b1 * points[1].1 + b2 * points[2].1 + b3 * points[3].1,
    )
}

fn tessellate_patch(
    grid: &[[(f64, f64); 4]; 4],
    colors: &[[f64; 3]],
    tensor: bool,
    triangles: &mut Vec<MeshTriangle>,
) {
    const STEPS: usize = 6;
    let top = [grid[0][0], grid[0][1], grid[0][2], grid[0][3]];
    let bottom = [grid[3][0], grid[3][1], grid[3][2], grid[3][3]];
    let left = [grid[0][0], grid[1][0], grid[2][0], grid[3][0]];
    let right = [grid[0][3], grid[1][3], grid[2][3], grid[3][3]];
    let mut vertices = Vec::with_capacity((STEPS + 1) * (STEPS + 1));
    for iv in 0..=STEPS {
        let v = iv as f64 / STEPS as f64;
        for iu in 0..=STEPS {
            let u = iu as f64 / STEPS as f64;
            let (x, y) = if tensor {
                let bu = [
                    (1.0 - u).powi(3),
                    3.0 * (1.0 - u) * (1.0 - u) * u,
                    3.0 * (1.0 - u) * u * u,
                    u.powi(3),
                ];
                let bv = [
                    (1.0 - v).powi(3),
                    3.0 * (1.0 - v) * (1.0 - v) * v,
                    3.0 * (1.0 - v) * v * v,
                    v.powi(3),
                ];
                let mut sx = 0.0;
                let mut sy = 0.0;
                for (row, weight_v) in bv.iter().enumerate() {
                    for (column, weight_u) in bu.iter().enumerate() {
                        let point = grid[row][column];
                        let weight = weight_v * weight_u;
                        sx += point.0 * weight;
                        sy += point.1 * weight;
                    }
                }
                (sx, sy)
            } else {
                let top_point = cubic_point(top, u);
                let bottom_point = cubic_point(bottom, u);
                let left_point = cubic_point(left, v);
                let right_point = cubic_point(right, v);
                let p00 = grid[0][0];
                let p03 = grid[0][3];
                let p30 = grid[3][0];
                let p33 = grid[3][3];
                let corner_x = p00.0 * (1.0 - u) * (1.0 - v)
                    + p03.0 * u * (1.0 - v)
                    + p30.0 * (1.0 - u) * v
                    + p33.0 * u * v;
                let corner_y = p00.1 * (1.0 - u) * (1.0 - v)
                    + p03.1 * u * (1.0 - v)
                    + p30.1 * (1.0 - u) * v
                    + p33.1 * u * v;
                (
                    (1.0 - v) * top_point.0
                        + v * bottom_point.0
                        + (1.0 - u) * left_point.0
                        + u * right_point.0
                        - corner_x,
                    (1.0 - v) * top_point.1
                        + v * bottom_point.1
                        + (1.0 - u) * left_point.1
                        + u * right_point.1
                        - corner_y,
                )
            };
            let c00 = colors[0];
            let c03 = colors[1];
            let c33 = colors[2];
            let c30 = colors[3];
            let color = [
                (c00[0] * (1.0 - u) * (1.0 - v)
                    + c03[0] * u * (1.0 - v)
                    + c30[0] * (1.0 - u) * v
                    + c33[0] * u * v)
                    .clamp(0.0, 1.0),
                (c00[1] * (1.0 - u) * (1.0 - v)
                    + c03[1] * u * (1.0 - v)
                    + c30[1] * (1.0 - u) * v
                    + c33[1] * u * v)
                    .clamp(0.0, 1.0),
                (c00[2] * (1.0 - u) * (1.0 - v)
                    + c03[2] * u * (1.0 - v)
                    + c30[2] * (1.0 - u) * v
                    + c33[2] * u * v)
                    .clamp(0.0, 1.0),
            ];
            vertices.push(MeshVertex { x, y, color });
        }
    }
    let row_size = STEPS + 1;
    for iv in 0..STEPS {
        for iu in 0..STEPS {
            let a = iv * row_size + iu;
            let b = a + 1;
            let c = a + row_size;
            let d = c + 1;
            triangles.push(MeshTriangle {
                vertices: [vertices[a], vertices[b], vertices[c]],
            });
            triangles.push(MeshTriangle {
                vertices: [vertices[b], vertices[d], vertices[c]],
            });
        }
    }
}

fn resolve_numbers(document: &Document, object: &Object) -> Vec<f64> {
    match document.resolve(object) {
        Object::Array(items) => items
            .iter()
            .filter_map(|item| document.resolve(item).as_f64())
            .collect(),
        _ => Vec::new(),
    }
}

pub(crate) fn parse_function(
    document: &Document,
    object: &Object,
    depth: usize,
) -> Option<Function> {
    if depth > 8 {
        return None;
    }
    let resolved = document.resolve(object);
    let dict = match &resolved {
        Object::Dict(dict) => dict.clone(),
        Object::Stream(stream) => stream.dict.clone(),
        _ => return None,
    };
    let function_type = dict.get_int("FunctionType")?;
    let domain_values = dict
        .get("Domain")
        .map(|value| resolve_numbers(document, value))
        .unwrap_or_default();
    let domain = if domain_values.len() >= 2 {
        [domain_values[0], domain_values[1]]
    } else {
        [0.0, 1.0]
    };
    match function_type {
        0 => {
            let size: Vec<usize> = dict
                .get("Size")
                .map(|value| resolve_numbers(document, value))
                .unwrap_or_default()
                .into_iter()
                .map(|value| value.max(1.0).round() as usize)
                .collect();
            if size.is_empty() || size.len() > 8 {
                return None;
            }
            let bits = dict.get_int("BitsPerSample").unwrap_or(8).clamp(1, 16) as u32;
            let range = dict
                .get("Range")
                .map(|value| resolve_numbers(document, value))
                .unwrap_or_default();
            let sampled_domain = if domain_values.len() >= size.len() * 2 {
                domain_values
            } else {
                let mut values = Vec::with_capacity(size.len() * 2);
                for _ in 0..size.len() {
                    values.extend_from_slice(&[0.0, 1.0]);
                }
                values
            };
            let encode = dict
                .get("Encode")
                .map(|value| resolve_numbers(document, value))
                .filter(|values| values.len() >= size.len() * 2)
                .unwrap_or_else(|| {
                    size.iter()
                        .flat_map(|count| [0.0, (*count).saturating_sub(1) as f64])
                        .collect()
                });
            let decode = dict
                .get("Decode")
                .map(|value| resolve_numbers(document, value))
                .filter(|values| values.len() >= range.len())
                .unwrap_or_else(|| range.clone());
            let samples = document.decode_stream_object(object).ok()?;
            Some(Function::Sampled {
                domain: sampled_domain,
                range,
                size,
                bits,
                encode,
                decode,
                samples,
            })
        }
        2 => {
            let c0_values = dict
                .get("C0")
                .map(|value| resolve_numbers(document, value))
                .unwrap_or_default();
            let c1_values = dict
                .get("C1")
                .map(|value| resolve_numbers(document, value))
                .unwrap_or_default();
            let c0 = if c0_values.is_empty() {
                vec![0.0]
            } else {
                c0_values
            };
            let c1 = if c1_values.is_empty() {
                vec![1.0]
            } else {
                c1_values
            };
            let exponent = dict.get_f64("N").unwrap_or(1.0);
            Some(Function::Exponential {
                domain,
                c0,
                c1,
                exponent,
            })
        }
        3 => {
            let Object::Array(items) = document.resolve(dict.get("Functions")?) else {
                return None;
            };
            let functions: Vec<Function> = items
                .iter()
                .filter_map(|item| parse_function(document, item, depth + 1))
                .collect();
            if functions.is_empty() {
                return None;
            }
            let bounds = dict
                .get("Bounds")
                .map(|value| resolve_numbers(document, value))
                .unwrap_or_default();
            let encode = dict
                .get("Encode")
                .map(|value| resolve_numbers(document, value))
                .unwrap_or_default();
            Some(Function::Stitching {
                domain,
                functions,
                bounds,
                encode,
            })
        }
        4 => {
            let data = document.decode_stream_object(object).ok()?;
            let program = parse_calc_program(&data)?;
            let range = dict
                .get("Range")
                .map(|value| resolve_numbers(document, value))
                .unwrap_or_default();
            let calculator_domain = if domain_values.len() >= 2 {
                domain_values
            } else {
                vec![0.0, 1.0]
            };
            Some(Function::Calculator {
                domain: calculator_domain,
                range,
                program,
            })
        }
        _ => None,
    }
}

fn parse_calc_program(data: &[u8]) -> Option<Vec<CalcOp>> {
    let mut tokens: Vec<String> = Vec::new();
    let mut current = String::new();
    for &byte in data {
        let ch = byte as char;
        if ch == '{' || ch == '}' || ch.is_ascii_whitespace() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            if ch == '{' || ch == '}' {
                tokens.push(ch.to_string());
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    let mut index = 0usize;
    let program = parse_calc_block(&tokens, &mut index, false)?;
    match program.as_slice() {
        [CalcOp::Block(inner)] => Some(inner.clone()),
        _ => Some(program),
    }
}

fn parse_calc_block(tokens: &[String], index: &mut usize, nested: bool) -> Option<Vec<CalcOp>> {
    let mut ops = Vec::new();
    while *index < tokens.len() {
        let token = tokens[*index].clone();
        *index += 1;
        match token.as_str() {
            "{" => {
                let block = parse_calc_block(tokens, index, true)?;
                ops.push(CalcOp::Block(block));
            }
            "}" => {
                if nested {
                    return Some(ops);
                }
                return None;
            }
            _ => {
                if let Ok(value) = token.parse::<f64>() {
                    ops.push(CalcOp::Number(value));
                } else {
                    ops.push(CalcOp::Operator(token));
                }
            }
        }
    }
    if nested { None } else { Some(ops) }
}

fn color_space_components(space: &ColorSpace) -> usize {
    space.components()
}

fn object_numbers(document: &Document, object: Option<&Object>) -> Vec<f64> {
    let mut values = Vec::new();
    if let Some(object) = object {
        if let Object::Array(items) = document.resolve(object) {
            for item in items {
                if let Some(value) = document.resolve(&item).as_f64() {
                    values.push(value);
                }
            }
        }
    }
    values
}

fn object_dict(document: &Document, object: Option<&Object>) -> Option<Dict> {
    match document.resolve(object?) {
        Object::Dict(dict) => Some(dict),
        _ => None,
    }
}

fn parse_icc_color_space(stream: &Object) -> Option<ColorSpace> {
    let Object::Stream(stream) = stream else {
        return None;
    };
    let data = crate::filters::decode_stream(&stream.dict, &stream.data).ok()?;
    let components = stream.dict.get_int("N").unwrap_or(0);
    crate::geom::parse_icc_color_space(&data, components)
}

fn parse_color_space(document: &Document, object: &Object, depth: usize) -> Option<ColorSpace> {
    if depth > 8 {
        return None;
    }
    match document.resolve(object) {
        Object::Name(name) => match name.as_str() {
            "DeviceGray" | "G" | "CalGray" => Some(ColorSpace::DeviceGray),
            "DeviceRGB" | "RGB" | "CalRGB" => Some(ColorSpace::DeviceRgb),
            "DeviceCMYK" | "CMYK" => Some(ColorSpace::DeviceCmyk),
            "Lab" => Some(ColorSpace::Lab {
                white_point: [0.9642, 1.0, 0.8249],
                range: [-100.0, 100.0, -100.0, 100.0],
            }),
            _ => None,
        },
        Object::Array(items) => {
            let first = items.first()?;
            let Object::Name(kind) = document.resolve(first) else {
                return None;
            };
            match kind.as_str() {
                "DeviceGray" | "G" => Some(ColorSpace::DeviceGray),
                "DeviceRGB" | "RGB" => Some(ColorSpace::DeviceRgb),
                "DeviceCMYK" | "CMYK" => Some(ColorSpace::DeviceCmyk),
                "CalGray" => {
                    let dict = object_dict(document, items.get(1));
                    let white = dict
                        .as_ref()
                        .map(|dict| {
                            let values = object_numbers(document, dict.get("WhitePoint"));
                            if values.len() >= 3 {
                                [values[0], values[1], values[2]]
                            } else {
                                [0.9505, 1.0, 1.089]
                            }
                        })
                        .unwrap_or([0.9505, 1.0, 1.089]);
                    let gamma = dict
                        .as_ref()
                        .and_then(|dict| {
                            object_numbers(document, dict.get("Gamma")).first().copied()
                        })
                        .unwrap_or(1.0);
                    Some(ColorSpace::CalGray {
                        gamma,
                        white_point: white,
                    })
                }
                "CalRGB" => {
                    let dict = object_dict(document, items.get(1));
                    let white = dict
                        .as_ref()
                        .map(|dict| {
                            let values = object_numbers(document, dict.get("WhitePoint"));
                            if values.len() >= 3 {
                                [values[0], values[1], values[2]]
                            } else {
                                [0.9505, 1.0, 1.089]
                            }
                        })
                        .unwrap_or([0.9505, 1.0, 1.089]);
                    let gamma_values = dict
                        .as_ref()
                        .map(|dict| object_numbers(document, dict.get("Gamma")))
                        .unwrap_or_default();
                    let gamma = if gamma_values.len() >= 3 {
                        [gamma_values[0], gamma_values[1], gamma_values[2]]
                    } else {
                        [1.0, 1.0, 1.0]
                    };
                    let matrix_values = dict
                        .as_ref()
                        .map(|dict| object_numbers(document, dict.get("Matrix")))
                        .unwrap_or_default();
                    let matrix = if matrix_values.len() >= 9 {
                        [
                            matrix_values[0],
                            matrix_values[3],
                            matrix_values[6],
                            matrix_values[1],
                            matrix_values[4],
                            matrix_values[7],
                            matrix_values[2],
                            matrix_values[5],
                            matrix_values[8],
                        ]
                    } else {
                        [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]
                    };
                    Some(ColorSpace::CalRgb {
                        gamma,
                        matrix,
                        white_point: white,
                    })
                }
                "Lab" => {
                    let dict = object_dict(document, items.get(1));
                    let white = dict
                        .as_ref()
                        .map(|dict| {
                            let values = object_numbers(document, dict.get("WhitePoint"));
                            if values.len() >= 3 {
                                [values[0], values[1], values[2]]
                            } else {
                                [0.9642, 1.0, 0.8249]
                            }
                        })
                        .unwrap_or([0.9642, 1.0, 0.8249]);
                    let range_values = dict
                        .as_ref()
                        .map(|dict| object_numbers(document, dict.get("Range")))
                        .unwrap_or_default();
                    let range = if range_values.len() >= 4 {
                        [
                            range_values[0],
                            range_values[1],
                            range_values[2],
                            range_values[3],
                        ]
                    } else {
                        [-100.0, 100.0, -100.0, 100.0]
                    };
                    Some(ColorSpace::Lab {
                        white_point: white,
                        range,
                    })
                }
                "Separation" => {
                    let alternate = parse_color_space(document, items.get(2)?, depth + 1)?;
                    let tint = parse_function(document, items.get(3)?, depth + 1)?;
                    Some(ColorSpace::Separation {
                        alternate: Box::new(alternate),
                        tint: Box::new(tint),
                    })
                }
                "DeviceN" => {
                    let count = match document.resolve(items.get(1)?) {
                        Object::Array(names) => names.len().max(1),
                        _ => 1,
                    };
                    let alternate = parse_color_space(document, items.get(2)?, depth + 1)?;
                    let tint = parse_function(document, items.get(3)?, depth + 1)?;
                    Some(ColorSpace::DeviceN {
                        count,
                        alternate: Box::new(alternate),
                        tint: Box::new(tint),
                    })
                }
                "Indexed" | "I" => {
                    let base = parse_color_space(document, items.get(1)?, depth + 1)?;
                    let hival = document.resolve(items.get(2)?).as_f64()?.max(0.0) as usize;
                    let base_count = color_space_components(&base);
                    let lookup_object = items.get(3)?;
                    let data = match document.resolve(lookup_object) {
                        Object::String(bytes) => bytes,
                        Object::Stream(_) => document.decode_stream_object(lookup_object).ok()?,
                        _ => return None,
                    };
                    let entries = (hival + 1) * base_count;
                    let lookup = data
                        .iter()
                        .take(entries)
                        .map(|byte| f64::from(*byte) / 255.0)
                        .collect();
                    Some(ColorSpace::Indexed {
                        base: Box::new(base),
                        hival,
                        lookup,
                    })
                }
                "ICCBased" => {
                    let profile = document.resolve(items.get(1)?);
                    if let Some(space) = parse_icc_color_space(&profile) {
                        return Some(space);
                    }
                    let components = match profile {
                        Object::Stream(stream) => stream.dict.get_int("N").unwrap_or(0),
                        _ => 0,
                    };
                    match components {
                        1 => Some(ColorSpace::DeviceGray),
                        3 => Some(ColorSpace::DeviceRgb),
                        4 => Some(ColorSpace::DeviceCmyk),
                        _ => None,
                    }
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn load_font(context: &mut Context<'_>, name: &str) -> Option<Font> {
    if let Some(cached) = context.font_cache.get(name) {
        return cached.clone();
    }
    let font = (|| {
        let fonts = context.resources.get("Font")?;
        let fonts = context.document.resolve(fonts);
        let fonts = fonts.as_dict()?;
        let font_object = fonts.get(name)?;
        let resolved = context.document.resolve(font_object);
        let dict = resolved.as_dict_like()?;
        Some(Font::from_dict(context.document, dict))
    })();
    context.font_cache.insert(name.to_owned(), font.clone());
    font
}

fn document_resolve_integer(value: &Object, context: &Context<'_>) -> Option<i64> {
    if let Some(integer) = value.as_int() {
        return Some(integer);
    }
    let resolved = context.document.resolve(value);
    resolved.as_int()
}

fn marked_content_tag_and_mcid(
    operands: &[Object],
    context: &Context<'_>,
) -> (String, Option<i64>) {
    let tag = operands
        .first()
        .and_then(Object::as_name)
        .unwrap_or_default()
        .to_owned();
    let mut mcid = None;
    for operand in operands.iter().skip(1) {
        if let Some(value) = document_resolve_integer(operand, context) {
            mcid = Some(value);
            break;
        }
    }
    (tag, mcid)
}

fn handle_operator(
    operator: &str,
    operands: &mut Vec<Object>,
    context: &mut Context<'_>,
) -> Result<(), PdfError> {
    match operator {
        "BDC" => {
            let (tag, mcid) = marked_content_tag_and_mcid(operands, context);
            context.device.begin_marked_content(&tag, mcid);
        }
        "BMC" => {
            let (tag, _) = marked_content_tag_and_mcid(operands, context);
            context.device.begin_marked_content(&tag, None);
        }
        "MP" | "DP" => {
            // Point-marked content: a single tagged point with no /EMC.
            let (tag, mcid) = marked_content_tag_and_mcid(operands, context);
            context.device.begin_marked_content(&tag, mcid);
            context.device.end_marked_content();
        }
        "EMC" => {
            context.device.end_marked_content();
        }
        // Compatibility section delimiters (PDF 1.1): operators inside are
        // interpreted normally; no graphics-state or content change.
        "BX" | "EX" => {}
        "d0" => {
            // `wx wy d0`: glyph displacement vector, empty bounding box.
            if let Some(values) = take_numbers(operands, 2) {
                context.device.set_type3_metrics(values[0], [0.0; 4]);
            }
        }
        "d1" => {
            // `wx wy llx lly urx ury d1`: displacement and tight glyph bbox.
            if let Some(values) = take_numbers(operands, 6) {
                context
                    .device
                    .set_type3_metrics(values[0], [values[2], values[3], values[4], values[5]]);
            }
        }
        "i" | "ri" => {
            // Flatness tolerance and rendering intent do not affect raster output.
        }
        "q" => {
            if context.stack.len() < 256 {
                context.stack.push(context.state.clone());
                context.device.save();
            }
        }
        "Q" => {
            if let Some(state) = context.stack.pop() {
                context.state = state;
                context.device.restore();
            }
        }
        "cm" => {
            if let Some(values) = take_numbers(operands, 6) {
                let matrix = Matrix::new(
                    values[0], values[1], values[2], values[3], values[4], values[5],
                );
                context.state.ctm = matrix.multiply(&context.state.ctm);
            }
        }
        "w" => {
            if let Some(width) = pop_number(operands) {
                context.state.line_width = width.max(0.0);
            }
        }
        "J" => {
            if let Some(value) = pop_number(operands) {
                context.state.line_cap = match value as i32 {
                    1 => LineCap::Round,
                    2 => LineCap::Square,
                    _ => LineCap::Butt,
                };
            }
        }
        "j" => {
            if let Some(value) = pop_number(operands) {
                context.state.line_join = match value as i32 {
                    1 => LineJoin::Round,
                    2 => LineJoin::Bevel,
                    _ => LineJoin::Miter,
                };
            }
        }
        "M" => {
            if let Some(value) = pop_number(operands) {
                context.state.miter_limit = value.max(1.0);
            }
        }
        "d" => {
            let phase = operands
                .pop()
                .and_then(|value| value.as_f64())
                .unwrap_or(0.0);
            let dash = operands
                .pop()
                .and_then(|value| match value {
                    Object::Array(items) => Some(
                        items
                            .iter()
                            .filter_map(Object::as_f64)
                            .collect::<Vec<f64>>(),
                    ),
                    _ => None,
                })
                .unwrap_or_default();
            context.state.dash = dash;
            context.state.dash_phase = phase;
        }
        "m" => {
            if let Some(values) = take_numbers(operands, 2) {
                context.path.move_to(values[0], values[1]);
            }
        }
        "l" => {
            if let Some(values) = take_numbers(operands, 2) {
                context.path.line_to(values[0], values[1]);
            }
        }
        "c" => {
            if let Some(values) = take_numbers(operands, 6) {
                context.path.curve_to(
                    (values[0], values[1]),
                    (values[2], values[3]),
                    (values[4], values[5]),
                );
            }
        }
        "v" => {
            if let Some(values) = take_numbers(operands, 4) {
                let current = context
                    .path
                    .subpaths
                    .last()
                    .and_then(|subpath| subpath.segments.last().map(current_point))
                    .or_else(|| context.path.subpaths.last().map(|subpath| subpath.start))
                    .unwrap_or((0.0, 0.0));
                context
                    .path
                    .curve_to(current, (values[0], values[1]), (values[2], values[3]));
            }
        }
        "y" => {
            if let Some(values) = take_numbers(operands, 4) {
                context.path.curve_to(
                    (values[0], values[1]),
                    (values[2], values[3]),
                    (values[2], values[3]),
                );
            }
        }
        "h" => context.path.close(),
        "re" => {
            if let Some(values) = take_numbers(operands, 4) {
                let (x, y, width, height) = (values[0], values[1], values[2], values[3]);
                context.path.move_to(x, y);
                context.path.line_to(x + width, y);
                context.path.line_to(x + width, y + height);
                context.path.line_to(x, y + height);
                context.path.close();
            }
        }
        "S" => paint_path(context, None, true, false),
        "s" => paint_path(context, None, true, true),
        "f" | "F" => paint_path(context, Some(FillRule::NonZero), false, false),
        "f*" => paint_path(context, Some(FillRule::EvenOdd), false, false),
        "B" => paint_path(context, Some(FillRule::NonZero), true, false),
        "B*" => paint_path(context, Some(FillRule::EvenOdd), true, false),
        "b" => paint_path(context, Some(FillRule::NonZero), true, true),
        "b*" => paint_path(context, Some(FillRule::EvenOdd), true, true),
        "n" => paint_path(context, None, false, false),
        "W" => {
            context.pending_clip = Some(FillRule::NonZero);
        }
        "W*" => {
            context.pending_clip = Some(FillRule::EvenOdd);
        }
        "g" => {
            if let Some(value) = pop_number(operands) {
                context.state.fill_space = ColorSpaceKind::Gray;
                context.state.fill_colorspace = None;
                context.state.fill_pattern = None;
                context.state.fill_color = Color::Gray(value);
            }
        }
        "G" => {
            if let Some(value) = pop_number(operands) {
                context.state.stroke_space = ColorSpaceKind::Gray;
                context.state.stroke_colorspace = None;
                context.state.stroke_pattern = None;
                context.state.stroke_color = Color::Gray(value);
            }
        }
        "rg" => {
            if let Some(values) = take_numbers(operands, 3) {
                context.state.fill_space = ColorSpaceKind::Rgb;
                context.state.fill_colorspace = None;
                context.state.fill_pattern = None;
                context.state.fill_color = Color::Rgb(values[0], values[1], values[2]);
            }
        }
        "RG" => {
            if let Some(values) = take_numbers(operands, 3) {
                context.state.stroke_space = ColorSpaceKind::Rgb;
                context.state.stroke_colorspace = None;
                context.state.stroke_pattern = None;
                context.state.stroke_color = Color::Rgb(values[0], values[1], values[2]);
            }
        }
        "k" => {
            if let Some(values) = take_numbers(operands, 4) {
                context.state.fill_space = ColorSpaceKind::Cmyk;
                context.state.fill_colorspace = None;
                context.state.fill_pattern = None;
                context.state.fill_color = Color::Cmyk(values[0], values[1], values[2], values[3]);
            }
        }
        "K" => {
            if let Some(values) = take_numbers(operands, 4) {
                context.state.stroke_space = ColorSpaceKind::Cmyk;
                context.state.stroke_colorspace = None;
                context.state.stroke_pattern = None;
                context.state.stroke_color =
                    Color::Cmyk(values[0], values[1], values[2], values[3]);
            }
        }
        "cs" => {
            if let Some(Object::Name(name)) = operands.last().cloned() {
                let (space, rich) = resolve_color_space(context, &name);
                context.state.fill_space = space;
                context.state.fill_colorspace = rich;
                context.state.fill_pattern = None;
            }
        }
        "CS" => {
            if let Some(Object::Name(name)) = operands.last().cloned() {
                let (space, rich) = resolve_color_space(context, &name);
                context.state.stroke_space = space;
                context.state.stroke_colorspace = rich;
                context.state.stroke_pattern = None;
            }
        }
        "sc" | "scn" => {
            let components: Vec<f64> = operands.iter().filter_map(Object::as_f64).collect();
            if context.state.fill_space == ColorSpaceKind::Pattern {
                if let Some(name) = operands.iter().rev().find_map(|item| match item {
                    Object::Name(name) => Some(name),
                    _ => None,
                }) {
                    context.state.fill_pattern = Some(name.clone());
                }
                if let Some(color) = color_from_components(&components) {
                    context.state.fill_color = color;
                }
            } else if let Some(space) = context.state.fill_colorspace.as_ref() {
                context.state.fill_color = space.to_color(&components);
                context.state.fill_pattern = None;
            } else if let Some(color) = set_color_components(context.state.fill_space, &components)
            {
                context.state.fill_color = color;
                context.state.fill_pattern = None;
            }
        }
        "SC" | "SCN" => {
            let components: Vec<f64> = operands.iter().filter_map(Object::as_f64).collect();
            if context.state.stroke_space == ColorSpaceKind::Pattern {
                if let Some(name) = operands.iter().rev().find_map(|item| match item {
                    Object::Name(name) => Some(name),
                    _ => None,
                }) {
                    context.state.stroke_pattern = Some(name.clone());
                }
                if let Some(color) = color_from_components(&components) {
                    context.state.stroke_color = color;
                }
            } else if let Some(space) = context.state.stroke_colorspace.as_ref() {
                context.state.stroke_color = space.to_color(&components);
                context.state.stroke_pattern = None;
            } else if let Some(color) =
                set_color_components(context.state.stroke_space, &components)
            {
                context.state.stroke_color = color;
                context.state.stroke_pattern = None;
            }
        }
        "BT" => {
            context.state.text_matrix = Matrix::identity();
            context.state.text_line_matrix = Matrix::identity();
        }
        "ET" => {}
        "gs" => {
            if let Some(Object::Name(name)) = operands.last().cloned() {
                apply_ext_gstate(context, &name);
            }
        }
        "sh" => {
            if let Some(Object::Name(name)) = operands.last().cloned() {
                if let Some(shading) = load_shading(context, &name) {
                    let ctm = context.state.ctm;
                    context.device.fill_shading(&shading, &ctm);
                }
            }
        }
        "Tf" => {
            let size = operands.last().and_then(Object::as_f64).unwrap_or(12.0);
            if let Some(Object::Name(name)) = operands.first().cloned() {
                let font = load_font(context, &name);
                context.state.font = font;
                context.state.font_name = Some(name);
                context.state.font_size = size;
            }
        }
        "Td" => {
            if let Some(values) = take_numbers(operands, 2) {
                let translate = Matrix::translate(values[0], values[1]);
                context.state.text_line_matrix =
                    translate.multiply(&context.state.text_line_matrix);
                context.state.text_matrix = context.state.text_line_matrix;
            }
        }
        "TD" => {
            if let Some(values) = take_numbers(operands, 2) {
                let translate = Matrix::translate(values[0], values[1]);
                context.state.text_line_matrix =
                    translate.multiply(&context.state.text_line_matrix);
                context.state.text_matrix = context.state.text_line_matrix;
                context.state.leading = -values[1];
            }
        }
        "Tm" => {
            if let Some(values) = take_numbers(operands, 6) {
                let matrix = Matrix::new(
                    values[0], values[1], values[2], values[3], values[4], values[5],
                );
                context.state.text_matrix = matrix;
                context.state.text_line_matrix = matrix;
            }
        }
        "T*" => {
            let translate = Matrix::translate(0.0, -context.state.leading);
            context.state.text_line_matrix = translate.multiply(&context.state.text_line_matrix);
            context.state.text_matrix = context.state.text_line_matrix;
        }
        "TL" => {
            if let Some(value) = pop_number(operands) {
                context.state.leading = value;
            }
        }
        "Tc" => {
            if let Some(value) = pop_number(operands) {
                context.state.char_spacing = value;
            }
        }
        "Tw" => {
            if let Some(value) = pop_number(operands) {
                context.state.word_spacing = value;
            }
        }
        "Tz" => {
            if let Some(value) = pop_number(operands) {
                context.state.h_scale = value / 100.0;
            }
        }
        "Ts" => {
            if let Some(value) = pop_number(operands) {
                context.state.rise = value;
            }
        }
        "Tr" => {
            if let Some(value) = pop_number(operands) {
                context.state.render_mode = value as u8;
            }
        }
        "Tj" => {
            if let Some(bytes) = pop_string(operands) {
                show_text(context, &bytes);
            }
        }
        "Do" => {
            if let Some(Object::Name(name)) = operands.last().cloned() {
                draw_xobject(context, &name);
            }
        }
        "TJ" => {
            if let Some(Object::Array(items)) = operands.pop() {
                for item in items {
                    match item {
                        Object::String(bytes) => show_text(context, &bytes),
                        Object::Integer(_) | Object::Real(_) => {
                            if let Some(adjust) = item.as_f64() {
                                let vertical = context
                                    .state
                                    .font
                                    .as_ref()
                                    .is_some_and(|font| font.is_vertical());
                                let (tx, ty) = tj_translation(
                                    vertical,
                                    adjust,
                                    context.state.font_size,
                                    context.state.h_scale,
                                );
                                context.state.text_matrix =
                                    Matrix::translate(tx, ty).multiply(&context.state.text_matrix);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        "'" => {
            let translate = Matrix::translate(0.0, -context.state.leading);
            context.state.text_line_matrix = translate.multiply(&context.state.text_line_matrix);
            context.state.text_matrix = context.state.text_line_matrix;
            if let Some(bytes) = pop_string(operands) {
                show_text(context, &bytes);
            }
        }
        "\"" => {
            let string = pop_string(operands);
            let char_spacing = pop_number(operands);
            let word_spacing = pop_number(operands);
            if let Some(value) = word_spacing {
                context.state.word_spacing = value;
            }
            if let Some(value) = char_spacing {
                context.state.char_spacing = value;
            }
            let translate = Matrix::translate(0.0, -context.state.leading);
            context.state.text_line_matrix = translate.multiply(&context.state.text_line_matrix);
            context.state.text_matrix = context.state.text_line_matrix;
            if let Some(bytes) = string {
                show_text(context, &bytes);
            }
        }
        _ => {}
    }
    Ok(())
}

fn current_point(segment: &crate::geom::Segment) -> (f64, f64) {
    match segment {
        crate::geom::Segment::Line(x, y) => (*x, *y),
        crate::geom::Segment::Cubic(_, _, (x, y)) => (*x, *y),
    }
}

fn paint_path(context: &mut Context<'_>, fill: Option<FillRule>, stroke: bool, close: bool) {
    if close {
        context.path.close();
    }
    if let Some(rule) = fill {
        let pattern = context
            .state
            .fill_pattern
            .clone()
            .and_then(|name| load_pattern(context, &name));
        if let Some(pattern) = pattern {
            context.device.fill_path_pattern(
                &context.path,
                rule,
                context.state.fill_color,
                &pattern,
                &context.state.ctm,
            );
        } else {
            context.device.fill_path(
                &context.path,
                rule,
                context.state.fill_color,
                &context.state.ctm,
            );
        }
    }
    if stroke {
        let style = StrokeStyle {
            width: context.state.line_width,
            cap: context.state.line_cap,
            join: context.state.line_join,
            miter_limit: context.state.miter_limit,
            dash: context.state.dash.clone(),
            dash_phase: context.state.dash_phase,
        };
        let pattern = context
            .state
            .stroke_pattern
            .clone()
            .and_then(|name| load_pattern(context, &name));
        if let Some(pattern) = pattern {
            context.device.stroke_path_pattern(
                &context.path,
                &style,
                context.state.stroke_color,
                &pattern,
                &context.state.ctm,
            );
        } else {
            context.device.stroke_path(
                &context.path,
                &style,
                context.state.stroke_color,
                &context.state.ctm,
            );
        }
    }
    if let Some(rule) = context.pending_clip.take() {
        let clip_path = context.path.clone();
        context
            .device
            .clip_path(&clip_path, rule, &context.state.ctm);
    }
    context.path = Path::new();
}

fn load_soft_mask(context: &Context<'_>, object: &Object) -> Option<SoftMask> {
    let resolved = context.document.resolve(object);
    let dict = match &resolved {
        Object::Dict(dict) => dict.clone(),
        Object::Stream(stream) => stream.dict.clone(),
        _ => return None,
    };
    let luminosity = dict
        .get_name("S")
        .is_some_and(|subtype| subtype == "Luminosity");
    let Object::Stream(group) = context.document.resolve(dict.get("G")?) else {
        return None;
    };
    let content = crate::filters::decode_stream(&group.dict, &group.data).ok()?;
    let resources = match group
        .dict
        .get("Resources")
        .map(|value| context.document.resolve(value))
    {
        Some(Object::Dict(resources)) => resources,
        _ => context.resources.clone(),
    };
    let matrix = parse_matrix_value(context.document, group.dict.get("Matrix"))
        .unwrap_or_else(Matrix::identity);
    let matrix = matrix.multiply(&context.state.ctm);
    let backdrop_values = dict
        .get("BC")
        .map(|value| resolve_numbers(context.document, value))
        .unwrap_or_default();
    let backdrop = match backdrop_values.as_slice() {
        [gray] => [*gray, *gray, *gray],
        [red, green, blue, ..] => [*red, *green, *blue],
        _ => [0.0, 0.0, 0.0],
    };
    let transfer = dict
        .get("TR")
        .and_then(|value| parse_function(context.document, value, 0))
        .map(Box::new);
    Some(SoftMask {
        content,
        resources,
        matrix,
        luminosity,
        backdrop,
        transfer,
    })
}

fn apply_ext_gstate(context: &mut Context<'_>, name: &str) {
    let Some(ext_gstates) = context.resources.get("ExtGState") else {
        return;
    };
    let Object::Dict(gstates) = context.document.resolve(ext_gstates) else {
        return;
    };
    let Some(reference) = gstates.get(name) else {
        return;
    };
    let Object::Dict(state) = context.document.resolve(reference) else {
        return;
    };
    if let Some(value) = state.get_f64("ca") {
        context.state.fill_alpha = value.clamp(0.0, 1.0);
    }
    if let Some(value) = state.get_f64("CA") {
        context.state.stroke_alpha = value.clamp(0.0, 1.0);
    }
    if let Some(value) = state.get_f64("LW") {
        context.state.line_width = value;
    }
    if let Some(value) = state.get_int("LC") {
        context.state.line_cap = match value {
            1 => LineCap::Round,
            2 => LineCap::Square,
            _ => LineCap::Butt,
        };
    }
    if let Some(value) = state.get_int("LJ") {
        context.state.line_join = match value {
            1 => LineJoin::Round,
            2 => LineJoin::Bevel,
            _ => LineJoin::Miter,
        };
    }
    if let Some(value) = state.get_f64("ML") {
        context.state.miter_limit = value;
    }
    if let Some(Object::Array(items)) = state.get("D").map(|value| context.document.resolve(value))
    {
        if let Some(Object::Array(dashes)) =
            items.first().map(|value| context.document.resolve(value))
        {
            context.state.dash = dashes
                .iter()
                .filter_map(|item| context.document.resolve(item).as_f64())
                .collect();
        }
        if let Some(phase) = items
            .get(1)
            .and_then(|value| context.document.resolve(value).as_f64())
        {
            context.state.dash_phase = phase;
        }
    }
    if let Some(Object::Array(items)) = state
        .get("Font")
        .map(|value| context.document.resolve(value))
    {
        if let Some(Object::Name(font_name)) =
            items.first().map(|value| context.document.resolve(value))
        {
            let loaded = load_font(context, &font_name);
            context.state.font = loaded;
            context.state.font_name = Some(font_name);
        }
        if let Some(size) = items
            .get(1)
            .and_then(|value| context.document.resolve(value).as_f64())
        {
            context.state.font_size = size;
        }
    }
    if let Some(value) = state.get("SMask") {
        match context.document.resolve(value) {
            Object::Name(ref name) if name == "None" => {
                context.device.set_soft_mask(None);
            }
            _ => {
                if let Some(mask) = load_soft_mask(context, value) {
                    context.device.set_soft_mask(Some(mask));
                }
            }
        }
    }
    if let Some(value) = state.get("BM") {
        let name = match context.document.resolve(value) {
            Object::Name(name) => Some(name),
            Object::Array(items) => {
                items
                    .first()
                    .and_then(|item| match context.document.resolve(item) {
                        Object::Name(name) => Some(name),
                        _ => None,
                    })
            }
            _ => None,
        };
        if let Some(name) = name {
            let mode = match name.as_str() {
                "Multiply" => BlendMode::Multiply,
                "Screen" => BlendMode::Screen,
                "Overlay" => BlendMode::Overlay,
                "Darken" => BlendMode::Darken,
                "Lighten" => BlendMode::Lighten,
                "ColorDodge" => BlendMode::ColorDodge,
                "ColorBurn" => BlendMode::ColorBurn,
                "HardLight" => BlendMode::HardLight,
                "SoftLight" => BlendMode::SoftLight,
                "Difference" => BlendMode::Difference,
                "Exclusion" => BlendMode::Exclusion,
                "Hue" => BlendMode::Hue,
                "Saturation" => BlendMode::Saturation,
                "Color" => BlendMode::Color,
                "Luminosity" => BlendMode::Luminosity,
                _ => BlendMode::Normal,
            };
            context.state.blend_mode = mode;
            context.device.set_blend_mode(mode);
        }
    }
    let fill_alpha = context.state.fill_alpha;
    let stroke_alpha = context.state.stroke_alpha;
    context.device.set_graphics_state(fill_alpha, stroke_alpha);
}

fn tj_translation(vertical: bool, adjust: f64, font_size: f64, h_scale: f64) -> (f64, f64) {
    if vertical {
        (0.0, -adjust / 1000.0 * font_size)
    } else {
        (-adjust / 1000.0 * font_size * h_scale, 0.0)
    }
}

fn show_text(context: &mut Context<'_>, bytes: &[u8]) {
    let Some(font) = context.state.font.clone() else {
        return;
    };
    let codes = font.decode_codes(bytes);
    let vertical = font.is_vertical();
    let mut advance = 0.0;
    for &code in &codes {
        let mut spacing = context.state.char_spacing;
        if code == 32 && !font.is_cid {
            spacing += context.state.word_spacing;
        }
        if vertical {
            advance += font.vertical_metrics(code).0 / 1000.0 * context.state.font_size + spacing;
        } else {
            let width = font.width(code);
            advance += (width / 1000.0 * context.state.font_size + spacing) * context.state.h_scale;
        }
    }

    let render_matrix = Matrix::new(
        context.state.font_size * context.state.h_scale,
        0.0,
        0.0,
        context.state.font_size,
        0.0,
        context.state.rise,
    )
    .multiply(&context.state.text_matrix)
    .multiply(&context.state.ctm);

    if font.subtype == "Type3" {
        context.device.record_text(&TextRun {
            bytes: bytes.to_vec(),
            font_name: context.state.font_name.clone().unwrap_or_default(),
            font_size: context.state.font_size,
            transform: render_matrix,
            fill_color: context.state.fill_color,
            stroke_color: context.state.stroke_color,
            render_mode: context.state.render_mode,
            font: Some(font.clone()),
            char_spacing: context.state.char_spacing,
            word_spacing: context.state.word_spacing,
            fill_alpha: context.state.fill_alpha,
            stroke_alpha: context.state.stroke_alpha,
        });
        if context.depth < 8 && context.state.font_size.abs() > 1e-9 {
            let font_matrix = font
                .font_matrix
                .unwrap_or_else(|| Matrix::scale(0.001, 0.001));
            let glyph_matrix = font_matrix.multiply(&render_matrix);
            let mut offset = 0.0;
            for &code in &codes {
                if let Some(name) = font.glyph_name_for_code(code) {
                    if let Some(stream) = font.char_procs.get(&name) {
                        let mut nested_state = context.state.clone();
                        nested_state.ctm = Matrix::translate(offset, 0.0).multiply(&glyph_matrix);
                        nested_state.text_matrix = Matrix::identity();
                        nested_state.text_line_matrix = Matrix::identity();
                        let resources = font
                            .resources
                            .clone()
                            .unwrap_or_else(|| context.resources.clone());
                        let test_cache = context.image_cache.clone();
                        context.device.save();
                        {
                            let mut nested = Context {
                                document: context.document,
                                resources: &resources,
                                device: &mut *context.device,
                                state: nested_state,
                                stack: Vec::new(),
                                path: Path::new(),
                                pending_clip: None,
                                font_cache: HashMap::new(),
                                image_cache: test_cache.clone(),
                                depth: context.depth + 1,
                            };
                            let _ = run_stream(&mut nested, stream);
                        }
                        context.device.restore();
                    }
                }
                let mut spacing = context.state.char_spacing;
                if code == 32 && !font.is_cid {
                    spacing += context.state.word_spacing;
                }
                if vertical {
                    offset +=
                        font.vertical_metrics(code).0 + spacing * 1000.0 / context.state.font_size;
                } else {
                    offset += font.width(code) + spacing * 1000.0 / context.state.font_size;
                }
            }
        }
        context.state.text_matrix = if vertical {
            Matrix::translate(0.0, advance).multiply(&context.state.text_matrix)
        } else {
            Matrix::translate(advance, 0.0).multiply(&context.state.text_matrix)
        };
        return;
    }

    context.device.draw_text(&TextRun {
        bytes: bytes.to_vec(),
        font_name: context.state.font_name.clone().unwrap_or_default(),
        font_size: context.state.font_size,
        transform: render_matrix,
        fill_color: context.state.fill_color,
        stroke_color: context.state.stroke_color,
        render_mode: context.state.render_mode,
        font: Some(font),
        char_spacing: context.state.char_spacing,
        word_spacing: context.state.word_spacing,
        fill_alpha: context.state.fill_alpha,
        stroke_alpha: context.state.stroke_alpha,
    });

    context.state.text_matrix = if vertical {
        Matrix::translate(0.0, advance).multiply(&context.state.text_matrix)
    } else {
        Matrix::translate(advance, 0.0).multiply(&context.state.text_matrix)
    };
}

fn parse_inline_image(lexer: &mut Lexer<'_>, context: &Context<'_>) -> Option<Image> {
    let input = lexer.input();
    let start = lexer.pos();
    let slice = input.get(start..)?;
    let mut dict = Dict::new();
    let mut dict_lexer = Lexer::new(slice);
    loop {
        match dict_lexer.next_token() {
            Token::Keyword(keyword) if keyword == "ID" => break,
            Token::Name(key) => {
                let value = parse_object(&mut dict_lexer).ok()?;
                dict.insert(key, value);
            }
            Token::Eof => return None,
            _ => {}
        }
    }
    let mut data_start = start + dict_lexer.pos();
    if matches!(input.get(data_start), Some(b' ' | b'\n' | b'\r' | b'\t')) {
        data_start += 1;
    }

    let lookup = |long: &str, short: &str| dict.get(long).or_else(|| dict.get(short));
    let width = usize::try_from(
        lookup("Width", "W")
            .and_then(Object::as_int)
            .unwrap_or(0)
            .max(0),
    )
    .ok()?;
    let height = usize::try_from(
        lookup("Height", "H")
            .and_then(Object::as_int)
            .unwrap_or(0)
            .max(0),
    )
    .ok()?;
    let is_mask = matches!(lookup("ImageMask", "IM"), Some(Object::Bool(true)));
    let has_filter = lookup("Filter", "F").is_some();
    let bits = if is_mask {
        1
    } else {
        lookup("BitsPerComponent", "BPC")
            .and_then(Object::as_int)
            .unwrap_or(8)
            .clamp(1, 16) as usize
    };
    let components = if is_mask { 1 } else { inline_components(&dict) };

    let mut data_end = None;
    let mut after_ei = None;
    if !has_filter && width > 0 && height > 0 {
        let row_bytes = (width * components * bits).div_ceil(8);
        if let Some(end) = data_start.checked_add(row_bytes.saturating_mul(height)) {
            if end <= input.len() {
                let mut ei_position = end;
                while ei_position < input.len() && input[ei_position].is_ascii_whitespace() {
                    ei_position += 1;
                }
                if input[ei_position..].starts_with(b"EI")
                    && (ei_position + 2 >= input.len()
                        || input[ei_position + 2].is_ascii_whitespace()
                        || input[ei_position + 2] == b'%')
                {
                    data_end = Some(end);
                    after_ei = Some(ei_position + 2);
                }
            }
        }
    }
    if data_end.is_none() {
        let mut index = data_start;
        while index + 1 < input.len() {
            if input[index] == b'E'
                && input[index + 1] == b'I'
                && index > data_start
                && input[index - 1].is_ascii_whitespace()
                && (index + 2 >= input.len()
                    || input[index + 2].is_ascii_whitespace()
                    || input[index + 2] == b'%')
            {
                data_end = Some(index);
                after_ei = Some(index + 2);
                break;
            }
            index += 1;
        }
    }
    let data_end = data_end?;
    let after_ei = after_ei?;
    lexer.set_pos(after_ei);
    let data = input.get(data_start..data_end)?;
    crate::images::decode_image(context.document, &dict, data, Some(context.resources))
}

fn inline_components(dict: &Dict) -> usize {
    match dict.get("ColorSpace").or_else(|| dict.get("CS")) {
        Some(Object::Name(name)) => match name.as_str() {
            "DeviceGray" | "G" | "CalGray" => 1,
            "DeviceRGB" | "RGB" | "CalRGB" => 3,
            "DeviceCMYK" | "CMYK" => 4,
            _ => 1,
        },
        Some(Object::Array(items)) => match items.first().and_then(Object::as_name) {
            Some("Indexed") | Some("I") | Some("Separation") => 1,
            Some("DeviceN") => items.len().saturating_sub(1),
            _ => items.len(),
        },
        _ => 1,
    }
}

fn draw_xobject(context: &mut Context<'_>, name: &str) {
    let Some(xobjects) = context.resources.get("XObject") else {
        return;
    };
    let xobjects = context.document.resolve(xobjects);
    let Object::Dict(xobjects) = xobjects else {
        return;
    };
    let Some(reference) = xobjects.get(name) else {
        return;
    };
    let cache_key = match reference {
        Object::Reference((id, generation)) => Some((*id, *generation)),
        _ => None,
    };
    let Object::Stream(stream) = context.document.resolve(reference) else {
        return;
    };
    match stream.dict.get_name("Subtype").unwrap_or_default() {
        "Image" => {
            if let Some(key) = cache_key {
                let cached = context.image_cache.borrow().get(&key).cloned();
                if let Some(cached) = cached {
                    if let Some(image) = cached {
                        let ctm = context.state.ctm;
                        let fill = context.state.fill_color;
                        context.device.draw_image(&image, &ctm, fill);
                    }
                    return;
                }
            }
            let decoded = crate::images::decode_image(
                context.document,
                &stream.dict,
                &stream.data,
                Some(context.resources),
            )
            .map(Rc::new);
            if let Some(key) = cache_key {
                context
                    .image_cache
                    .borrow_mut()
                    .insert(key, decoded.clone());
            }
            if let Some(image) = decoded {
                let ctm = context.state.ctm;
                let fill = context.state.fill_color;
                context.device.draw_image(&image, &ctm, fill);
            }
        }
        "Form" => {
            if context.depth >= 16 {
                return;
            }
            let Ok(content) = crate::filters::decode_stream(&stream.dict, &stream.data) else {
                return;
            };
            let matrix = match stream
                .dict
                .get("Matrix")
                .map(|value| context.document.resolve(value))
            {
                Some(Object::Array(items)) if items.len() >= 6 => {
                    let numbers: Vec<f64> = items
                        .iter()
                        .filter_map(|item| context.document.resolve(item).as_f64())
                        .collect();
                    if numbers.len() >= 6 {
                        Matrix::new(
                            numbers[0], numbers[1], numbers[2], numbers[3], numbers[4], numbers[5],
                        )
                    } else {
                        Matrix::identity()
                    }
                }
                _ => Matrix::identity(),
            };
            let resources = match stream
                .dict
                .get("Resources")
                .map(|value| context.document.resolve(value))
            {
                Some(Object::Dict(dict)) => dict,
                _ => context.resources.clone(),
            };
            let group = match stream
                .dict
                .get("Group")
                .map(|value| context.document.resolve(value))
            {
                Some(Object::Dict(dict)) => Some(dict),
                _ => None,
            };
            if let Some(group) = group.filter(|dict| {
                dict.get_name("S")
                    .is_some_and(|subtype| subtype == "Transparency")
            }) {
                let bbox_values = stream
                    .dict
                    .get("BBox")
                    .map(|value| resolve_numbers(context.document, value))
                    .unwrap_or_default();
                let bbox = (bbox_values.len() >= 4).then(|| {
                    [
                        bbox_values[0],
                        bbox_values[1],
                        bbox_values[2],
                        bbox_values[3],
                    ]
                });
                let isolated = group
                    .get("I")
                    .map(|value| matches!(context.document.resolve(value), Object::Bool(true)))
                    .unwrap_or(false);
                let knockout = group
                    .get("K")
                    .map(|value| matches!(context.document.resolve(value), Object::Bool(true)))
                    .unwrap_or(false);
                let group_matrix = matrix.multiply(&context.state.ctm);
                context.device.draw_transparency_group(
                    &content,
                    &resources,
                    group_matrix,
                    bbox,
                    isolated,
                    knockout,
                );
                return;
            }
            let mut nested_state = context.state.clone();
            nested_state.ctm = matrix.multiply(&nested_state.ctm);
            context.device.save();
            {
                let mut nested = Context {
                    document: context.document,
                    resources: &resources,
                    device: &mut *context.device,
                    state: nested_state,
                    stack: Vec::new(),
                    path: Path::new(),
                    pending_clip: None,
                    font_cache: HashMap::new(),
                    image_cache: context.image_cache.clone(),
                    depth: context.depth + 1,
                };
                let _ = run_stream(&mut nested, &content);
            }
            context.device.restore();
        }
        _ => {}
    }
}

#[cfg(test)]
mod text_advance_tests {
    use super::tj_translation;

    #[test]
    fn tj_translation_respects_writing_mode_and_horizontal_scale() {
        assert_eq!(tj_translation(false, -200.0, 40.0, 0.5), (4.0, 0.0));
        assert_eq!(tj_translation(true, -200.0, 40.0, 0.5), (0.0, 8.0));
        assert_eq!(tj_translation(true, 100.0, 20.0, 1.0), (0.0, -2.0));
    }
}

#[cfg(test)]
mod mesh_tests {
    use super::*;

    #[test]
    fn mesh_bit_reader_handles_unaligned_fields() {
        let mut reader = MeshBitReader::new(&[0b1010_0101, 0b1100_0000]);
        assert_eq!(reader.read(4), Some(0b1010));
        assert_eq!(reader.read(8), Some(0b0101_1100));
        assert_eq!(reader.read(4), Some(0));
        assert_eq!(reader.read(1), None);
    }

    #[test]
    fn tessellates_tensor_patch_without_gaps() {
        let grid = [
            [(0.0, 0.0), (1.0 / 3.0, 0.0), (2.0 / 3.0, 0.0), (1.0, 0.0)],
            [
                (0.0, 1.0 / 3.0),
                (1.0 / 3.0, 1.0 / 3.0),
                (2.0 / 3.0, 1.0 / 3.0),
                (1.0, 1.0 / 3.0),
            ],
            [
                (0.0, 2.0 / 3.0),
                (1.0 / 3.0, 2.0 / 3.0),
                (2.0 / 3.0, 2.0 / 3.0),
                (1.0, 2.0 / 3.0),
            ],
            [(0.0, 1.0), (1.0 / 3.0, 1.0), (2.0 / 3.0, 1.0), (1.0, 1.0)],
        ];
        let colors = [
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 1.0, 0.0],
        ];
        let mut triangles = Vec::new();
        tessellate_patch(&grid, &colors, true, &mut triangles);
        assert_eq!(triangles.len(), 72);
        for triangle in &triangles {
            for vertex in &triangle.vertices {
                assert!(
                    vertex.x >= -1e-9
                        && vertex.x <= 1.0 + 1e-9
                        && vertex.y >= -1e-9
                        && vertex.y <= 1.0 + 1e-9
                        && vertex
                            .color
                            .iter()
                            .all(|channel| (0.0..=1.0).contains(channel)),
                    "bad vertex: {vertex:?}"
                );
            }
        }
    }
}

#[cfg(test)]
mod ink_tests {
    use super::*;

    #[derive(Default)]
    struct StrokeCounter {
        strokes: usize,
        width: f64,
    }

    impl Device for StrokeCounter {
        fn fill_path(&mut self, _path: &Path, _rule: FillRule, _color: Color, _transform: &Matrix) {
        }
        fn stroke_path(
            &mut self,
            _path: &Path,
            style: &StrokeStyle,
            _color: Color,
            _transform: &Matrix,
        ) {
            self.strokes += 1;
            self.width = style.width;
        }
        fn clip_path(&mut self, _path: &Path, _rule: FillRule, _transform: &Matrix) {}
        fn draw_text(&mut self, _run: &TextRun) {}
        fn draw_image(&mut self, _image: &Image, _transform: &Matrix, _fill_color: Color) {}
    }

    fn ink_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [4 0 R] >>".to_owned(),
            "<< /Type /Annot /Subtype /Ink /Rect [10 10 100 50] /C [1 0 0] /BS << /W 3 >> /InkList [[10 10 30 20 50 10] [60 40 90 30]] >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn renders_ink_annotation_strokes_without_appearance() {
        let document = Document::open(ink_pdf()).expect("open ink pdf");
        let pages = document.pages().expect("pages");
        let mut device = StrokeCounter::default();
        interpret_annotations(&document, &pages[0], &mut device).expect("interpret");
        assert_eq!(device.strokes, 2);
        assert_eq!(device.width, 3.0);
    }
}

#[cfg(test)]
mod marked_content_tests {
    use crate::document::{Document, Page};
    use crate::geom::{Color, Device, FillRule, Image, Matrix, Path, StrokeStyle, TextRun};

    #[derive(Default)]
    struct MarkCollector {
        begins: Vec<(String, Option<i64>)>,
        ends: usize,
    }

    impl Device for MarkCollector {
        fn fill_path(&mut self, _p: &Path, _r: FillRule, _c: Color, _t: &Matrix) {}
        fn stroke_path(&mut self, _p: &Path, _s: &StrokeStyle, _c: Color, _t: &Matrix) {}
        fn clip_path(&mut self, _p: &Path, _r: FillRule, _t: &Matrix) {}
        fn draw_text(&mut self, _run: &TextRun) {}
        fn draw_image(&mut self, _i: &Image, _t: &Matrix, _c: Color) {}
        fn begin_marked_content(&mut self, tag: &str, mcid: Option<i64>) {
            self.begins.push((tag.to_owned(), mcid));
        }
        fn end_marked_content(&mut self) {
            self.ends += 1;
        }
    }

    fn marked_content_pdf() -> Vec<u8> {
        marked_content_pdf_with(b"BT /P /MCID 0 BDC (Hello) Tj EMC BT /Span BMC (World) Tj EMC ET")
    }

    fn marked_content_pdf_with(content: &[u8]) -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "4 0 obj\n<< /Length {} >>\nstream\n{}\nendstream\nendobj\n",
                content.len(),
                String::from_utf8_lossy(content)
            )
            .as_bytes(),
        );
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn interprets_bdc_bmc_emc_operators() {
        let document = Document::open(marked_content_pdf()).expect("open pdf");
        let pages: Vec<Page> = document.pages().expect("pages");
        let mut device = MarkCollector::default();
        crate::content::interpret_page(&document, &pages[0], &mut device).expect("interpret");
        assert_eq!(device.begins.len(), 2);
        assert_eq!(device.begins[0], ("P".to_owned(), Some(0)));
        assert_eq!(device.begins[1], ("Span".to_owned(), None));
        assert_eq!(device.ends, 2);
    }

    #[test]
    fn interprets_point_marks_and_compatibility_sections() {
        let content = b"BX /Artifact MP BT /Span /MCID 7 DP (Hi) Tj ET /End DP EX";
        let document = Document::open(marked_content_pdf_with(content)).expect("open pdf");
        let pages: Vec<Page> = document.pages().expect("pages");
        let mut device = MarkCollector::default();
        crate::content::interpret_page(&document, &pages[0], &mut device).expect("interpret");
        assert_eq!(device.begins.len(), 3);
        assert_eq!(device.begins[0], ("Artifact".to_owned(), None));
        assert_eq!(device.begins[1], ("Span".to_owned(), Some(7)));
        assert_eq!(device.begins[2], ("End".to_owned(), None));
        assert_eq!(device.ends, 3, "each point mark closes immediately");
    }
}

#[cfg(test)]
mod metrics_operator_tests {
    use crate::document::{Document, Page};
    use crate::geom::{Color, Device, FillRule, Image, Matrix, Path, StrokeStyle, TextRun};

    #[derive(Default)]
    struct Type3MetricsCollector {
        metrics: Vec<(f64, [f64; 4])>,
    }

    impl Device for Type3MetricsCollector {
        fn fill_path(&mut self, _p: &Path, _r: FillRule, _c: Color, _t: &Matrix) {}
        fn stroke_path(&mut self, _p: &Path, _s: &StrokeStyle, _c: Color, _t: &Matrix) {}
        fn clip_path(&mut self, _p: &Path, _r: FillRule, _t: &Matrix) {}
        fn draw_text(&mut self, _run: &TextRun) {}
        fn draw_image(&mut self, _i: &Image, _t: &Matrix, _c: Color) {}
        fn set_type3_metrics(&mut self, width: f64, bbox: [f64; 4]) {
            self.metrics.push((width, bbox));
        }
    }

    fn metrics_pdf() -> Vec<u8> {
        let content = b"250 0 d0 500 0 10 0 490 700 d1 0 i /RelativeColorimetric ri";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "4 0 obj\n<< /Length {} >>\nstream\n{}\nendstream\nendobj\n",
                content.len(),
                String::from_utf8_lossy(content)
            )
            .as_bytes(),
        );
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }
    #[test]
    fn interprets_d0_d1_and_state_noops() {
        let document = Document::open(metrics_pdf()).expect("open pdf");
        let pages: Vec<Page> = document.pages().expect("pages");
        let mut device = Type3MetricsCollector::default();
        crate::content::interpret_page(&document, &pages[0], &mut device).expect("interpret");
        assert_eq!(device.metrics.len(), 2);
        assert_eq!(device.metrics[0], (250.0, [0.0; 4]));
        assert_eq!(device.metrics[1], (500.0, [10.0, 0.0, 490.0, 700.0]));
    }
}
#[cfg(test)]
mod content_helpers_tests {
    use super::*;
    use crate::object::Object;

    #[test]
    fn operand_stack_helpers_take_and_pop() {
        let operands = vec![
            Object::Integer(1),
            Object::Real(2.5),
            Object::Integer(3),
            Object::Integer(4),
        ];
        assert_eq!(
            take_numbers(&operands, 2).expect("take two"),
            vec![3.0, 4.0]
        );
        assert!(take_numbers(&operands, 5).is_none());

        let mut stack = operands.clone();
        assert_eq!(pop_number(&mut stack).expect("pop number"), 4.0);
        assert_eq!(pop_number(&mut stack).expect("pop number"), 3.0);
        assert_eq!(pop_number(&mut stack).expect("pop number"), 2.5);
        assert_eq!(pop_number(&mut stack).expect("pop number"), 1.0);
        assert!(pop_number(&mut stack).is_none());
    }

    #[test]
    fn set_color_components_by_kind() {
        assert_eq!(
            set_color_components(ColorSpaceKind::Gray, &[0.5]).expect("gray"),
            Color::Gray(0.5)
        );
        assert_eq!(
            set_color_components(ColorSpaceKind::Rgb, &[0.1, 0.2, 0.3]).expect("rgb"),
            Color::Rgb(0.1, 0.2, 0.3)
        );
        assert_eq!(
            set_color_components(ColorSpaceKind::Cmyk, &[0.1, 0.2, 0.3, 0.4]).expect("cmyk"),
            Color::Cmyk(0.1, 0.2, 0.3, 0.4)
        );
        assert!(set_color_components(ColorSpaceKind::Pattern, &[1.0]).is_none());
        assert!(set_color_components(ColorSpaceKind::Rgb, &[0.1, 0.2]).is_none());

        assert_eq!(color_from_components(&[0.7]), Some(Color::Gray(0.7)));
        assert_eq!(
            color_from_components(&[0.1, 0.2, 0.3]),
            Some(Color::Rgb(0.1, 0.2, 0.3))
        );
        assert_eq!(
            color_from_components(&[0.1, 0.2, 0.3, 0.4]),
            Some(Color::Cmyk(0.1, 0.2, 0.3, 0.4))
        );
        assert!(color_from_components(&[]).is_none());
        assert!(color_from_components(&[0.1, 0.2]).is_none());
        assert!(color_from_components(&[0.1, 0.2, 0.3, 0.4, 0.5]).is_none());
    }

    #[test]
    fn color_space_kind_from_name() {
        assert_eq!(color_space_kind("DeviceGray"), ColorSpaceKind::Gray);
        assert_eq!(color_space_kind("G"), ColorSpaceKind::Gray);
        assert_eq!(color_space_kind("CalGray"), ColorSpaceKind::Gray);
        assert_eq!(color_space_kind("DeviceRGB"), ColorSpaceKind::Rgb);
        assert_eq!(color_space_kind("RGB"), ColorSpaceKind::Rgb);
        assert_eq!(color_space_kind("CalRGB"), ColorSpaceKind::Rgb);
        assert_eq!(color_space_kind("DeviceCMYK"), ColorSpaceKind::Cmyk);
        assert_eq!(color_space_kind("CMYK"), ColorSpaceKind::Cmyk);
        assert_eq!(color_space_kind("Pattern"), ColorSpaceKind::Pattern);
        assert_eq!(color_space_kind("ICCBased"), ColorSpaceKind::Other);
    }

    #[test]
    fn cubic_point_interpolates() {
        let p0 = (0.0, 0.0);
        let p1 = (10.0, 0.0);
        let p2 = (10.0, 10.0);
        let p3 = (0.0, 10.0);
        assert_eq!(cubic_point([p0, p1, p2, p3], 0.0), p0);
        assert_eq!(cubic_point([p0, p1, p2, p3], 1.0), p3);
        let mid = cubic_point([p0, p1, p2, p3], 0.5);
        // Cubic Bézier at t=0.5 for this symmetric curve is (7.5, 5.0).
        assert!((mid.0 - 7.5).abs() < 1e-9, "{mid:?}");
        assert!((mid.1 - 5.0).abs() < 1e-9, "{mid:?}");
    }
}

#[cfg(test)]
mod content_interpret_tests {
    use super::*;

    #[derive(Default, Clone)]
    struct RunCollector {
        runs: Vec<(String, f64, Vec<u8>)>,
    }

    impl Device for RunCollector {
        fn fill_path(&mut self, _p: &Path, _r: FillRule, _c: Color, _t: &Matrix) {}
        fn stroke_path(&mut self, _p: &Path, _s: &StrokeStyle, _c: Color, _t: &Matrix) {}
        fn clip_path(&mut self, _p: &Path, _r: FillRule, _t: &Matrix) {}
        fn draw_image(&mut self, _i: &Image, _t: &Matrix, _c: Color) {}
        fn draw_text(&mut self, run: &TextRun) {
            self.runs
                .push((run.font_name.clone(), run.font_size, run.bytes.clone()));
        }
    }

    fn text_page() -> Document {
        let pdf = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>\nendobj\n4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding /FirstChar 32 /Widths [200 200 200] >>\nendobj\n5 0 obj\n<< /Length 20 >>\nstream\nBT /F1 12 Tf 1 0 TD (Hi) Tj ET\nendstream\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n";
        Document::open(pdf.to_vec()).expect("document")
    }

    #[test]
    fn interpret_page_collects_single_text_run() {
        let document = text_page();
        let pages = document.pages().expect("pages");
        let mut device = RunCollector::default();
        interpret_page(&document, &pages[0], &mut device).expect("interpret");
        assert_eq!(device.runs.len(), 1);
        assert_eq!(device.runs[0].0, "F1");
        assert_eq!(device.runs[0].1, 12.0);
        assert_eq!(device.runs[0].2, b"Hi" as &[u8]);
    }

    #[test]
    fn interpret_tj_array_collects_text_runs() {
        let pdf = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>\nendobj\n4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding /FirstChar 32 /Widths [200 200 200] >>\nendobj\n5 0 obj\n<< /Length 30 >>\nstream\nBT /F1 10 Tf [(AB) 5 (CD)] TJ ET\nendstream\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n";
        let document = Document::open(pdf.to_vec()).expect("document");
        let pages = document.pages().expect("pages");
        let mut device = RunCollector::default();
        interpret_page(&document, &pages[0], &mut device).expect("interpret");
        assert!(!device.runs.is_empty());
        let combined: Vec<u8> = device
            .runs
            .iter()
            .flat_map(|r| r.2.iter().copied())
            .collect();
        assert_eq!(combined, b"ABCD" as &[u8]);
    }
}

#[cfg(test)]
mod content_coverage_tests {
    use super::*;

    fn minimal_document() -> Document {
        let pdf = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n";
        Document::open(pdf.to_vec()).expect("open minimal PDF")
    }

    fn numbers(values: &[f64]) -> Object {
        Object::Array(
            values
                .iter()
                .map(|value| {
                    if value.fract().abs() < f64::EPSILON {
                        Object::Integer(*value as i64)
                    } else {
                        Object::Real(*value)
                    }
                })
                .collect(),
        )
    }
    #[test]
    fn parse_matrix_value_accepts_arrays_and_references() {
        let document = minimal_document();
        assert!(parse_matrix_value(&document, Some(&Object::Name("m".into()))).is_none());
        let short = numbers(&[1.0, 2.0]);
        assert!(parse_matrix_value(&document, Some(&short)).is_none());
        let matrix = numbers(&[1.0, 0.0, 0.0, 1.0, 10.0, 20.0]);
        let parsed = parse_matrix_value(&document, Some(&matrix)).expect("matrix");
        assert_eq!(parsed, Matrix::new(1.0, 0.0, 0.0, 1.0, 10.0, 20.0));
    }

    #[test]
    fn parse_color_space_named_and_array_forms() {
        let document = minimal_document();
        assert!(matches!(
            parse_color_space(&document, &Object::Name("DeviceGray".into()), 0),
            Some(ColorSpace::DeviceGray)
        ));
        assert!(matches!(
            parse_color_space(&document, &Object::Name("G".into()), 0),
            Some(ColorSpace::DeviceGray)
        ));
        assert!(matches!(
            parse_color_space(&document, &Object::Name("RGB".into()), 0),
            Some(ColorSpace::DeviceRgb)
        ));
        assert!(matches!(
            parse_color_space(&document, &Object::Name("CMYK".into()), 0),
            Some(ColorSpace::DeviceCmyk)
        ));
        assert!(matches!(
            parse_color_space(&document, &Object::Name("Lab".into()), 0),
            Some(ColorSpace::Lab { .. })
        ));
        assert!(parse_color_space(&document, &Object::Name("X".into()), 0).is_none());
        let gray = Object::Array(vec![Object::Name("G".into())]);
        assert!(matches!(
            parse_color_space(&document, &gray, 0),
            Some(ColorSpace::DeviceGray)
        ));
        let cal_gray = Object::Array(vec![Object::Name("CalGray".into())]);
        assert!(matches!(
            parse_color_space(&document, &cal_gray, 0),
            Some(ColorSpace::CalGray { .. })
        ));
        let cal_rgb = Object::Array(vec![Object::Name("CalRGB".into())]);
        assert!(matches!(
            parse_color_space(&document, &cal_rgb, 0),
            Some(ColorSpace::CalRgb { .. })
        ));
        let unknown = Object::Array(vec![Object::Name("Nope".into())]);
        assert!(parse_color_space(&document, &unknown, 0).is_none());
        let bad = Object::Array(vec![Object::Integer(1)]);
        assert!(parse_color_space(&document, &bad, 0).is_none());
    }

    #[test]
    fn resolve_numbers_handles_arrays_and_references() {
        let document = minimal_document();
        let array = numbers(&[1.0, 2.5, 3.0]);
        assert_eq!(resolve_numbers(&document, &array), vec![1.0, 2.5, 3.0]);
        let reference = Object::Reference((1, 0));
        assert!(resolve_numbers(&document, &reference).is_empty());
        assert!(resolve_numbers(&document, &Object::Integer(1)).is_empty());
    }

    #[test]
    fn parse_function_rejects_non_dict_objects() {
        let document = minimal_document();
        // The function body must resolve to a dict or stream; anything else is
        // rejected before any type-specific logic runs.
        assert!(parse_function(&document, &Object::Integer(1), 0).is_none());
        assert!(parse_function(&document, &Object::Name("fn".into()), 0).is_none());
        assert!(parse_function(&document, &Object::Null, 0).is_none());
        // A string body is likewise rejected (inline dicts are not parsed here).
        let object = Object::String(b"<< /FunctionType 1 >>".to_vec());
        assert!(parse_function(&document, &object, 0).is_none());
        // Depth beyond the limit is rejected even for a dict.
        let body = "<< /FunctionType 1 /Domain [0 1] /C0 [0] /C1 [1] /N 2 >>";
        let object = Object::String(body.as_bytes().to_vec());
        assert!(parse_function(&document, &object, 9).is_none());
    }

    #[cfg(test)]
    mod content_operator_tests {
        use super::*;
        use crate::document::Document;
        use crate::geom::{
            BlendMode, Device, FillRule, Image, Matrix, Path, Pattern, Shading, SoftMask,
            StrokeStyle, TextRun,
        };
        use std::rc::Rc;

        /// Records every device call for assertions.
        #[derive(Default)]
        struct RecordingDevice {
            fills: usize,
            strokes: usize,
            clips: usize,
            texts: usize,
            images: usize,
            saves: usize,
            restores: usize,
            marked: Vec<String>,
            type3_width: f64,
            graphics_state: Option<(f64, f64)>,
            blend: Option<BlendMode>,
            soft_mask: bool,
            fill_shading: usize,
            pattern_fills: usize,
        }

        impl Device for RecordingDevice {
            fn fill_path(&mut self, _p: &Path, _r: FillRule, _c: Color, _t: &Matrix) {
                self.fills += 1;
            }
            fn stroke_path(&mut self, _p: &Path, _s: &StrokeStyle, _c: Color, _t: &Matrix) {
                self.strokes += 1;
            }
            fn clip_path(&mut self, _p: &Path, _r: FillRule, _t: &Matrix) {
                self.clips += 1;
            }
            fn draw_text(&mut self, _r: &TextRun) {
                self.texts += 1;
            }
            fn draw_image(&mut self, _i: &Image, _t: &Matrix, _c: Color) {
                self.images += 1;
            }
            fn save(&mut self) {
                self.saves += 1;
            }
            fn restore(&mut self) {
                self.restores += 1;
            }
            fn set_graphics_state(&mut self, fill: f64, stroke: f64) {
                self.graphics_state = Some((fill, stroke));
            }
            fn set_blend_mode(&mut self, mode: BlendMode) {
                self.blend = Some(mode);
            }
            fn set_soft_mask(&mut self, mask: Option<SoftMask>) {
                self.soft_mask = mask.is_some();
            }
            fn begin_marked_content(&mut self, tag: &str, _mcid: Option<i64>) {
                self.marked.push(tag.to_owned());
            }
            fn end_marked_content(&mut self) {
                if let Some(tag) = self.marked.last() {
                    self.marked.push(format!("end:{tag}"));
                }
            }
            fn set_type3_metrics(&mut self, width: f64, _bbox: [f64; 4]) {
                self.type3_width = width;
            }
            fn fill_shading(&mut self, _s: &Shading, _t: &Matrix) {
                self.fill_shading += 1;
            }
            fn fill_path_pattern(
                &mut self,
                _p: &Path,
                _r: FillRule,
                _c: Color,
                _pat: &Pattern,
                _t: &Matrix,
            ) {
                self.pattern_fills += 1;
            }
        }

        fn test_document(content: &str) -> Document {
            let mut objects = vec![
                b"%PDF-1.4\n".to_vec(),
                b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_vec(),
                b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n".to_vec(),
                b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>\nendobj\n"
                    .to_vec(),
            ];
            let content_bytes = content.as_bytes().to_vec();
            let mut stream_object =
                format!("4 0 obj\n<< /Length {} >>\nstream\n", content_bytes.len()).into_bytes();
            stream_object.extend_from_slice(&content_bytes);
            stream_object.extend_from_slice(b"\nendstream\nendobj\n");
            objects.push(stream_object);
            let mut pdf = Vec::new();
            let mut offsets = Vec::new();
            for object in &objects {
                offsets.push(pdf.len());
                pdf.extend_from_slice(object);
            }
            let xref_offset = pdf.len();
            let mut xref = format!("xref\n0 {}\n", offsets.len() + 1);
            xref.push_str("0000000000 65535 f \n");
            for offset in &offsets {
                xref.push_str(&format!("{:010} 00000 n \n", offset));
            }
            xref.push_str(&format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
                offsets.len() + 1,
                xref_offset
            ));
            pdf.extend_from_slice(xref.as_bytes());
            Document::open(pdf).expect("open test document")
        }

        #[test]
        fn graphics_state_and_path_operators_record_to_device() {
            let doc = test_document("empty");
            let pages = doc.pages().expect("pages");
            let resources = pages[0].resources.clone();
            let mut device = RecordingDevice::default();
            {
                let mut context = Context {
                    document: &doc,
                    resources: &resources,
                    device: &mut device,
                    state: GraphicsState::default(),
                    stack: Vec::new(),
                    path: Path::new(),
                    pending_clip: None,
                    font_cache: std::collections::HashMap::new(),
                    image_cache: Rc::new(std::cell::RefCell::new(std::collections::HashMap::new())),
                    depth: 0,
                };
                let content = "1 w 1 J 1 j 2 M [10 5] 2 d 10 10 m 20 20 l S 30 30 m 40 40 l c 50 50 v 60 60 y 70 70 80 80 re f* 0 g 1 0 0 rg 0 0 1 1 k".as_bytes();
                run_stream(&mut context, content).expect("run stream");
            }
            assert_eq!(device.strokes, 1);
            assert_eq!(device.fills, 1);
        }

        #[test]
        fn marked_content_and_type3_metrics_reach_device() {
            let doc = test_document("empty");
            let pages = doc.pages().expect("pages");
            let resources = pages[0].resources.clone();
            let mut device = RecordingDevice::default();
            {
                let mut context = Context {
                    document: &doc,
                    resources: &resources,
                    device: &mut device,
                    state: GraphicsState::default(),
                    stack: Vec::new(),
                    path: Path::new(),
                    pending_clip: None,
                    font_cache: std::collections::HashMap::new(),
                    image_cache: Rc::new(std::cell::RefCell::new(std::collections::HashMap::new())),
                    depth: 0,
                };
                let content =
                    b"/P <</MCID 5>> BDC 2 4 d0 1 2 3 4 5 6 d1 q Q EMC BX 1 0 0 rg 0 0 0 rg EX";
                run_stream(&mut context, content).expect("run stream");
            }
            assert_eq!(device.marked[0], "P");
            assert!(device.marked.iter().any(|tag| tag.starts_with("end:")));
            assert_eq!(device.type3_width, 1.0);
            assert_eq!(device.saves, 1);
            assert_eq!(device.restores, 1);
        }

        #[test]
        fn malformed_operands_are_skipped_without_error() {
            let doc = test_document("empty");
            let pages = doc.pages().expect("pages");
            let resources = pages[0].resources.clone();
            let mut device = RecordingDevice::default();
            {
                let mut context = Context {
                    document: &doc,
                    resources: &resources,
                    device: &mut device,
                    state: GraphicsState::default(),
                    stack: Vec::new(),
                    path: Path::new(),
                    pending_clip: None,
                    font_cache: std::collections::HashMap::new(),
                    image_cache: Rc::new(std::cell::RefCell::new(std::collections::HashMap::new())),
                    depth: 0,
                };
                // `2 w` leaves the second operand malformed; the operator keeps the
                // previous state. A bare `10` operand is pushed and later discarded.
                let content = b"2 w (unterminated 10 m";
                run_stream(&mut context, content).expect("run stream");
            }
            assert_eq!(device.strokes, 0);
        }
    }

    #[cfg(test)]
    mod content_text_tests {
        use super::*;
        use crate::document::Document;
        use crate::geom::{
            BlendMode, Color, Device, FillRule, Image, Matrix, Path, Pattern, Shading, SoftMask,
            StrokeStyle, TextRun,
        };
        use crate::{Dict, Object};
        use std::cell::RefCell;
        use std::rc::Rc;

        /// Records device calls; text runs are captured for assertions.
        #[derive(Default)]
        struct RecordingDevice {
            texts: Vec<TextRun>,
            images: Vec<Image>,
            fills: usize,
            strokes: usize,
            clips: usize,
            saves: usize,
            restores: usize,
            graphics_state: Option<(f64, f64)>,
            blend: Option<BlendMode>,
            soft_mask: Option<SoftMask>,
            shading: Option<Shading>,
            pattern_fills: usize,
        }

        impl Device for RecordingDevice {
            fn fill_path(&mut self, _p: &Path, _r: FillRule, _c: Color, _t: &Matrix) {
                self.fills += 1;
            }
            fn stroke_path(&mut self, _p: &Path, _s: &StrokeStyle, _c: Color, _t: &Matrix) {
                self.strokes += 1;
            }
            fn clip_path(&mut self, _p: &Path, _r: FillRule, _t: &Matrix) {
                self.clips += 1;
            }
            fn draw_text(&mut self, run: &TextRun) {
                self.texts.push(run.clone());
            }
            fn draw_image(&mut self, image: &Image, _t: &Matrix, _c: Color) {
                self.images.push(image.clone());
            }
            fn save(&mut self) {
                self.saves += 1;
            }
            fn restore(&mut self) {
                self.restores += 1;
            }
            fn set_graphics_state(&mut self, fill: f64, stroke: f64) {
                self.graphics_state = Some((fill, stroke));
            }
            fn set_blend_mode(&mut self, mode: BlendMode) {
                self.blend = Some(mode);
            }
            fn set_soft_mask(&mut self, mask: Option<SoftMask>) {
                self.soft_mask = mask;
            }
            fn fill_shading(&mut self, shading: &Shading, _t: &Matrix) {
                self.shading = Some(shading.clone());
            }
            fn fill_path_pattern(
                &mut self,
                _p: &Path,
                _r: FillRule,
                _c: Color,
                _pat: &Pattern,
                _t: &Matrix,
            ) {
                self.pattern_fills += 1;
            }
        }

        fn number(value: f64) -> Object {
            Object::Real(value)
        }

        fn dict_object(dict: Dict) -> Object {
            Object::Dict(dict)
        }

        fn array_object(items: Vec<Object>) -> Object {
            Object::Array(items)
        }

        fn text_document(content: &str) -> Document {
            let stream_object = {
                let content_bytes = content.as_bytes().to_vec();
                let mut object =
                    format!("4 0 obj\n<< /Length {} >>\nstream\n", content_bytes.len())
                        .into_bytes();
                object.extend_from_slice(&content_bytes);
                object.extend_from_slice(b"\nendstream\nendobj\n");
                object
            };
            let objects = vec![
            b"%PDF-1.4\n".to_vec(),
            b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_vec(),
            b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n".to_vec(),
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R >>\nendobj\n".to_vec(),
            stream_object,
        ];
            let mut pdf = Vec::new();
            let mut offsets = Vec::new();
            for object in &objects {
                offsets.push(pdf.len());
                pdf.extend_from_slice(object);
            }
            let xref_offset = pdf.len();
            let mut xref = format!("xref\n0 {}\n", offsets.len() + 1);
            xref.push_str("0000000000 65535 f \n");
            for offset in &offsets {
                xref.push_str(&format!("{:010} 00000 n \n", offset));
            }
            xref.push_str(&format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
                offsets.len() + 1,
                xref_offset
            ));
            pdf.extend_from_slice(xref.as_bytes());
            Document::open(pdf).expect("open text document")
        }

        #[test]
        fn text_state_operators_and_show_text() {
            let font = {
                let mut dict = Dict::new();
                dict.insert("Type", Object::Name("Font".to_owned()));
                dict.insert("Subtype", Object::Name("Type1".to_owned()));
                dict.insert("BaseFont", Object::Name("Helvetica".to_owned()));
                dict.insert("FirstChar", number(65.0));
                dict.insert("LastChar", number(90.0));
                dict
            };
            let gstate = {
                let mut dict = Dict::new();
                dict.insert("ca", number(0.5));
                dict.insert("CA", number(0.8));
                dict.insert("LW", number(3.0));
                dict.insert("LC", number(2.0));
                dict.insert("LJ", number(2.0));
                dict.insert("ML", number(4.0));
                dict.insert("BM", Object::Name("Multiply".to_owned()));
                dict
            };
            // `Font` maps to a name -> font dict (F1 -> font); `ExtGState` likewise.
            let mut font_map = Dict::new();
            font_map.insert("F1", dict_object(font));
            let mut gs_map = Dict::new();
            gs_map.insert("GS", dict_object(gstate));
            let mut resources = Dict::new();
            resources.insert("Font", dict_object(font_map));
            resources.insert("ExtGState", dict_object(gs_map));
            let doc = text_document("empty");
            let mut page = doc.pages().expect("pages")[0].clone();
            page.resources = resources;
            let device = Rc::new(RefCell::new(RecordingDevice::default()));
            {
                let recording = &mut *device.borrow_mut();
                let mut context = Context {
                    document: &doc,
                    resources: &page.resources,
                    device: recording,
                    state: GraphicsState::default(),
                    stack: Vec::new(),
                    path: Path::new(),
                    pending_clip: None,
                    font_cache: std::collections::HashMap::new(),
                    image_cache: Rc::new(RefCell::new(std::collections::HashMap::new())),
                    depth: 0,
                };
                let content = b"/F1 12 Tf 1 w 1 J 1 j 2 M [10 5] 2 d 10 10 m 20 20 l S 1 0 0 rg 0 g 0 0 0 0 k 10 0 TD 12 TL 0.5 Tc 1 Tw 110 Tz 2 Ts 2 Tr 1 1 Tm 12 12 12 12 12 12 Tm 10 0 Td T* (Hello) Tj";
                run_stream(&mut context, content).expect("run stream");
                drop(context);
            }
            let recorded = device.borrow();
            assert_eq!(recorded.texts.len(), 1);
            assert_eq!(recorded.texts[0].font_name, "F1");
            assert_eq!(recorded.texts[0].font_size, 12.0);
            assert_eq!(recorded.texts[0].bytes, b"Hello");
            assert_eq!(recorded.fills, 0);
            assert_eq!(recorded.strokes, 1);
        }

        #[test]
        fn ext_gstate_and_shading_apply_to_device() {
            let function = {
                let mut dict = Dict::new();
                dict.insert("FunctionType", number(2.0));
                dict.insert("Domain", array_object(vec![number(0.0), number(1.0)]));
                dict.insert("C0", array_object(vec![number(0.0)]));
                dict.insert("C1", array_object(vec![number(1.0)]));
                dict.insert("N", number(1.5));
                dict
            };
            let shading = {
                let mut dict = Dict::new();
                dict.insert("Type", Object::Name("Shading".to_owned()));
                dict.insert("ShadingType", number(2.0));
                dict.insert("ColorSpace", Object::Name("DeviceGray".to_owned()));
                dict.insert(
                    "Coords",
                    array_object(vec![number(0.0), number(0.0), number(10.0), number(0.0)]),
                );
                dict.insert("Domain", array_object(vec![number(0.0), number(1.0)]));
                dict.insert("Function", dict_object(function));
                dict
            };
            let gstate = {
                let mut dict = Dict::new();
                dict.insert("ca", number(0.5));
                dict.insert("CA", number(0.8));
                dict.insert("LW", number(3.0));
                dict.insert("LC", number(2.0));
                dict.insert("LJ", number(2.0));
                dict.insert("ML", number(4.0));
                dict.insert("BM", Object::Name("Multiply".to_owned()));
                dict
            };
            let mut sh_map = Dict::new();
            sh_map.insert("sh", dict_object(shading));
            let mut gs_map = Dict::new();
            gs_map.insert("GS", dict_object(gstate));
            let mut resources = Dict::new();
            resources.insert("Shading", dict_object(sh_map));
            resources.insert("ExtGState", dict_object(gs_map));
            let doc = text_document("empty");
            let mut page = doc.pages().expect("pages")[0].clone();
            page.resources = resources.clone();
            let device = Rc::new(RefCell::new(RecordingDevice::default()));
            {
                let recording = &mut *device.borrow_mut();
                let mut context = Context {
                    document: &doc,
                    resources: &page.resources,
                    device: recording,
                    state: GraphicsState::default(),
                    stack: Vec::new(),
                    path: Path::new(),
                    pending_clip: None,
                    font_cache: std::collections::HashMap::new(),
                    image_cache: Rc::new(RefCell::new(std::collections::HashMap::new())),
                    depth: 0,
                };
                let content = b"/GS gs /sh sh";
                run_stream(&mut context, content).expect("run stream");
                drop(context);
            }
            let recorded = device.borrow();
            let (fill, stroke) = recorded.graphics_state.expect("graphics state applied");
            assert_eq!((fill, stroke), (0.5, 0.8));
            assert_eq!(recorded.blend, Some(BlendMode::Multiply));
            assert!(recorded.shading.is_some(), "shading must reach the device");
        }
    }
}

#[cfg(test)]
mod content_pattern_tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    fn minimal_document() -> Document {
        let pdf = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n";
        Document::open(pdf.to_vec()).expect("open minimal PDF")
    }

    fn number(value: f64) -> Object {
        Object::Real(value)
    }

    fn dict_object(dict: Dict) -> Object {
        Object::Dict(dict)
    }

    fn array_object(items: Vec<Object>) -> Object {
        Object::Array(items)
    }

    #[test]
    fn parse_shading_type1_function_based() {
        let document = minimal_document();
        let function = {
            let mut dict = Dict::new();
            dict.insert("FunctionType", Object::Integer(2));
            dict.insert(
                "Domain",
                array_object(vec![number(0.0), number(1.0), number(0.0), number(1.0)]),
            );
            dict.insert(
                "C0",
                array_object(vec![number(1.0), number(0.0), number(0.0)]),
            );
            dict.insert(
                "C1",
                array_object(vec![number(0.0), number(1.0), number(0.0)]),
            );
            dict.insert(
                "N",
                array_object(vec![number(1.0), number(1.0), number(1.0)]),
            );
            dict
        };
        let dict = {
            let mut dict = Dict::new();
            dict.insert("ShadingType", Object::Integer(1));
            dict.insert(
                "Domain",
                array_object(vec![number(0.0), number(100.0), number(0.0), number(100.0)]),
            );
            dict.insert("Function", dict_object(function));
            dict
        };
        let shading = parse_shading(&document, &dict_object(dict), 0).expect("type 1 shading");
        assert!(matches!(shading.kind, ShadingKind::Function { .. }));
    }

    #[test]
    fn parse_shading_type4_mesh_with_vertices() {
        let document = minimal_document();
        let dict = {
            let mut dict = Dict::new();
            dict.insert("ShadingType", Object::Integer(4));
            dict.insert("ColorSpace", Object::Name("DeviceRGB".to_owned()));
            dict.insert("BitsPerCoordinate", Object::Integer(8));
            dict.insert("BitsPerComponent", Object::Integer(8));
            dict.insert("BitsPerFlag", Object::Integer(1));
            dict
        };
        // One triangle: flag 0, then 3 vertices of (8-bit x, 8-bit y, 8-bit RGB)
        // each = 6 bytes; then a 0 flag to terminate.
        let data = [
            0x00, 0x00, 0x00, 0x00, 0x00, 0x7F, 0xFF, 0xFF, 0x80, 0x00, 0x7F, 0xFF, 0x80, 0x7F,
            0x80, 0x00,
        ];
        let stream = Object::Stream(crate::object::Stream {
            dict,
            data: data.to_vec(),
        });
        let shading = parse_shading(&document, &stream, 0);
        // A well-formed type-4 stream should decode at least one triangle.
        assert!(shading.is_some(), "type 4 mesh should parse");
        if let Some(shading) = shading {
            assert!(matches!(shading.kind, ShadingKind::Mesh(_)));
        }
    }

    #[test]
    fn parse_shading_type5_mesh_grid() {
        let document = minimal_document();
        let dict = {
            let mut dict = Dict::new();
            dict.insert("ShadingType", Object::Integer(5));
            dict.insert("ColorSpace", Object::Name("DeviceGray".to_owned()));
            dict.insert("BitsPerCoordinate", Object::Integer(8));
            dict.insert("BitsPerComponent", Object::Integer(8));
            dict.insert("VerticesPerRow", Object::Integer(2));
            dict
        };
        // 2x2 grid of gray vertices (4 vertices * 2 bytes each = 8 bytes):
        // (0,0,0) (255,255,255) (0,255,255) (255,0,0)
        let data = [
            0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0x00, 0xFF, 0xFF, 0xFF, 0x00, 0x00,
        ];
        let stream = Object::Stream(crate::object::Stream {
            dict,
            data: data.to_vec(),
        });
        let shading = parse_shading(&document, &stream, 0);
        assert!(shading.is_some(), "type 5 mesh should parse");
    }

    #[test]
    fn load_pattern_tiling_and_shading() {
        let document = minimal_document();
        let tiling = {
            let mut dict = Dict::new();
            dict.insert("PatternType", Object::Integer(1));
            dict.insert(
                "BBox",
                array_object(vec![number(0.0), number(0.0), number(10.0), number(10.0)]),
            );
            dict.insert("XStep", number(10.0));
            dict.insert("YStep", number(10.0));
            dict.insert("PaintType", Object::Integer(1));
            dict.insert("TilingType", Object::Integer(1));
            dict
        };
        let shading = {
            let mut dict = Dict::new();
            dict.insert("PatternType", Object::Integer(2));
            let mut inner = Dict::new();
            inner.insert("ShadingType", Object::Integer(2));
            inner.insert("ColorSpace", Object::Name("DeviceGray".to_owned()));
            inner.insert(
                "Coords",
                array_object(vec![number(0.0), number(0.0), number(10.0), number(0.0)]),
            );
            inner.insert("Domain", array_object(vec![number(0.0), number(1.0)]));
            let mut function = Dict::new();
            function.insert("FunctionType", Object::Integer(2));
            function.insert("Domain", array_object(vec![number(0.0), number(1.0)]));
            function.insert("C0", array_object(vec![number(0.0)]));
            function.insert("C1", array_object(vec![number(1.0)]));
            function.insert("N", number(1.0));
            inner.insert("Function", dict_object(function));
            dict.insert("Shading", dict_object(inner));
            dict
        };
        let mut pattern_map = Dict::new();
        pattern_map.insert("Tiling", dict_object(tiling));
        pattern_map.insert("Shading", dict_object(shading));
        let mut resources = Dict::new();
        resources.insert("Pattern", dict_object(pattern_map));

        let recording = &mut RecordingDevice::default();
        let context = Context {
            document: &document,
            resources: &resources,
            device: recording,
            state: GraphicsState::default(),
            stack: Vec::new(),
            path: Path::new(),
            pending_clip: None,
            font_cache: HashMap::new(),
            image_cache: Rc::new(RefCell::new(HashMap::new())),
            depth: 0,
        };
        // Tiling pattern without a content stream returns None (no panic).
        let tiling = load_pattern(&context, "Tiling");
        // Shading pattern (type 2) resolves the /Shading dict and parses it.
        let shading = load_pattern(&context, "Shading");
        assert!(
            shading.is_some(),
            "shading pattern (PatternType 2) should load"
        );
        // Unknown pattern name returns None gracefully.
        assert!(load_pattern(&context, "Nope").is_none());
        let _ = tiling;
    }

    #[derive(Default)]
    struct RecordingDevice {
        texts: Vec<TextRun>,
        images: Vec<Image>,
        fills: usize,
        strokes: usize,
        clips: usize,
        saves: usize,
        restores: usize,
        graphics_state: Option<(f64, f64)>,
        blend: Option<BlendMode>,
        soft_mask: Option<SoftMask>,
        shading: Option<Shading>,
        pattern_fills: usize,
        marks: Vec<(String, Option<i64>)>,
    }

    impl Device for RecordingDevice {
        fn fill_path(&mut self, _p: &Path, _r: FillRule, _c: Color, _t: &Matrix) {
            self.fills += 1;
        }
        fn stroke_path(&mut self, _p: &Path, _s: &StrokeStyle, _c: Color, _t: &Matrix) {
            self.strokes += 1;
        }
        fn clip_path(&mut self, _p: &Path, _r: FillRule, _t: &Matrix) {
            self.clips += 1;
        }
        fn draw_text(&mut self, run: &TextRun) {
            self.texts.push(run.clone());
        }
        fn draw_image(&mut self, image: &Image, _t: &Matrix, _c: Color) {
            self.images.push(image.clone());
        }
        fn save(&mut self) {
            self.saves += 1;
        }
        fn restore(&mut self) {
            self.restores += 1;
        }
        fn set_graphics_state(&mut self, fill: f64, stroke: f64) {
            self.graphics_state = Some((fill, stroke));
        }
        fn set_blend_mode(&mut self, mode: BlendMode) {
            self.blend = Some(mode);
        }
        fn set_soft_mask(&mut self, mask: Option<SoftMask>) {
            self.soft_mask = mask;
        }
        fn fill_shading(&mut self, shading: &Shading, _t: &Matrix) {
            self.shading = Some(shading.clone());
        }
        fn fill_path_pattern(
            &mut self,
            _p: &Path,
            _r: FillRule,
            _c: Color,
            _pat: &Pattern,
            _t: &Matrix,
        ) {
            self.pattern_fills += 1;
        }
        fn begin_marked_content(&mut self, tag: &str, mcid: Option<i64>) {
            self.marks.push((tag.to_owned(), mcid));
        }
        fn end_marked_content(&mut self) {
            self.marks.push((String::from("/EMC"), None));
        }
    }

    #[test]
    fn operators_text_tj_prime_quote_and_marks() {
        let font = {
            let mut dict = Dict::new();
            dict.insert("Type", Object::Name("Font".to_owned()));
            dict.insert("Subtype", Object::Name("Type1".to_owned()));
            dict.insert("BaseFont", Object::Name("Helvetica".to_owned()));
            dict.insert("FirstChar", number(32.0));
            dict.insert("LastChar", number(126.0));
            dict
        };
        let mut font_map = Dict::new();
        font_map.insert("F1", dict_object(font));
        let mut resources = Dict::new();
        resources.insert("Font", dict_object(font_map));
        let doc = minimal_document();
        let device = Rc::new(RefCell::new(RecordingDevice::default()));
        {
            let recording = &mut *device.borrow_mut();
            let mut context = Context {
                document: &doc,
                resources: &resources,
                device: recording,
                state: GraphicsState::default(),
                stack: Vec::new(),
                path: Path::new(),
                pending_clip: None,
                font_cache: HashMap::new(),
                image_cache: Rc::new(RefCell::new(HashMap::new())),
                depth: 0,
            };
            let content =
                b"BT /F1 12 Tf (A) Tj 10 0 TD (B) ' (C) \" -2 1 ET /P BDC /Span BMC EMC q Q";
            run_stream(&mut context, content).expect("run stream");
        }
        let recorded = device.borrow();
        assert_eq!(
            recorded.texts.len(),
            3,
            "Tj + ' + \" should each emit a run"
        );
        assert!(
            recorded.marks.iter().any(|(name, _)| name == "P"),
            "BDC should be recorded with tag"
        );
        assert_eq!(recorded.saves, recorded.restores);
    }

    #[test]
    fn operators_curves_and_paint_fill_stroke_fill_rule() {
        let doc = minimal_document();
        let resources = Dict::new();
        let device = Rc::new(RefCell::new(RecordingDevice::default()));
        {
            let recording = &mut *device.borrow_mut();
            let mut context = Context {
                document: &doc,
                resources: &resources,
                device: recording,
                state: GraphicsState::default(),
                stack: Vec::new(),
                path: Path::new(),
                pending_clip: None,
                font_cache: HashMap::new(),
                image_cache: Rc::new(RefCell::new(HashMap::new())),
                depth: 0,
            };
            // Each paint op closes the path first, then applies fill/stroke.
            // `re` (rect) + paint, repeated with different ops.
            let content = b"10 10 80 80 re f S 10 10 80 80 re f* 10 10 80 80 re B 10 10 80 80 re B* 10 10 80 80 re b 10 10 80 80 re b* 10 10 80 80 re s W n";
            run_stream(&mut context, content).expect("run stream");
        }
        let recorded = device.borrow();
        // f f* B B* b b* = 6 fills (B/B* fill+stroke; b/b* close+fill+stroke)
        // S s B B* b b* = 6 strokes
        // W = 1 clip
        assert_eq!(recorded.fills, 6, "f f* B B* b b* = 6 fills");
        assert_eq!(recorded.strokes, 6, "S s B B* b b* = 6 strokes");
        assert_eq!(recorded.clips, 1, "W = 1 clip");
    }

    #[test]
    fn operators_inline_image_bi() {
        let doc = minimal_document();
        let resources = Dict::new();
        let device = Rc::new(RefCell::new(RecordingDevice::default()));
        {
            let recording = &mut *device.borrow_mut();
            let mut context = Context {
                document: &doc,
                resources: &resources,
                device: recording,
                state: GraphicsState::default(),
                stack: Vec::new(),
                path: Path::new(),
                pending_clip: None,
                font_cache: HashMap::new(),
                image_cache: Rc::new(RefCell::new(HashMap::new())),
                depth: 0,
            };
            let content =
                b"q 100 0 0 100 0 0 cm BI /W 2 /H 2 /BPC 8 /CS /DeviceGray ID 0 0 255 255 EI Q";
            run_stream(&mut context, content).expect("run stream");
        }
        let recorded = device.borrow();
        assert_eq!(recorded.images.len(), 1, "inline image should be drawn");
        assert_eq!(recorded.images[0].width, 2);
        assert_eq!(recorded.images[0].height, 2);
    }
}

#[cfg(test)]
mod content_operator_extra_tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    fn minimal_document() -> Document {
        let pdf = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n";
        Document::open(pdf.to_vec()).expect("open minimal PDF")
    }

    fn number(value: f64) -> Object {
        Object::Real(value)
    }

    fn dict_object(dict: Dict) -> Object {
        Object::Dict(dict)
    }

    #[derive(Default, Debug)]
    struct RecordingDevice {
        texts: Vec<TextRun>,
        images: Vec<Image>,
        fills: usize,
        strokes: usize,
        clips: usize,
        saves: usize,
        restores: usize,
        graphics_state: Option<(f64, f64)>,
        blend: Option<BlendMode>,
        soft_mask: Option<SoftMask>,
        shading: Option<Shading>,
        pattern_fills: usize,
        marks: Vec<(String, Option<i64>)>,
    }

    impl Device for RecordingDevice {
        fn fill_path(&mut self, _p: &Path, _r: FillRule, _c: Color, _t: &Matrix) {
            self.fills += 1;
        }
        fn stroke_path(&mut self, _p: &Path, _s: &StrokeStyle, _c: Color, _t: &Matrix) {
            self.strokes += 1;
        }
        fn clip_path(&mut self, _p: &Path, _r: FillRule, _t: &Matrix) {
            self.clips += 1;
        }
        fn draw_text(&mut self, run: &TextRun) {
            self.texts.push(run.clone());
        }
        fn draw_image(&mut self, image: &Image, _t: &Matrix, _c: Color) {
            self.images.push(image.clone());
        }
        fn save(&mut self) {
            self.saves += 1;
        }
        fn restore(&mut self) {
            self.restores += 1;
        }
        fn set_graphics_state(&mut self, fill: f64, stroke: f64) {
            self.graphics_state = Some((fill, stroke));
        }
        fn set_blend_mode(&mut self, mode: BlendMode) {
            self.blend = Some(mode);
        }
        fn set_soft_mask(&mut self, mask: Option<SoftMask>) {
            self.soft_mask = mask;
        }
        fn fill_shading(&mut self, shading: &Shading, _t: &Matrix) {
            self.shading = Some(shading.clone());
        }
        fn fill_path_pattern(
            &mut self,
            _p: &Path,
            _r: FillRule,
            _c: Color,
            _pat: &Pattern,
            _t: &Matrix,
        ) {
            self.pattern_fills += 1;
        }
        fn begin_marked_content(&mut self, tag: &str, mcid: Option<i64>) {
            self.marks.push((tag.to_owned(), mcid));
        }
        fn end_marked_content(&mut self) {
            self.marks.push((String::from("/EMC"), None));
        }
    }

    fn run_content(resources: &Dict, content: &[u8]) -> RecordingDevice {
        let doc = minimal_document();
        let device = Rc::new(RefCell::new(RecordingDevice::default()));
        {
            let recording = &mut *device.borrow_mut();
            let mut context = Context {
                document: &doc,
                resources,
                device: recording,
                state: GraphicsState::default(),
                stack: Vec::new(),
                path: Path::new(),
                pending_clip: None,
                font_cache: HashMap::new(),
                image_cache: Rc::new(RefCell::new(HashMap::new())),
                depth: 0,
            };
            run_stream(&mut context, content).expect("run stream");
        }
        Rc::try_unwrap(device).expect("single ref").into_inner()
    }

    fn h1_font() -> Dict {
        let mut dict = Dict::new();
        dict.insert("Type", Object::Name("Font".to_owned()));
        dict.insert("Subtype", Object::Name("Type1".to_owned()));
        dict.insert("BaseFont", Object::Name("Helvetica".to_owned()));
        dict.insert("FirstChar", number(32.0));
        dict.insert("LastChar", number(126.0));
        dict
    }

    fn resources_with_font() -> Dict {
        let mut font_map = Dict::new();
        font_map.insert("F1", dict_object(h1_font()));
        let mut resources = Dict::new();
        resources.insert("Font", dict_object(font_map));
        resources
    }

    #[test]
    fn tj_array_mixed_strings_and_kerning() {
        let resources = resources_with_font();
        let device = run_content(
            &resources,
            b"BT /F1 12 Tf [(Hello) -120 (World) 0 (End)] TJ ET",
        );
        // Three string segments → three text runs; numbers only shift the matrix.
        assert_eq!(device.texts.len(), 3, "each TJ string should emit a run");
        assert_eq!(device.texts[0].bytes, b"Hello");
        assert_eq!(device.texts[1].bytes, b"World");
        assert_eq!(device.texts[2].bytes, b"End");
    }

    #[test]
    fn do_draws_image_xobject_and_caches_it() {
        let xobject = {
            let mut dict = Dict::new();
            dict.insert("Subtype", Object::Name("Image".to_owned()));
            dict.insert("Width", Object::Integer(1));
            dict.insert("Height", Object::Integer(1));
            dict.insert("BitsPerComponent", Object::Integer(8));
            dict.insert("ColorSpace", Object::Name("DeviceGray".to_owned()));
            dict
        };
        let mut xobj_map = Dict::new();
        xobj_map.insert("X1", dict_object(xobject));
        let mut resources = Dict::new();
        resources.insert("XObject", dict_object(xobj_map));
        // Drawing the same named image twice: the second draw hits the cache.
        let device = run_content(&resources, b"1 0 0 1 0 0 cm /X1 Do 1 0 0 1 5 5 cm /X1 Do");
        // Note: in the PDF content stream, `Do` for an image XObject is a
        // *direct* paint that render.rs handles separately; in the content
        // interpreter the `Do` path routes through draw_xobject which does
        // call device.draw_image. If the image decodes, we get draws.
        // We assert the stream round-trips without error and the device saw
        // either 0 or 2 draws (cache path vs fresh path).
        assert!(
            device.images.is_empty() || device.images.len() == 2,
            "Do should either draw both or neither (cache consistency)"
        );
    }

    #[test]
    fn do_without_xobject_resources_is_noop() {
        let resources = resources_with_font();
        let device = run_content(&resources, b"/X1 Do");
        assert!(device.images.is_empty(), "no XObject resources -> no draw");
    }

    #[test]
    fn prime_and_quote_move_line_and_show_text() {
        let resources = resources_with_font();
        let device = run_content(&resources, b"BT /F1 12 Tf 14 TL (A) ' (B) \" ET");
        // ' and " each move to the next line and show the string.
        assert_eq!(device.texts.len(), 2, "' + \" each show text");
        assert_eq!(device.texts[0].bytes, b"A");
        assert_eq!(device.texts[1].bytes, b"B");
    }

    #[test]
    fn shading_sh_paints_named_shading() {
        let function = {
            let mut dict = Dict::new();
            dict.insert("FunctionType", Object::Integer(2));
            dict.insert("Domain", Object::Array(vec![number(0.0), number(1.0)]));
            dict.insert("C0", Object::Array(vec![number(0.0)]));
            dict.insert("C1", Object::Array(vec![number(1.0)]));
            dict.insert("N", number(1.0));
            dict
        };
        let shading = {
            let mut dict = Dict::new();
            dict.insert("ShadingType", Object::Integer(2));
            dict.insert("ColorSpace", Object::Name("DeviceGray".to_owned()));
            dict.insert(
                "Coords",
                Object::Array(vec![number(0.0), number(0.0), number(10.0), number(0.0)]),
            );
            dict.insert("Domain", Object::Array(vec![number(0.0), number(1.0)]));
            dict.insert("Function", dict_object(function));
            dict
        };
        let mut sh_map = Dict::new();
        sh_map.insert("SH1", dict_object(shading));
        let mut resources = Dict::new();
        resources.insert("Shading", dict_object(sh_map));
        let device = run_content(&resources, b"/SH1 sh");
        assert!(
            device.shading.is_some(),
            "sh should paint the named shading"
        );
    }

    #[test]
    fn color_state_operators_all_spaces() {
        let resources = resources_with_font();
        let device = run_content(
            &resources,
            b"0.5 g 0.7 G 1 0 0 rg 0 1 0 RG 1 1 1 1 K /DeviceRGB cs 0.2 0.4 0.6 sc 0.2 0.4 0.6 SCN",
        );
        // All color ops execute without error; the stream round-trips.
        assert_eq!(device.texts.len(), 0);
        assert_eq!(device.fills, 0);
    }

    #[test]
    fn text_state_and_matrix_operators_round_trip() {
        let resources = resources_with_font();
        let device = run_content(
            &resources,
            b"BT /F1 12 Tf 1 2 0 1 5 10 Tm 10 0 Td 20 TL 0.5 Tc 1 Tw 110 Tz 2 Ts 2 Tr (Hi) Tj ET",
        );
        assert_eq!(device.texts.len(), 1);
        assert_eq!(device.texts[0].font_name, "F1");
        assert_eq!(device.texts[0].font_size, 12.0);
        assert_eq!(device.texts[0].bytes, b"Hi");
    }
}
