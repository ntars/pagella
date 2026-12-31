//! TrueType embedding and simple glyf-table subsetting for IR-to-PDF output.

use std::collections::{BTreeMap, BTreeSet, HashMap};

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
    let is_cff = font_data.get(0..4) == Some(b"OTTO");
    let base_glyph_count = face.number_of_glyphs();
    let mut glyphs = HashMap::new();
    let mut unicode = Vec::new();
    let mut used = BTreeSet::new();
    let mut glyph_owners: HashMap<u16, char> = HashMap::new();
    let mut synthetic: BTreeMap<u16, char> = BTreeMap::new();
    let mut next_gid = base_glyph_count;
    used.insert(0u16);
    let mut register = |character: char| {
        if glyphs.contains_key(&character) {
            return;
        }
        let real_gid = face.glyph_index(character).map(|id| id.0);
        let gid = match real_gid {
            Some(gid) if gid != 0 && !glyph_owners.contains_key(&gid) => {
                glyph_owners.insert(gid, character);
                used.insert(gid);
                gid
            }
            _ if !is_cff && next_gid < u16::MAX => {
                // Missing (or aliased) glyph: append a unique synthetic
                // placeholder glyph instead of collapsing every missing
                // character onto gid 0, which would corrupt the ToUnicode
                // text layer and make text extraction return the first
                // missing character for all of them.
                let gid = next_gid;
                next_gid = next_gid.saturating_add(1);
                glyph_owners.insert(gid, character);
                synthetic.insert(gid, character);
                used.insert(gid);
                gid
            }
            _ => {
                // CFF fonts cannot grow their TrueType glyf table here; keep
                // the .notdef fallback but map it to U+FFFD once rather than
                // impersonating an arbitrary document character.
                if !unicode
                    .iter()
                    .any(|(existing, ch)| *existing == 0 && *ch == char::REPLACEMENT_CHARACTER)
                {
                    unicode.push((0, char::REPLACEMENT_CHARACTER));
                }
                glyphs.insert(character, 0);
                return;
            }
        };
        glyphs.insert(character, gid);
        unicode.push((gid, character));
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
            let advance = if let Some(character) = synthetic.get(gid) {
                synthetic_advance(*character, face.units_per_em())
            } else {
                face.glyph_hor_advance(ttf_parser::GlyphId(*gid))
                    .map_or(units * 0.5, f64::from)
            };
            (*gid, advance * scale)
        })
        .collect();
    let synthetic_glyphs: Vec<(u16, char)> =
        synthetic.iter().map(|(gid, ch)| (*gid, *ch)).collect();
    let subset = subset_truetype(font_data, &used, &synthetic_glyphs)?;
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

fn is_fullwidth(character: char) -> bool {
    let code = character as u32;
    code >= 0x2E80
        || (0x3000..=0x303F).contains(&code)
        || (0xFF00..=0xFFEF).contains(&code)
        || matches!(
            character,
            '\u{2014}' | '\u{2026}' | '\u{2013}' | '\u{00B7}' | '\u{2022}'
        )
}

fn synthetic_advance(character: char, units_per_em: u16) -> f64 {
    let units = f64::from(units_per_em.max(1));
    if character.is_whitespace() {
        units * 0.5
    } else if is_fullwidth(character) {
        units
    } else {
        units * 0.5
    }
}

