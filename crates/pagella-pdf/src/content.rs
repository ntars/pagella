//! Content-stream interpreter: converts page content operators into calls on
//! a [`Device`].

use std::collections::HashMap;

use crate::document::{Document, Page};
use crate::error::PdfError;
use crate::fonts::Font;
use crate::geom::{
    Color, Device, FillRule, Image, LineCap, LineJoin, Matrix, Path, StrokeStyle, TextRun,
};
use crate::lexer::{Lexer, Token};
use crate::object::{Dict, Object};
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

struct Context<'a> {
    document: &'a Document,
    resources: &'a Dict,
    device: &'a mut dyn Device,
    state: GraphicsState,
    stack: Vec<GraphicsState>,
    path: Path,
    pending_clip: Option<(Path, FillRule)>,
    font_cache: HashMap<String, Option<Font>>,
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
            }
        }
        "Q" => {
            if let Some(state) = context.stack.pop() {
                context.state = state;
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
            context.pending_clip = Some((context.path.clone(), FillRule::NonZero));
        }
        "W*" => {
            context.pending_clip = Some((context.path.clone(), FillRule::EvenOdd));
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
    if let Some((clip_path, rule)) = context.pending_clip.take() {
        context
            .device
            .clip_path(&clip_path, rule, &context.state.ctm);
    }
    context.path = Path::new();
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
                        let mut nested = Context {
                            document: context.document,
                            resources: &resources,
                            device: &mut *context.device,
                            state: nested_state,
                            stack: Vec::new(),
                            path: Path::new(),
                            pending_clip: None,
                            font_cache: HashMap::new(),
                            depth: context.depth + 1,
                        };
                        let _ = run_stream(&mut nested, stream);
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
    let Object::Stream(stream) = context.document.resolve(reference) else {
        return;
    };
    match stream.dict.get_name("Subtype").unwrap_or_default() {
        "Image" => {
            if let Some(image) = crate::images::decode_image(
                context.document,
                &stream.dict,
                &stream.data,
                Some(context.resources),
            ) {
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
            let mut nested = Context {
                document: context.document,
                resources: &resources,
                device: &mut *context.device,
                state: nested_state,
                stack: Vec::new(),
                path: Path::new(),
                pending_clip: None,
                font_cache: HashMap::new(),
                depth: context.depth + 1,
            };
            let _ = run_stream(&mut nested, &content);
        }
        _ => {}
    }
}
