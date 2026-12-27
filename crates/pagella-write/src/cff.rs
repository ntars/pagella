//! Minimal CFF (Type1C / CIDFontType0C) CharStrings subsetting (W-09).
//!
//! Keeps glyph IDs stable by replacing unused CharStrings with the 1-byte
//! `endchar` operator (`0x0E`), then rebuilds the CFF INDEX and Top DICT
//! offsets and repacks the SFNT table directory. This shrinks the embedded
//! font program without changing cmap, GIDs, or ToUnicode mappings.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use crate::WriteError;

struct Index<'a> {
    items: Vec<&'a [u8]>,
    end: usize,
}

fn parse_index(data: &[u8], pos: usize) -> Result<Index<'_>, WriteError> {
    if pos + 3 > data.len() {
        return Err(WriteError::Invalid("truncated CFF INDEX header".to_owned()));
    }
    let count = u16::from_be_bytes([data[pos], data[pos + 1]]) as usize;
    let off_size = data[pos + 2] as usize;
    if !(1..=4).contains(&off_size) {
        return Err(WriteError::Invalid("invalid CFF INDEX offSize".to_owned()));
    }
    let offsets_start = pos + 3;
    let offsets_len = (count + 1)
        .checked_mul(off_size)
        .ok_or_else(|| WriteError::Invalid("CFF INDEX offset overflow".to_owned()))?;
    let offsets_end = offsets_start
        .checked_add(offsets_len)
        .ok_or_else(|| WriteError::Invalid("CFF INDEX offset overflow".to_owned()))?;
    if offsets_end > data.len() {
        return Err(WriteError::Invalid(
            "truncated CFF INDEX offsets".to_owned(),
        ));
    }
    let mut offsets = Vec::with_capacity(count + 1);
    for i in 0..=count {
        let mut value = 0usize;
        for k in 0..off_size {
            value = (value << 8) | usize::from(data[offsets_start + i * off_size + k]);
        }
        offsets.push(value);
    }
    let data_start = offsets_end;
    let end = data_start
        .checked_add(offsets[count].saturating_sub(1))
        .ok_or_else(|| WriteError::Invalid("CFF INDEX end overflow".to_owned()))?;
    if end > data.len() || offsets.windows(2).any(|w| w[1] < w[0]) {
        return Err(WriteError::Invalid("invalid CFF INDEX offsets".to_owned()));
    }
    let mut items = Vec::with_capacity(count);
    for i in 0..count {
        let start = data_start + offsets[i] - 1;
        let stop = data_start + offsets[i + 1] - 1;
        items.push(&data[start..stop]);
    }
    Ok(Index { items, end })
}

#[derive(Debug, Clone)]
enum DictToken {
    Operand(Vec<u8>),
    Operator(u8),
    EscapeOperator(u8),
}

fn parse_dict(data: &[u8]) -> Result<Vec<DictToken>, WriteError> {
    let mut out = Vec::new();
    let mut operand = Vec::new();
    let mut pos = 0usize;
    while pos < data.len() {
        let b = data[pos];
        pos += 1;
        match b {
            12 => {
                let next = *data
                    .get(pos)
                    .ok_or_else(|| WriteError::Invalid("truncated CFF escape".to_owned()))?;
                pos += 1;
                flush_operand(&mut out, &mut operand);
                out.push(DictToken::EscapeOperator(next));
            }
            28 => {
                let bytes = data
                    .get(pos..pos + 2)
                    .ok_or_else(|| WriteError::Invalid("truncated CFF short".to_owned()))?;
                operand.extend_from_slice(&[28, bytes[0], bytes[1]]);
                pos += 2;
            }
            29 => {
                let bytes = data
                    .get(pos..pos + 4)
                    .ok_or_else(|| WriteError::Invalid("truncated CFF long".to_owned()))?;
                operand.extend_from_slice(&[29, bytes[0], bytes[1], bytes[2], bytes[3]]);
                pos += 4;
            }
            30 => {
                operand.push(30);
                loop {
                    let next = *data
                        .get(pos)
                        .ok_or_else(|| WriteError::Invalid("truncated CFF real".to_owned()))?;
                    pos += 1;
                    operand.push(next);
                    if (next >> 4) == 0x0F || (next & 0x0F) == 0x0F {
                        break;
                    }
                }
            }
            0..=21 => {
                flush_operand(&mut out, &mut operand);
                out.push(DictToken::Operator(b));
            }
            _ => operand.push(b),
        }
    }
    flush_operand(&mut out, &mut operand);
    Ok(out)
}

