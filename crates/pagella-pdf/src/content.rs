//! Content-stream interpreter: converts page content operators into calls on
//! a [`Device`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::document::{Document, Page};
use crate::error::PdfError;
use crate::fonts::Font;
use crate::geom::{
    Color, Device, FillRule, Function, Image, LineCap, LineJoin, Matrix, Path, Shading,
    ShadingKind, StrokeStyle, TextRun,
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
    let mut map = Matrix::translate(x0, y0)
        .multiply(&Matrix::scale(rect_w / bbox_w, rect_h / bbox_h))
        .multiply(&Matrix::translate(-bx0, -by0));
    if let Some(form_matrix) = parse_matrix_value(document, stream.dict.get("Matrix")) {
        map = form_matrix.multiply(&map);
    }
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
        ColorSpaceKind::Other => None,
    }
}

fn color_space_kind(name: &str) -> ColorSpaceKind {
    match name {
        "DeviceGray" | "G" | "CalGray" => ColorSpaceKind::Gray,
        "DeviceRGB" | "RGB" | "CalRGB" => ColorSpaceKind::Rgb,
        "DeviceCMYK" | "CMYK" => ColorSpaceKind::Cmyk,
        _ => ColorSpaceKind::Other,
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
    let coords = dict
        .get("Coords")
        .map(|value| resolve_numbers(document, value))
        .unwrap_or_default();
    let function = parse_function(document, dict.get("Function")?, depth + 1)?;
    let domain_values = dict
        .get("Domain")
        .map(|value| resolve_numbers(document, value))
        .unwrap_or_default();
    let domain = if domain_values.len() >= 2 {
        [domain_values[0], domain_values[1]]
    } else {
        [0.0, 1.0]
    };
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
        function,
    })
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

fn parse_function(document: &Document, object: &Object, depth: usize) -> Option<Function> {
    if depth > 8 {
        return None;
    }
    let dict = match document.resolve(object) {
        Object::Dict(dict) => dict,
        Object::Stream(stream) => stream.dict,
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

fn handle_operator(
    operator: &str,
    operands: &mut Vec<Object>,
    context: &mut Context<'_>,
) -> Result<(), PdfError> {
    match operator {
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
                context.state.fill_color = Color::Gray(value);
            }
        }
        "G" => {
            if let Some(value) = pop_number(operands) {
                context.state.stroke_space = ColorSpaceKind::Gray;
                context.state.stroke_color = Color::Gray(value);
            }
        }
        "rg" => {
            if let Some(values) = take_numbers(operands, 3) {
                context.state.fill_space = ColorSpaceKind::Rgb;
                context.state.fill_color = Color::Rgb(values[0], values[1], values[2]);
            }
        }
        "RG" => {
            if let Some(values) = take_numbers(operands, 3) {
                context.state.stroke_space = ColorSpaceKind::Rgb;
                context.state.stroke_color = Color::Rgb(values[0], values[1], values[2]);
            }
        }
        "k" => {
            if let Some(values) = take_numbers(operands, 4) {
                context.state.fill_space = ColorSpaceKind::Cmyk;
                context.state.fill_color = Color::Cmyk(values[0], values[1], values[2], values[3]);
            }
        }
        "K" => {
            if let Some(values) = take_numbers(operands, 4) {
                context.state.stroke_space = ColorSpaceKind::Cmyk;
                context.state.stroke_color =
                    Color::Cmyk(values[0], values[1], values[2], values[3]);
            }
        }
        "cs" => {
            if let Some(Object::Name(name)) = operands.last() {
                context.state.fill_space = color_space_kind(name);
            }
        }
        "CS" => {
            if let Some(Object::Name(name)) = operands.last() {
                context.state.stroke_space = color_space_kind(name);
            }
        }
        "sc" | "scn" => {
            let components: Vec<f64> = operands.iter().filter_map(Object::as_f64).collect();
            if let Some(color) = set_color_components(context.state.fill_space, &components) {
                context.state.fill_color = color;
            }
        }
        "SC" | "SCN" => {
            let components: Vec<f64> = operands.iter().filter_map(Object::as_f64).collect();
            if let Some(color) = set_color_components(context.state.stroke_space, &components) {
                context.state.stroke_color = color;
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
                                let tx = -adjust / 1000.0
                                    * context.state.font_size
                                    * context.state.h_scale;
                                context.state.text_matrix =
                                    Matrix::translate(tx, 0.0).multiply(&context.state.text_matrix);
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
        context.device.fill_path(
            &context.path,
            rule,
            context.state.fill_color,
            &context.state.ctm,
        );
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
        context.device.stroke_path(
            &context.path,
            &style,
            context.state.stroke_color,
            &context.state.ctm,
        );
    }
    if let Some(rule) = context.pending_clip.take() {
        let clip_path = context.path.clone();
        context
            .device
            .clip_path(&clip_path, rule, &context.state.ctm);
    }
    context.path = Path::new();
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
    let fill_alpha = context.state.fill_alpha;
    let stroke_alpha = context.state.stroke_alpha;
    context.device.set_graphics_state(fill_alpha, stroke_alpha);
}

fn show_text(context: &mut Context<'_>, bytes: &[u8]) {
    let Some(font) = context.state.font.clone() else {
        return;
    };
    let codes = font.decode_codes(bytes);
    let mut advance = 0.0;
    for &code in &codes {
        let width = font.width(code);
        let mut spacing = context.state.char_spacing;
        if code == 32 && !font.is_cid {
            spacing += context.state.word_spacing;
        }
        advance += (width / 1000.0 * context.state.font_size + spacing) * context.state.h_scale;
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
                offset += font.width(code) + spacing * 1000.0 / context.state.font_size;
            }
        }
        context.state.text_matrix =
            Matrix::translate(advance, 0.0).multiply(&context.state.text_matrix);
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

    context.state.text_matrix =
        Matrix::translate(advance, 0.0).multiply(&context.state.text_matrix);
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
