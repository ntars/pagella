//! Glyph rendering for text runs using `ttf-parser` outlines.

use std::collections::HashMap;
use std::rc::Rc;

use pagella_pdf::fonts::{Font, ProgramKind};
use pagella_pdf::geom::{Color, FillRule, Matrix, Path, StrokeStyle, TextRun};
use ttf_parser::{Face, GlyphId, OutlineBuilder};

use crate::canvas::{Canvas, flatten_path, stroke_subpaths};
use crate::type1::{self, Type1Font};

/// Renders a text run onto `canvas` using `base` as the page transform.
pub fn render_text(
    canvas: &mut Canvas,
    base: &Matrix,
    run: &TextRun,
    type1_cache: &mut HashMap<usize, Rc<Type1Font>>,
) {
    let Some(font) = run.font.as_ref() else {
        return;
    };
    let Some(program) = font.program.as_ref() else {
        return;
    };
    if run.font_size.abs() < 1e-9 {
        return;
    }

    match font.program_kind {
        Some(ProgramKind::TrueType | ProgramKind::OpenType) => {
            render_with_data(canvas, base, run, font, program);
        }
        Some(ProgramKind::CffType1c | ProgramKind::CffCid) => {
            if let Some(wrapped) = wrap_cff(program) {
                render_with_data(canvas, base, run, font, &wrapped);
            }
        }
        Some(ProgramKind::Type1) => {
            let key = program.as_ptr() as usize;
            if let std::collections::hash_map::Entry::Vacant(entry) = type1_cache.entry(key) {
                if let Some(parsed) = type1::parse(program) {
                    entry.insert(Rc::new(parsed));
                }
            }
            if let Some(parsed) = type1_cache.get(&key) {
                render_type1(canvas, base, run, font, parsed);
            }
        }
        None => {}
    }
}

fn render_type1(
    canvas: &mut Canvas,
    base: &Matrix,
    run: &TextRun,
    font: &Font,
    parsed: &Type1Font,
) {
    let codes = font.decode_codes(&run.bytes);
    let mut offset = 0.0f64;
    for code in codes {
        let width = font.width(code);
        if let Some(name) = font.glyph_name_for_code(code) {
            let mut path = Path::new();
            type1::outline_glyph(parsed, &name, &mut path);
            if !path.is_empty() {
                let transform = Matrix::translate(offset, 0.0)
                    .multiply(&Matrix::scale(0.001, 0.001))
                    .multiply(&run.transform);
                paint_glyph(canvas, base, &path, &transform, run);
            }
        }
        let mut spacing = run.char_spacing;
        if code == 32 && !font.is_cid {
            spacing += run.word_spacing;
        }
        offset += width + spacing * 1000.0 / run.font_size;
    }
}

fn render_with_data(canvas: &mut Canvas, base: &Matrix, run: &TextRun, font: &Font, data: &[u8]) {
    let Ok(face) = Face::parse(data, 0) else {
        return;
    };
    let units_per_em = f64::from(face.units_per_em());
    if units_per_em <= 0.0 {
        return;
    }
    let glyph_scale = 1000.0 / units_per_em;
    let codes = font.decode_codes(&run.bytes);
    let mut offset = 0.0f64;

    for code in codes {
        let width = font.width(code);
        if let Some(gid) = glyph_id(font, &face, code) {
            let mut builder = PathBuilder {
                path: Path::new(),
                current: (0.0, 0.0),
                start: (0.0, 0.0),
                scale: glyph_scale,
            };
            if face.outline_glyph(GlyphId(gid), &mut builder).is_some() && !builder.path.is_empty()
            {
                let transform = Matrix::translate(offset, 0.0)
                    .multiply(&Matrix::scale(0.001, 0.001))
                    .multiply(&run.transform);
                paint_glyph(canvas, base, &builder.path, &transform, run);
            }
        }
        let mut spacing = run.char_spacing;
        if code == 32 && !font.is_cid {
            spacing += run.word_spacing;
        }
        offset += width + spacing * 1000.0 / run.font_size;
    }
}