fn flush_operand(out: &mut Vec<DictToken>, operand: &mut Vec<u8>) {
    if !operand.is_empty() {
        out.push(DictToken::Operand(std::mem::take(operand)));
    }
}

fn encode_int(value: i32) -> Vec<u8> {
    if (-107..=107).contains(&value) {
        return vec![(value + 139) as u8];
    }
    if (108..=1131).contains(&value) {
        let v = value - 108;
        return vec![(247 + (v >> 8)) as u8, (v & 0xFF) as u8];
    }
    if (-1131..=-108).contains(&value) {
        let v = -value - 108;
        return vec![(251 + (v >> 8)) as u8, (v & 0xFF) as u8];
    }
    if (-32768..=32767).contains(&value) {
        return [vec![28], (value as i16).to_be_bytes().to_vec()].concat();
    }
    [vec![29], value.to_be_bytes().to_vec()].concat()
}

fn dict_int(bytes: &[u8]) -> Option<i32> {
    match bytes.first()? {
        28 if bytes.len() >= 3 => Some(i16::from_be_bytes([bytes[1], bytes[2]]) as i32),
        29 if bytes.len() >= 5 => {
            Some(i32::from_be_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]))
        }
        32..=246 => Some(i32::from(bytes[0]) - 139),
        247..=250 if bytes.len() >= 2 => {
            Some((i32::from(bytes[0]) - 247) * 256 + i32::from(bytes[1]) + 108)
        }
        251..=254 if bytes.len() >= 2 => {
            Some(-(i32::from(bytes[0]) - 251) * 256 - i32::from(bytes[1]) - 108)
        }
        _ => None,
    }
}

fn rebuild_dict(tokens: &[DictToken], charstrings_offset: i32, private_delta: i32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut pending: Vec<u8> = Vec::new();
    for token in tokens {
        match token {
            DictToken::Operand(bytes) => {
                // Operands immediately preceding op 17/18 may be offset values.
                pending.extend_from_slice(bytes);
            }
            DictToken::Operator(op) => {
                if *op == 17 && !pending.is_empty() {
                    if let Some(old) = dict_int(&pending) {
                        let _ = old;
                        pending = encode_int(charstrings_offset);
                    }
                } else if *op == 18 && pending.len() >= 2 {
                    // Private: {size offset} |-
                    let split = find_second_operand_start(&pending);
                    if let Some(offset) = dict_int(&pending[split..]) {
                        pending.truncate(split);
                        pending.extend_from_slice(&encode_int(offset + private_delta));
                    }
                }
                out.append(&mut pending);
                out.push(*op);
            }
            DictToken::EscapeOperator(op) => {
                out.append(&mut pending);
                out.push(12);
                out.push(*op);
            }
        }
    }
    out
}

fn find_second_operand_start(bytes: &[u8]) -> usize {
    let mut pos = 0usize;
    let mut count = 0usize;
    while pos < bytes.len() {
        let start = pos;
        match bytes[pos] {
            28 => pos += 3,
            29 => pos += 5,
            30 => {
                pos += 1;
                while pos < bytes.len() {
                    let b = bytes[pos];
                    pos += 1;
                    if (b >> 4) == 0x0F || (b & 0x0F) == 0x0F {
                        break;
                    }
                }
            }
            _ => pos += 1,
        }
        count += 1;
        if count == 2 {
            return start;
        }
    }
    0
}

fn encode_index(items: &[&[u8]]) -> Vec<u8> {
    let count = items.len();
    if count == 0 {
        return vec![0, 0];
    }
    let total: usize = items.iter().map(|i| i.len()).sum();
    let off_size = if total < 0xFF {
        1usize
    } else if total < 0xFFFF {
        2usize
    } else {
        4usize
    };
    let mut out = Vec::new();
    out.extend_from_slice(&(count as u16).to_be_bytes());
    out.push(off_size as u8);
    let mut offset = 1usize;
    for shift in (0..off_size).rev() {
        out.push(((offset >> (shift * 8)) & 0xFF) as u8);
    }
    for item in items {
        offset += item.len();
        for shift in (0..off_size).rev() {
            out.push(((offset >> (shift * 8)) & 0xFF) as u8);
        }
    }
    for item in items {
        out.extend_from_slice(item);
    }
    out
}

fn be_u32(data: &[u8], pos: usize) -> Result<u32, WriteError> {
    data.get(pos..pos + 4)
        .map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| WriteError::Invalid("truncated SFNT table record".to_owned()))
}

