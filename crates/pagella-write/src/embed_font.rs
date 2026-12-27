//! TrueType embedding and simple glyf-table subsetting for IR-to-PDF output.

use std::collections::{BTreeSet, HashMap};

use pagella_ir::Document as IrDocument;

use crate::WriteError;

type FontTable = ([u8; 4], Vec<u8>);

pub struct EmbeddedFont {
    pub subset: Vec<u8>,
    pub glyphs: HashMap<char, u16>,
    pub widths: Vec<(u16, f64)>,
    pub unicode: Vec<(u16, char)>,
    pub bbox: [i16; 4],
    pub ascent: i16,
    pub descent: i16,
    pub cap_height: i16,
}

pub(crate) fn prepare_embedded_font(
    document: &IrDocument,
    font_data: &[u8],
) -> Result<EmbeddedFont, WriteError> {
    let face = ttf_parser::Face::parse(font_data, 0)
        .map_err(|error| WriteError::Unsupported(format!("cannot parse TrueType font: {error}")))?;
    let units = f64::from(face.units_per_em());
    if units <= 0.0 {
        return Err(WriteError::Invalid(
            "font has invalid units per em".to_owned(),
        ));
    }
    let mut glyphs = HashMap::new();
    let mut unicode = Vec::new();
    let mut used = BTreeSet::new();
    used.insert(0u16);
    let mut register = |character: char| {
        let gid = face.glyph_index(character).map_or(0, |id| id.0);
        glyphs.entry(character).or_insert(gid);
        used.insert(gid);
        if !unicode.iter().any(|(existing, _)| *existing == gid) {
            unicode.push((gid, character));
        }
    };
    // The writer can insert ASCII separators (e.g. hyphenation `-` while
    // wrapping) that are not present in the source IR text. Register printable
    // ASCII up front so they never fall back to gid 0.
    for character in ['-', ' '] {
        if face.glyph_index(character).is_some() {
            register(character);
        }
    }
    for page in &document.pages {
        for block in &page.blocks {
            if let pagella_ir::BlockKind::Text(text) = &block.kind {
                for character in text.chars() {
                    register(character);
                }
            }
            for line in &block.lines {
                for character in line.text.chars() {
                    register(character);
                }
            }
        }
    }
    let bbox = face.global_bounding_box();
    let bbox = [bbox.x_min, bbox.y_min, bbox.x_max, bbox.y_max];
    let ascent = face.ascender();
    let descent = face.descender();
    let cap_height = face.capital_height().unwrap_or(ascent);
    let scale = 1000.0 / units;
    let widths = used
        .iter()
        .map(|gid| {
            let advance = face
                .glyph_hor_advance(ttf_parser::GlyphId(*gid))
                .map_or(units * 0.5, f64::from);
            (*gid, advance * scale)
        })
        .collect();
    let subset = subset_truetype(font_data, &used)?;
    Ok(EmbeddedFont {
        subset,
        glyphs,
        widths,
        unicode,
        bbox,
        ascent,
        descent,
        cap_height,
    })
}

fn subset_truetype(font_data: &[u8], used: &BTreeSet<u16>) -> Result<Vec<u8>, WriteError> {
    // CFF-flavored fonts (OTTO) keep glyph programs in the CFF table; glyf
    // subsetting cannot rewrite them, so the full font program is embedded
    // instead and the caller uses a CIDFontType0 descendant.
    if font_data.get(0..4) == Some(b"OTTO") {
        return crate::cff::subset_cff(font_data, used);
    }
    let tables = parse_tables(font_data)?;
    let find = |tag: &[u8; 4]| -> Result<&[u8], WriteError> {
        tables
            .iter()
            .find(|(name, _)| name == tag)
            .map(|(_, data)| data.as_slice())
            .ok_or_else(|| {
                WriteError::Unsupported(format!("font table {} is missing", tag_name(tag)))
            })
    };
    let head = find(b"head")?;
    let maxp = find(b"maxp")?;
    let loca = find(b"loca")?;
    let glyf = find(b"glyf")?;
    if head.len() < 54 || maxp.len() < 6 {
        return Err(WriteError::Invalid(
            "font head/maxp table is truncated".to_owned(),
        ));
    }
    let num_glyphs = usize::from(be_u16(maxp, 4)?);
    let index_to_loc_format = be_i16(head, 50)?;
    let mut original_offsets = Vec::with_capacity(num_glyphs + 1);
    for index in 0..=num_glyphs {
        let offset = if index_to_loc_format == 0 {
            usize::from(be_u16(loca, index * 2)?) * 2
        } else {
            be_u32(loca, index * 4)? as usize
        };
        original_offsets.push(offset);
    }
    let mut expanded = used.clone();
    let mut stack: Vec<u16> = used.iter().copied().collect();
    while let Some(gid) = stack.pop() {
        let index = usize::from(gid);
        if index + 1 >= original_offsets.len() {
            continue;
        }
        let start = original_offsets[index];
        let end = original_offsets[index + 1];
        if end <= start || end > glyf.len() {
            continue;
        }
        for component in composite_components(&glyf[start..end])? {
            if expanded.insert(component) {
                stack.push(component);
            }
        }
    }

    let mut new_glyf = Vec::new();
    let mut new_offsets = Vec::with_capacity(num_glyphs + 1);
    for gid in 0..num_glyphs {
        new_offsets.push(new_glyf.len() as u32);
        if expanded.contains(&(gid as u16)) {
            let start = original_offsets[gid];
            let end = original_offsets[gid + 1];
            if end > start && end <= glyf.len() {
                new_glyf.extend_from_slice(&glyf[start..end]);
                if new_glyf.len() % 2 == 1 {
                    new_glyf.push(0);
                }
            }
        }
    }
    new_offsets.push(new_glyf.len() as u32);
    let mut new_loca = Vec::with_capacity(new_offsets.len() * 4);
    for offset in new_offsets {
        new_loca.extend_from_slice(&offset.to_be_bytes());
    }
    let mut new_head = head.to_vec();
    new_head[8..12].fill(0);
    new_head[50..52].copy_from_slice(&1i16.to_be_bytes());

    let mut new_tables: Vec<FontTable> = Vec::with_capacity(tables.len());
    for (tag, data) in tables {
        let bytes = if tag == *b"glyf" {
            new_glyf.clone()
        } else if tag == *b"loca" {
            new_loca.clone()
        } else if tag == *b"head" {
            new_head.clone()
        } else {
            data
        };
        new_tables.push((tag, bytes));
    }
    new_tables.sort_by_key(|table| table.0);

    let num_tables = u16::try_from(new_tables.len())
        .map_err(|_| WriteError::Invalid("too many font tables".to_owned()))?;
    let mut max_power = 1u16;
    while max_power * 2 <= num_tables {
        max_power *= 2;
    }
    let search_range = max_power * 16;
    let entry_selector = max_power.trailing_zeros() as u16;
    let range_shift = num_tables * 16 - search_range;
    let mut output = Vec::new();
    output.extend_from_slice(&font_data[0..4]);
    output.extend_from_slice(&num_tables.to_be_bytes());
    output.extend_from_slice(&search_range.to_be_bytes());
    output.extend_from_slice(&entry_selector.to_be_bytes());
    output.extend_from_slice(&range_shift.to_be_bytes());
    let mut offset = 12usize + new_tables.len() * 16;
    let mut head_offset = None;
    for (tag, data) in &new_tables {
        let checksum = table_checksum(data);
        output.extend_from_slice(tag);
        output.extend_from_slice(&checksum.to_be_bytes());
        output.extend_from_slice(&(offset as u32).to_be_bytes());
        output.extend_from_slice(&(data.len() as u32).to_be_bytes());
        if tag == b"head" {
            head_offset = Some(offset);
        }
        offset += (data.len() + 3) & !3;
    }
    for (_, data) in &new_tables {
        output.extend_from_slice(data);
        let padded = (data.len() + 3) & !3;
        output.resize(output.len() + (padded - data.len()), 0);
    }
    if let Some(head_offset) = head_offset {
        let total = table_checksum(&output);
        let adjustment = 0xB1B0_AFBAu32.wrapping_sub(total);
        if head_offset + 12 <= output.len() {
            output[head_offset + 8..head_offset + 12].copy_from_slice(&adjustment.to_be_bytes());
        }
    }
    Ok(output)
}