fn paint_glyph(canvas: &mut Canvas, base: &Matrix, path: &Path, transform: &Matrix, run: &TextRun) {
    let full = transform.multiply(base);
    let subpaths = flatten_path(path, &full, 0.2);
    if subpaths.is_empty() {
        return;
    }
    let filled = matches!(run.render_mode, 0 | 2 | 4 | 6);
    let stroked = matches!(run.render_mode, 1 | 2 | 5 | 6);
    if filled {
        let polygons: Vec<Vec<(f64, f64)>> = subpaths
            .iter()
            .map(|subpath| subpath.points.clone())
            .collect();
        canvas.fill_polygons(&polygons, color_to_rgb(run.fill_color), FillRule::NonZero);
    }
    if stroked {
        let style = StrokeStyle {
            width: 30.0,
            ..StrokeStyle::default()
        };
        let scale = full.determinant().abs().sqrt();
        let polygons = stroke_subpaths(&subpaths, &style, scale);
        canvas.fill_polygons(&polygons, color_to_rgb(run.stroke_color), FillRule::NonZero);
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

fn glyph_id(font: &Font, face: &Face<'_>, code: u32) -> Option<u16> {
    let glyph_count = u32::from(face.number_of_glyphs());
    if font.is_cid {
        let gid = match &font.cid_to_gid {
            Some(map) => map.get(code as usize).copied()?,
            None => u16::try_from(code).ok()?,
        };
        return (u32::from(gid) < glyph_count).then_some(gid);
    }
    if let Some(name) = font.glyph_name_for_code(code) {
        if let Some(id) = face.glyph_index_by_name(&name) {
            return Some(id.0);
        }
    }
    if let Some(ch) = font.unicode_for_code(code) {
        if let Some(id) = face.glyph_index(ch) {
            return Some(id.0);
        }
        if (0..=0xFF).contains(&code) {
            if let Some(ch) = char::from_u32(0xF000 + code) {
                if let Some(id) = face.glyph_index(ch) {
                    return Some(id.0);
                }
            }
        }
    }
    if matches!(font.program_kind, Some(ProgramKind::CffType1c)) && code > 0 && code < glyph_count {
        return Some(code as u16);
    }
    None
}

/// Wraps bare CFF data into a minimal OpenType container so `ttf-parser` can
/// read its outlines.
pub fn wrap_cff(cff: &[u8]) -> Option<Vec<u8>> {
    let num_glyphs = cff_num_glyphs(cff)?;
    let units_per_em: u16 = 1000;
    let mut tables: Vec<([u8; 4], Vec<u8>)> = Vec::new();

    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[18..20].copy_from_slice(&units_per_em.to_be_bytes());
    tables.push((*b"head", head));

    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[34..36].copy_from_slice(&1u16.to_be_bytes());
    tables.push((*b"hhea", hhea));

    let mut maxp = vec![0u8; 6];
    maxp[0..4].copy_from_slice(&0x0000_5000u32.to_be_bytes());
    maxp[4..6].copy_from_slice(&(num_glyphs as u16).to_be_bytes());
    tables.push((*b"maxp", maxp));

    let mut hmtx = vec![0u8; 4];
    hmtx[0..2].copy_from_slice(&1000u16.to_be_bytes());
    tables.push((*b"hmtx", hmtx));

    let mut os2 = vec![0u8; 78];
    os2[0..2].copy_from_slice(&3u16.to_be_bytes());
    tables.push((*b"OS/2", os2));

    let mut post = vec![0u8; 32];
    post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());
    tables.push((*b"post", post));

    // Format-0 cmap with an empty glyph array (CID lookups bypass cmap).
    let mut cmap = vec![0u8; 12 + 518];
    cmap[2..4].copy_from_slice(&1u16.to_be_bytes());
    cmap[4..6].copy_from_slice(&3u16.to_be_bytes());
    cmap[6..8].copy_from_slice(&1u16.to_be_bytes());
    cmap[8..12].copy_from_slice(&12u32.to_be_bytes());
    cmap[14..16].copy_from_slice(&518u16.to_be_bytes());
    tables.push((*b"cmap", cmap));

    tables.push((*b"CFF ", cff.to_vec()));

    build_sfnt(tables)
}

fn build_sfnt(mut tables: Vec<([u8; 4], Vec<u8>)>) -> Option<Vec<u8>> {
    tables.sort_by_key(|table| table.0);
    let num_tables = u16::try_from(tables.len()).ok()?;
    let entry_selector = (u16::BITS - num_tables.leading_zeros() - 1) as u16;
    let search_range = (1u16 << entry_selector) * 16;
    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&num_tables.to_be_bytes());
    out.extend_from_slice(&search_range.to_be_bytes());
    out.extend_from_slice(&entry_selector.to_be_bytes());
    out.extend_from_slice(&(num_tables * 16 - search_range).to_be_bytes());

    let mut offset = 12usize + 16 * tables.len();
    for (tag, data) in &tables {
        let sum = if *tag == *b"head" { 0 } else { checksum(data) };
        out.extend_from_slice(tag);
        out.extend_from_slice(&sum.to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        offset += (data.len() + 3) & !3;
    }
    for (_, data) in &tables {
        out.extend_from_slice(data);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }
    Some(out)
}

fn checksum(data: &[u8]) -> u32 {
    let mut sum = 0u32;
    let mut index = 0;
    while index < data.len() {
        let mut word = [0u8; 4];
        for (offset, slot) in word.iter_mut().enumerate() {
            if index + offset < data.len() {
                *slot = data[index + offset];
            }
        }
        sum = sum.wrapping_add(u32::from_be_bytes(word));
        index += 4;
    }
    sum
}

/// Reads the glyph count from a CFF font's CharStrings INDEX.
fn cff_num_glyphs(data: &[u8]) -> Option<usize> {
    if data.len() < 4 {
        return None;
    }
    let header_size = usize::from(data[2]);
    if header_size < 4 || header_size > data.len() {
        return None;
    }
    let (_names, position) = cff_index(data, header_size)?;
    let (top_dicts, position) = cff_index(data, position)?;
    let (_strings, position) = cff_index(data, position)?;
    let (_globals, _position) = cff_index(data, position)?;
    let dict = top_dicts.first()?;
    let charstrings_offset = cff_dict_charstrings(dict)?;
    let (charstrings, _) = cff_index(data, charstrings_offset)?;
    Some(charstrings.len())
}

/// Parses a CFF DICT and returns the CharStrings offset (operator 17).
fn cff_dict_charstrings(dict: &[u8]) -> Option<usize> {
    let mut index = 0usize;
    let mut operands: Vec<f64> = Vec::new();
    while index < dict.len() {
        let first = dict[index];
        match first {
            0..=21 => {
                let mut op = i32::from(first);
                if first == 12 {
                    index += 1;
                    op = 1200 + i32::from(*dict.get(index)?);
                }
                if op == 17 {
                    let value = operands.pop()?;
                    if value >= 0.0 {
                        return Some(value as usize);
                    }
                    return None;
                }
                operands.clear();
                index += 1;
            }
            28 => {
                let high = *dict.get(index + 1)?;
                let low = *dict.get(index + 2)?;
                operands.push(f64::from(i16::from_be_bytes([high, low])));
                index += 3;
            }
            29 => {
                let bytes = [
                    *dict.get(index + 1)?,
                    *dict.get(index + 2)?,
                    *dict.get(index + 3)?,
                    *dict.get(index + 4)?,
                ];
                operands.push(f64::from(i32::from_be_bytes(bytes)));
                index += 5;
            }
            30 => {
                index += 1;
                while index < dict.len() {
                    let byte = dict[index];
                    index += 1;
                    if (byte & 0x0F) == 0x0F || (byte >> 4) == 0x0F {
                        break;
                    }
                }
                operands.push(0.0);
            }
            32..=246 => {
                operands.push(f64::from(i32::from(first) - 139));
                index += 1;
            }
            247..=250 => {
                let second = i32::from(*dict.get(index + 1)?);
                operands.push(f64::from((i32::from(first) - 247) * 256 + second + 108));
                index += 2;
            }
            251..=254 => {
                let second = i32::from(*dict.get(index + 1)?);
                operands.push(f64::from(-(i32::from(first) - 251) * 256 - second - 108));
                index += 2;
            }
            _ => return None,
        }
    }
    None
}

/// Parses a CFF INDEX, returning `(items, end_position)`.
fn cff_index(data: &[u8], position: usize) -> Option<(Vec<Vec<u8>>, usize)> {
    let count = usize::from(u16::from_be_bytes([
        *data.get(position)?,
        *data.get(position + 1)?,
    ]));
    if count == 0 {
        return Some((Vec::new(), position + 2));
    }
    let off_size = usize::from(*data.get(position + 2)?);
    if !(1..=4).contains(&off_size) {
        return None;
    }
    let offsets_start = position + 3;
    let offsets_len = (count + 1) * off_size;
    let data_start = offsets_start.checked_add(offsets_len)?;
    let mut offsets = Vec::with_capacity(count + 1);
    for index in 0..=count {
        let start = offsets_start + index * off_size;
        let mut value = 0usize;
        for offset in 0..off_size {
            value = (value << 8) | usize::from(*data.get(start + offset)?);
        }
        offsets.push(value);
    }
    let base = data_start.checked_sub(1)?;
    let mut items = Vec::with_capacity(count);
    for window in offsets.windows(2) {
        let start = base.checked_add(window[0])?;
        let end = base.checked_add(window[1])?;
        items.push(data.get(start..end)?.to_vec());
    }
    let end_position = data_start.checked_add(*offsets.last()?)?.checked_sub(1)?;
    Some((items, end_position))
}

struct PathBuilder {
    path: Path,
    current: (f64, f64),
    start: (f64, f64),
    scale: f64,
}

impl OutlineBuilder for PathBuilder {
    fn move_to(&mut self, x: f32, y: f32) {
        let point = (f64::from(x) * self.scale, f64::from(y) * self.scale);
        self.path.move_to(point.0, point.1);
        self.current = point;
        self.start = point;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let point = (f64::from(x) * self.scale, f64::from(y) * self.scale);
        self.path.line_to(point.0, point.1);
        self.current = point;
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let control = (f64::from(x1) * self.scale, f64::from(y1) * self.scale);
        let end = (f64::from(x) * self.scale, f64::from(y) * self.scale);
        let p0 = self.current;
        let c1 = (
            p0.0 + 2.0 / 3.0 * (control.0 - p0.0),
            p0.1 + 2.0 / 3.0 * (control.1 - p0.1),
        );
        let c2 = (
            end.0 + 2.0 / 3.0 * (control.0 - end.0),
            end.1 + 2.0 / 3.0 * (control.1 - end.1),
        );
        self.path.curve_to(c1, c2, end);
        self.current = end;
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let c1 = (f64::from(x1) * self.scale, f64::from(y1) * self.scale);
        let c2 = (f64::from(x2) * self.scale, f64::from(y2) * self.scale);
        let end = (f64::from(x) * self.scale, f64::from(y) * self.scale);
        self.path.curve_to(c1, c2, end);
        self.current = end;
    }

    fn close(&mut self) {
        self.path.close();
        self.current = self.start;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_cff() {
        let cff = [1u8, 0, 4, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert!(cff_num_glyphs(&cff).is_none());
    }
}