fn subset_truetype(
    font_data: &[u8],
    used: &BTreeSet<u16>,
    synthetic: &[(u16, char)],
) -> Result<Vec<u8>, WriteError> {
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
    let units_per_em = be_u16(head, 18)?;
    if let Some((first_gid, _)) = synthetic.first()
        && usize::from(*first_gid) != num_glyphs
    {
        return Err(WriteError::Invalid(
            "synthetic glyph ids must follow the original glyph table".to_owned(),
        ));
    }
    let total_glyphs = num_glyphs + synthetic.len();
    if total_glyphs > usize::from(u16::MAX) {
        return Err(WriteError::Invalid(
            "font glyph count exceeds TrueType limit".to_owned(),
        ));
    }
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
    let mut new_offsets = Vec::with_capacity(total_glyphs + 1);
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
    // Reuse the font's own .notdef outline (when it is a simple glyph) so
    // missing characters keep the exact placeholder appearance of gid 0 while
    // still occupying distinct glyph ids with correct ToUnicode entries.
    let notdef_outline = {
        let start = original_offsets[0];
        let end = original_offsets[1];
        if end > start
            && end <= glyf.len()
            && let Some(slice) = glyf.get(start..end)
            && slice.len() >= 2
            && i16::from_be_bytes([slice[0], slice[1]]) >= 0
        {
            Some(slice)
        } else {
            None
        }
    };
    for (offset, (_, character)) in synthetic.iter().enumerate() {
        if num_glyphs + offset >= usize::from(u16::MAX) {
            return Err(WriteError::Invalid(
                "font glyph count exceeds TrueType limit".to_owned(),
            ));
        }
        new_offsets.push(new_glyf.len() as u32);
        let glyph = if character.is_whitespace() {
            vec![0u8; 10]
        } else if let Some(outline) = notdef_outline {
            outline.to_vec()
        } else {
            synthetic_glyph(*character, units_per_em)
        };
        new_glyf.extend_from_slice(&glyph);
        if new_glyf.len() % 2 == 1 {
            new_glyf.push(0);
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
    let mut new_maxp = maxp.to_vec();
    new_maxp[4..6].copy_from_slice(&(total_glyphs as u16).to_be_bytes());
    let (new_hhea, new_hmtx) = if synthetic.is_empty() {
        (None, None)
    } else {
        let hhea = find(b"hhea")?;
        let hmtx = find(b"hmtx")?;
        let (hhea, hmtx) = rebuild_hmtx(hhea, hmtx, num_glyphs, synthetic, units_per_em)?;
        (Some(hhea), Some(hmtx))
    };

    let mut new_tables: Vec<FontTable> = Vec::with_capacity(tables.len());
    for (tag, data) in tables {
        let bytes = if tag == *b"glyf" {
            new_glyf.clone()
        } else if tag == *b"loca" {
            new_loca.clone()
        } else if tag == *b"head" {
            new_head.clone()
        } else if tag == *b"maxp" {
            new_maxp.clone()
        } else if tag == *b"hhea" {
            new_hhea.clone().unwrap_or(data)
        } else if tag == *b"hmtx" {
            new_hmtx.clone().unwrap_or(data)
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

/// Builds one synthetic placeholder glyph: a hollow box for missing glyphs
/// and an empty outline for whitespace. Both share the em box and are encoded
/// as a simple TrueType glyph so viewers always find a valid outline.
fn synthetic_glyph(character: char, units_per_em: u16) -> Vec<u8> {
    if character.is_whitespace() {
        return vec![0u8; 10];
    }
    let u = i32::from(units_per_em.max(1));
    let x0 = u * 60 / 1000;
    let x1 = u * 940 / 1000;
    let y0 = u * 40 / 1000;
    let y1 = u * 960 / 1000;
    let ix0 = u * 180 / 1000;
    let ix1 = u * 820 / 1000;
    let iy0 = u * 160 / 1000;
    let iy1 = u * 840 / 1000;
    let widths = x1 - x0;
    let points: [(i32, i32); 8] = [
        (x0, y0),
        (x0, y1),
        (x1, y1),
        (x1, y0),
        (ix0, iy0),
        (ix1, iy0),
        (ix1, iy1),
        (ix0, iy1),
    ];
    let mut out = Vec::with_capacity(10 + 4 + 2 + 8 + 32);
    out.extend_from_slice(&2i16.to_be_bytes());
    out.extend_from_slice(&(x0 as i16).to_be_bytes());
    out.extend_from_slice(&(y0 as i16).to_be_bytes());
    out.extend_from_slice(&(x1 as i16).to_be_bytes());
    out.extend_from_slice(&(y1 as i16).to_be_bytes());
    out.extend_from_slice(&3i16.to_be_bytes());
    out.extend_from_slice(&7i16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&[0x01u8; 8]);
    let mut previous = (0i32, 0i32);
    for x in [
        points[0].0,
        points[1].0,
        points[2].0,
        points[3].0,
        points[4].0,
        points[5].0,
        points[6].0,
        points[7].0,
    ] {
        out.extend_from_slice(&((x - previous.0) as i16).to_be_bytes());
        previous.0 = x;
    }
    previous = (0, 0);
    for y in [
        points[0].1,
        points[1].1,
        points[2].1,
        points[3].1,
        points[4].1,
        points[5].1,
        points[6].1,
        points[7].1,
    ] {
        out.extend_from_slice(&((y - previous.1) as i16).to_be_bytes());
        previous.1 = y;
    }
    let _ = widths;
    out
}

fn rebuild_hmtx(
    hhea: &[u8],
    hmtx: &[u8],
    num_glyphs: usize,
    synthetic: &[(u16, char)],
    units_per_em: u16,
) -> Result<(Vec<u8>, Vec<u8>), WriteError> {
    let num_metrics = usize::from(be_u16(hhea, 34)?);
    if num_metrics == 0 || num_metrics > num_glyphs {
        return Err(WriteError::Invalid(
            "font hhea numberOfHMetrics is invalid".to_owned(),
        ));
    }
    let mut original_advances = Vec::with_capacity(num_glyphs);
    let mut last_advance = 0u16;
    for gid in 0..num_glyphs {
        if gid < num_metrics {
            last_advance = be_u16(hmtx, gid * 4)?;
        }
        original_advances.push(last_advance);
    }
    let synthetic_map: BTreeMap<u16, char> = synthetic.iter().copied().collect();
    let total = num_glyphs + synthetic.len();
    let mut new_hmtx = Vec::with_capacity(total * 4);
    for gid in 0..total {
        let advance = if let Some(character) = synthetic_map.get(&(gid as u16)) {
            synthetic_advance(*character, units_per_em).round() as u16
        } else {
            original_advances.get(gid).copied().unwrap_or(0)
        };
        new_hmtx.extend_from_slice(&advance.to_be_bytes());
        new_hmtx.extend_from_slice(&0i16.to_be_bytes());
    }
    let mut new_hhea = hhea.to_vec();
    if new_hhea.len() < 36 {
        return Err(WriteError::Invalid(
            "font hhea table is truncated".to_owned(),
        ));
    }
    new_hhea[34..36].copy_from_slice(&(total as u16).to_be_bytes());
    Ok((new_hhea, new_hmtx))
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

#[cfg(test)]
mod tests {
    use super::*;
    use pagella_ir::{Block, BlockKind, Document as IrDocument, Page, Rect};

    fn document_with(text: &str) -> IrDocument {
        IrDocument {
            pages: vec![Page {
                width: 595.0,
                height: 842.0,
                blocks: vec![Block {
                    bbox: Rect::new(72.0, 72.0, 451.0, 24.0),
                    kind: BlockKind::Text(text.to_owned()),
                    lines: Vec::new(),
                    reading_order: 0,
                }],
                reading_order: vec![0],
            }],
            resources: Vec::new(),
            annotations: Vec::new(),
            source_format: pagella_ir::source::SourceFormat::Unknown,
            losses: pagella_ir::source::ConversionLoss::default(),
        }
    }

    #[test]
    fn missing_glyphs_keep_distinct_gids_and_unicode() {
        let font_data = include_bytes!("../tests/fixtures/pagella-test.ttf");
        let original = ttf_parser::Face::parse(font_data, 0)
            .expect("parse fixture")
            .number_of_glyphs();
        let document = document_with("A\u{9F98}\u{20000}");
        let embedded = prepare_embedded_font(&document, font_data).expect("subset");
        let gid_a = embedded.glyphs[&'A'];
        let gid_1 = embedded.glyphs[&'\u{9F98}'];
        let gid_2 = embedded.glyphs[&'\u{20000}'];
        assert_ne!(gid_1, 0, "missing glyph must not collapse to .notdef");
        assert_ne!(gid_1, gid_a);
        assert_ne!(gid_1, gid_2, "distinct missing chars need distinct gids");
        assert!(
            embedded.unicode.contains(&(gid_1, '\u{9F98}')),
            "ToUnicode must keep the original character: {:?}",
            embedded.unicode
        );
        assert!(
            embedded.unicode.contains(&(gid_2, '\u{20000}')),
            "ToUnicode must keep the original supplementary character: {:?}",
            embedded.unicode
        );
        let face = ttf_parser::Face::parse(&embedded.subset, 0).expect("parse subset");
        assert!(face.number_of_glyphs() > original);
        assert_eq!(
            face.glyph_hor_advance(ttf_parser::GlyphId(gid_1)),
            Some(1000)
        );
        assert_eq!(
            face.glyph_hor_advance(ttf_parser::GlyphId(gid_2)),
            Some(1000)
        );
    }
}