/// Substitutes unused CFF CharStrings with `endchar` and repacks the font.
pub(crate) fn subset_cff(font_data: &[u8], used: &BTreeSet<u16>) -> Result<Vec<u8>, WriteError> {
    if font_data.get(0..4) != Some(b"OTTO") {
        return Err(WriteError::Invalid("expected OTTO font".to_owned()));
    }
    let header = font_data
        .get(4..6)
        .ok_or_else(|| WriteError::Invalid("truncated SFNT header".to_owned()))?;
    let num_tables = usize::from(u16::from_be_bytes([header[0], header[1]]));
    let mut records = Vec::new();
    for i in 0..num_tables {
        let base = 12 + i * 16;
        let tag = font_data
            .get(base..base + 4)
            .ok_or_else(|| WriteError::Invalid("truncated SFNT table tag".to_owned()))?;
        let offset = be_u32(font_data, base + 8)? as usize;
        let length = be_u32(font_data, base + 12)? as usize;
        if offset
            .checked_add(length)
            .is_none_or(|end| end > font_data.len())
        {
            return Err(WriteError::Invalid("SFNT table out of bounds".to_owned()));
        }
        records.push((tag.to_vec(), offset, length));
    }
    let Some((_, cff_offset, cff_len)) = records.iter().find(|(tag, _, _)| tag == b"CFF ") else {
        return Err(WriteError::Invalid("OTTO font has no CFF table".to_owned()));
    };
    let cff = &font_data[*cff_offset..*cff_offset + *cff_len];
    let hdr_size = *cff
        .get(2)
        .ok_or_else(|| WriteError::Invalid("truncated CFF header".to_owned()))?
        as usize;
    if hdr_size < 4 {
        return Err(WriteError::Invalid("invalid CFF header size".to_owned()));
    }
    let name_idx = parse_index(cff, hdr_size)?;
    let top_idx = parse_index(cff, name_idx.end)?;
    let string_idx = parse_index(cff, top_idx.end)?;
    let global_subr_idx = parse_index(cff, string_idx.end)?;
    let top_dict_data = *top_idx
        .items
        .first()
        .ok_or_else(|| WriteError::Invalid("CFF Top DICT is empty".to_owned()))?;
    let tokens = parse_dict(top_dict_data)?;

    // Locate the CharStrings offset (operator 17) from Top DICT.
    let mut charstrings_offset = None;
    for i in 0..tokens.len() {
        if matches!(tokens[i], DictToken::Operator(17)) {
            if let DictToken::Operand(bytes) = &tokens[i.saturating_sub(1)] {
                charstrings_offset = dict_int(bytes).and_then(|v| usize::try_from(v).ok());
            }
        }
    }
    let cs_offset = charstrings_offset
        .ok_or_else(|| WriteError::Invalid("CFF Top DICT has no CharStrings offset".to_owned()))?;
    let cs_idx = parse_index(cff, cs_offset)?;
    let endchar: &[u8] = &[0x0e];
    let new_items: Vec<&[u8]> = cs_idx
        .items
        .iter()
        .enumerate()
        .map(|(gid, item)| {
            if used.contains(&(gid as u16)) {
                *item
            } else {
                endchar
            }
        })
        .collect();
    let new_cs = encode_index(&new_items);
    let prefix = &cff[..cs_offset];
    let suffix = &cff[cs_idx.end..];
    let old_cs_len = cs_idx.end - cs_offset;
    let delta = new_cs.len() as i32 - old_cs_len as i32;

    // Iterate until Top DICT offsets stabilize.
    let mut new_top_index = Vec::new();
    let mut final_cs_offset = cs_offset;
    for _ in 0..4 {
        let candidate = rebuild_dict(&tokens, final_cs_offset as i32, delta);
        new_top_index = encode_index(&[candidate.as_slice()]);
        let computed = name_idx.end + new_top_index.len() + (cs_offset - top_idx.end);
        if computed == final_cs_offset {
            break;
        }
        final_cs_offset = computed;
    }
    let mut new_cff = Vec::with_capacity(prefix.len() + delta.max(0) as usize);
    new_cff.extend_from_slice(&cff[..name_idx.end]);
    new_cff.extend_from_slice(&new_top_index);
    new_cff.extend_from_slice(&cff[top_idx.end..cs_offset]);
    new_cff.extend_from_slice(&new_cs);
    new_cff.extend_from_slice(suffix);
    let _ = (&global_subr_idx, &string_idx);

    // Repack SFNT table directory with the new CFF length/offset.
    let sfnt_header = &font_data[..12];
    let mut sorted = records;
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let dir_len = 12 + sorted.len() * 16;
    let mut offset = dir_len;
    let mut dir = Vec::with_capacity(dir_len);
    dir.extend_from_slice(sfnt_header);
    let mut table_data = Vec::new();
    for (tag, old_offset, length) in sorted {
        let bytes = if tag == b"CFF " {
            new_cff.as_slice()
        } else {
            &font_data[old_offset..old_offset + length]
        };
        let checksum = sfnt_checksum(bytes);
        dir.extend_from_slice(&tag);
        dir.extend_from_slice(&checksum.to_be_bytes());
        dir.extend_from_slice(&(offset as u32).to_be_bytes());
        dir.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        table_data.extend_from_slice(bytes);
        while table_data.len() % 4 != 0 {
            table_data.push(0);
        }
        offset = dir_len + table_data.len();
    }
    dir.extend_from_slice(&table_data);
    Ok(dir)
}