fn parse_tables(font_data: &[u8]) -> Result<Vec<FontTable>, WriteError> {
    if font_data.len() < 12 {
        return Err(WriteError::Invalid("font file is truncated".to_owned()));
    }
    let num_tables = usize::from(be_u16(font_data, 4)?);
    let mut tables = Vec::with_capacity(num_tables);
    for index in 0..num_tables {
        let record = 12 + index * 16;
        if record + 16 > font_data.len() {
            return Err(WriteError::Invalid(
                "font table directory is truncated".to_owned(),
            ));
        }
        let mut tag = [0u8; 4];
        tag.copy_from_slice(&font_data[record..record + 4]);
        let offset = be_u32(font_data, record + 8)? as usize;
        let length = be_u32(font_data, record + 12)? as usize;
        if offset.saturating_add(length) > font_data.len() {
            return Err(WriteError::Invalid(
                "font table extends past end of file".to_owned(),
            ));
        }
        tables.push((tag, font_data[offset..offset + length].to_vec()));
    }
    Ok(tables)
}

fn composite_components(glyph: &[u8]) -> Result<Vec<u16>, WriteError> {
    if glyph.len() < 10 {
        return Ok(Vec::new());
    }
    let contours = be_i16(glyph, 0)?;
    if contours >= 0 {
        return Ok(Vec::new());
    }
    let mut components = Vec::new();
    let mut cursor = 10usize;
    while cursor + 4 <= glyph.len() {
        let flags = be_u16(glyph, cursor)?;
        let component = be_u16(glyph, cursor + 2)?;
        components.push(component);
        cursor += 4;
        cursor += if flags & 0x0001 != 0 { 4 } else { 2 };
        if flags & 0x0008 != 0 {
            cursor += 2;
        } else if flags & 0x0040 != 0 {
            cursor += 4;
        } else if flags & 0x0080 != 0 {
            cursor += 8;
        }
        if flags & 0x0020 == 0 || cursor > glyph.len() {
            break;
        }
    }
    Ok(components)
}

fn table_checksum(data: &[u8]) -> u32 {
    let mut sum = 0u32;
    for chunk in data.chunks(4) {
        let mut bytes = [0u8; 4];
        bytes[..chunk.len()].copy_from_slice(chunk);
        sum = sum.wrapping_add(u32::from_be_bytes(bytes));
    }
    sum
}

fn be_u16(data: &[u8], offset: usize) -> Result<u16, WriteError> {
    let bytes = data
        .get(offset..offset + 2)
        .ok_or_else(|| WriteError::Invalid("font field is truncated".to_owned()))?;
    Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
}

fn be_i16(data: &[u8], offset: usize) -> Result<i16, WriteError> {
    Ok(be_u16(data, offset)? as i16)
}

fn be_u32(data: &[u8], offset: usize) -> Result<u32, WriteError> {
    let bytes = data
        .get(offset..offset + 4)
        .ok_or_else(|| WriteError::Invalid("font field is truncated".to_owned()))?;
    Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn tag_name(tag: &[u8; 4]) -> String {
    String::from_utf8_lossy(tag).into_owned()
}
