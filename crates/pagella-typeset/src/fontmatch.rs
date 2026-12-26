//! Chinese font role matching and glyph coverage checks (K-05).
//!
//! Maps common Chinese/English font names to a role (Song/Hei/FangSong/Kai),
//! provides the fallback chain, and checks a TrueType/OpenType `cmap` for a
//! character (formats 4 and 12). Pure Rust, no external crates.

#![forbid(unsafe_code)]

/// Chinese font role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontRole {
    /// 宋体 (serif) — SimSun, Songti, STSong.
    Song,
    /// 黑体 (sans) — SimHei, Heiti, STHeiti.
    Hei,
    /// 仿宋 — FangSong.
    FangSong,
    /// 楷体 — KaiTi, STKaiti.
    Kai,
}

impl FontRole {
    /// Chinese role label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Song => "宋体",
            Self::Hei => "黑体",
            Self::FangSong => "仿宋",
            Self::Kai => "楷体",
        }
    }

    /// Fallback chain used when a glyph is missing in the primary font.
    #[must_use]
    pub fn fallback_chain(self) -> &'static [FontRole] {
        match self {
            Self::Song => &[
                FontRole::Song,
                FontRole::Hei,
                FontRole::FangSong,
                FontRole::Kai,
            ],
            Self::Hei => &[
                FontRole::Hei,
                FontRole::Song,
                FontRole::Kai,
                FontRole::FangSong,
            ],
            Self::FangSong => &[
                FontRole::FangSong,
                FontRole::Song,
                FontRole::Kai,
                FontRole::Hei,
            ],
            Self::Kai => &[
                FontRole::Kai,
                FontRole::Song,
                FontRole::FangSong,
                FontRole::Hei,
            ],
        }
    }
}

/// Maps a font family name (Chinese or English) to a role.
#[must_use]
pub fn role_from_name(name: &str) -> Option<FontRole> {
    let lower = name.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    let contains_any = |needles: &[&str]| needles.iter().any(|n| lower.contains(n));
    if contains_any(&["仿宋", "fangsong", "fang song", "fzfs"]) {
        return Some(FontRole::FangSong);
    }
    if contains_any(&["楷", "kai", "kaiti"]) {
        return Some(FontRole::Kai);
    }
    if contains_any(&["黑", "hei", "simhei", "han sans", "noto sans cjk"]) {
        return Some(FontRole::Hei);
    }
    if contains_any(&["宋", "song", "simsun", "ming", "mincho", "han serif"]) {
        return Some(FontRole::Song);
    }
    None
}

/// Parsed font table directory entry.
struct TableRecord {
    tag: [u8; 4],
    offset: usize,
}

fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    data.get(offset..offset + 2)
        .map(|s| u16::from_be_bytes([s[0], s[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    data.get(offset..offset + 4)
        .map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn table_records(font: &[u8]) -> Option<Vec<TableRecord>> {
    let num_tables = read_u16(font, 4)? as usize;
    let mut out = Vec::with_capacity(num_tables);
    for i in 0..num_tables {
        let base = 12 + i * 16;
        let tag_slice = font.get(base..base + 4)?;
        let mut tag = [0u8; 4];
        tag.copy_from_slice(tag_slice);
        let offset = read_u32(font, base + 8)? as usize;
        out.push(TableRecord { tag, offset });
    }
    Some(out)
}

fn cmap_subtable_offset(font: &[u8]) -> Option<usize> {
    let records = table_records(font)?;
    let cmap = records.iter().find(|r| &r.tag == b"cmap")?;
    let base = cmap.offset;
    let num_subtables = read_u16(font, base + 2)? as usize;
    let mut best: Option<(u32, usize)> = None;
    for i in 0..num_subtables {
        let rec = base + 4 + i * 8;
        let platform = read_u16(font, rec)?;
        let encoding = read_u16(font, rec + 2)?;
        let offset = read_u32(font, rec + 4)? as usize;
        let sub = base + offset;
        let format = read_u16(font, sub)?;
        // Prefer format 12 (full Unicode) then format 4 (BMP).
        let score = match (format, platform, encoding) {
            (12, 3, 10) => 100,
            (12, 0, 4) => 90,
            (12, 0, _) => 80,
            (4, 3, 1) => 70,
            (4, 0, _) => 60,
            (4, _, _) => 50,
            _ => 0,
        };
        if score > 0 && best.is_none_or(|(s, _)| score > s) {
            best = Some((score, sub));
        }
    }
    best.map(|(_, offset)| offset)
}

fn lookup_format4(font: &[u8], sub: usize, ch: u32) -> Option<u16> {
    if ch > 0xFFFF {
        return None;
    }
    let code = ch as u16;
    let seg_count = (read_u16(font, sub + 6)? / 2) as usize;
    let end_codes = sub + 14;
    let start_codes = end_codes + seg_count * 2 + 2;
    let id_deltas = start_codes + seg_count * 2;
    let id_range_offsets = id_deltas + seg_count * 2;
    for i in 0..seg_count {
        let end = read_u16(font, end_codes + i * 2)?;
        if code <= end {
            let start = read_u16(font, start_codes + i * 2)?;
            if code < start {
                return None;
            }
            let delta = read_u16(font, id_deltas + i * 2)?;
            let range_offset = read_u16(font, id_range_offsets + i * 2)?;
            if range_offset == 0 {
                return Some(code.wrapping_add(delta));
            }
            let glyph_offset = id_range_offsets
                + i * 2
                + usize::from(range_offset)
                + 2 * usize::from(code - start);
            let glyph = read_u16(font, glyph_offset)?;
            if glyph == 0 {
                return None;
            }
            return Some(glyph.wrapping_add(delta));
        }
    }
    None
}

fn lookup_format12(font: &[u8], sub: usize, ch: u32) -> Option<u16> {
    let num_groups = read_u32(font, sub + 12)? as usize;
    for i in 0..num_groups {
        let group = sub + 16 + i * 12;
        let start = read_u32(font, group)?;
        let end = read_u32(font, group + 4)?;
        if ch >= start && ch <= end {
            let glyph = read_u32(font, group + 8)?.checked_add(ch - start)?;
            return u16::try_from(glyph).ok();
        }
    }
    None
}

/// Returns `true` when the font has a non-zero glyph for `ch`.
#[must_use]
pub fn font_has_glyph(font: &[u8], ch: char) -> bool {
    let Some(sub) = cmap_subtable_offset(font) else {
        return false;
    };
    let Some(format) = read_u16(font, sub) else {
        return false;
    };
    let glyph = match format {
        4 => lookup_format4(font, sub, ch as u32),
        12 => lookup_format12(font, sub, ch as u32),
        _ => None,
    };
    glyph.is_some_and(|g| g != 0)
}

/// Resolves a character against a fallback chain of font blobs, returning the
/// first font index that has the glyph.
#[must_use]
pub fn resolve_glyph<'a>(fonts: &[&'a [u8]], ch: char) -> Option<&'a [u8]> {
    fonts.iter().copied().find(|font| font_has_glyph(font, ch))
}

/// Collects characters in `text` that the primary font does not cover.
#[must_use]
pub fn missing_glyphs(font: &[u8], text: &str) -> Vec<char> {
    let mut missing: Vec<char> = text
        .chars()
        .filter(|ch| !ch.is_whitespace() && !font_has_glyph(font, *ch))
        .collect();
    missing.sort_unstable();
    missing.dedup();
    missing
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_common_chinese_font_names() {
        assert_eq!(role_from_name("宋体"), Some(FontRole::Song));
        assert_eq!(role_from_name("SimSun"), Some(FontRole::Song));
        assert_eq!(role_from_name("黑体"), Some(FontRole::Hei));
        assert_eq!(role_from_name("SimHei"), Some(FontRole::Hei));
        assert_eq!(role_from_name("仿宋_GB2312"), Some(FontRole::FangSong));
        assert_eq!(role_from_name("FangSong"), Some(FontRole::FangSong));
        assert_eq!(role_from_name("楷体"), Some(FontRole::Kai));
        assert_eq!(role_from_name("KaiTi"), Some(FontRole::Kai));
        assert_eq!(role_from_name("Comic Sans"), None);
    }

    #[test]
    fn fallback_chain_starts_with_self_and_covers_all_roles() {
        for role in [
            FontRole::Song,
            FontRole::Hei,
            FontRole::FangSong,
            FontRole::Kai,
        ] {
            let chain = role.fallback_chain();
            assert_eq!(chain[0], role);
            assert_eq!(chain.len(), 4);
        }
    }

    #[test]
    fn cmap_covers_ascii_and_reports_missing() {
        let font: &[u8] = include_bytes!("../../../assets/fonts/PagellaSelfhosted.ttf");
        assert!(font_has_glyph(font, 'A'));
        assert!(font_has_glyph(font, '1'));
        assert!(!font_has_glyph(font, '\u{10FFFD}'));
        let missing = missing_glyphs(font, "Abc\u{10FFFD}");
        assert_eq!(missing, vec!['\u{10FFFD}']);
        let fonts = [font];
        assert_eq!(resolve_glyph(&fonts, 'A'), Some(font));
    }
}