fn sfnt_checksum(data: &[u8]) -> u32 {
    let mut sum = 0u32;
    for chunk in data.chunks(4) {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum = sum.wrapping_add(u32::from_be_bytes(word));
    }
    sum
}

/// Extracts the `CFF ` table bytes from an OTTO SFNT font.
pub(crate) fn extract_cff_table(font_data: &[u8]) -> Result<Vec<u8>, WriteError> {
    if font_data.get(0..4) != Some(b"OTTO") {
        return Err(WriteError::Invalid("expected OTTO font".to_owned()));
    }
    let header = font_data
        .get(4..6)
        .ok_or_else(|| WriteError::Invalid("truncated SFNT header".to_owned()))?;
    let num_tables = usize::from(u16::from_be_bytes([header[0], header[1]]));
    for i in 0..num_tables {
        let base = 12 + i * 16;
        if font_data.get(base..base + 4) == Some(b"CFF ") {
            let offset = be_u32(font_data, base + 8)? as usize;
            let length = be_u32(font_data, base + 12)? as usize;
            let end = offset
                .checked_add(length)
                .ok_or_else(|| WriteError::Invalid("CFF table overflow".to_owned()))?;
            return font_data
                .get(offset..end)
                .map(<[u8]>::to_vec)
                .ok_or_else(|| WriteError::Invalid("CFF table out of bounds".to_owned()));
        }
    }
    Err(WriteError::Invalid("OTTO font has no CFF table".to_owned()))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cff_subset_shrinks_charstrings_and_preserves_used_gids() {
        let font = include_bytes!(
            "../../../crates/pagella-typeset/tests/fixtures/noto-sans-cjk-sc-subset.otf"
        );
        let used: BTreeSet<u16> = [0u16, 4, 5].into_iter().collect();
        let subset = subset_cff(font, &used).expect("subset CFF");
        assert_eq!(&subset[0..4], b"OTTO");
        assert!(
            subset.len() < font.len(),
            "{} >= {}",
            subset.len(),
            font.len()
        );
        // Re-parse the subset and verify the CFF table and CharStrings.
        let num = u16::from_be_bytes([subset[4], subset[5]]) as usize;
        let mut cff_range = None;
        for i in 0..num {
            let base = 12 + i * 16;
            if &subset[base..base + 4] == b"CFF " {
                let off = be_u32(&subset, base + 8).unwrap() as usize;
                let len = be_u32(&subset, base + 12).unwrap() as usize;
                cff_range = Some((off, len));
            }
        }
        assert!(
            cff_range.is_some(),
            "CFF tag missing; tags: {:?}",
            (0..num)
                .map(|i| &subset[12 + i * 16..16 + i * 16])
                .collect::<Vec<_>>()
        );
        let (off, len) = cff_range.expect("CFF table in subset");
        let cff = &subset[off..off + len];
        let hdr = cff[2] as usize;
        let name_idx = parse_index(cff, hdr).unwrap();
        let top_idx = parse_index(cff, name_idx.end).unwrap();
        let tokens = parse_dict(top_idx.items[0]).unwrap();
        let cs_off = tokens
            .iter()
            .position(|t| matches!(t, DictToken::Operator(17)))
            .and_then(|i| {
                if let DictToken::Operand(b) = &tokens[i - 1] {
                    dict_int(b)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| {
                eprintln!(
                    "tokens near 17: {:02x?}",
                    &tokens[tokens.len().saturating_sub(6)..]
                );
                panic!("no int operand before op 17");
            }) as usize;
        let cs_idx = parse_index(cff, cs_off).unwrap();
        assert_eq!(cs_idx.items.len(), 21);
        for (gid, item) in cs_idx.items.iter().enumerate() {
            if used.contains(&(gid as u16)) {
                assert_ne!(*item, &[0x0e], "used gid {gid} lost");
            } else {
                assert_eq!(*item, &[0x0e], "unused gid {gid} not endchar");
            }
        }
    }
}
