//! Minimal PDF font metrics, encodings, and embedded font program loading.

use std::collections::HashMap;
use std::sync::Arc;

use crate::document::Document;
use crate::geom::Matrix;
use crate::lexer::{Lexer, Token};
use crate::object::{Dict, Object};

/// Legacy predefined CMap families with multibyte encodings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LegacyCmap {
    /// Not a legacy multibyte predefined CMap.
    #[default]
    None,
    /// `GBK-EUC-H` / `GBK-EUC-V` and related GBK encodings.
    Gbk,
    /// `90ms-RKSJ-H` / `90ms-RKSJ-V` and related Shift-JIS encodings.
    ShiftJis,
    /// `B5pc-H` / `ETen-B5-H` / `HKscs-B5-H` and related Big5 encodings.
    Big5,
    /// `KSC-EUC-H` / `KSCpc-EUC-H` and related EUC-KR encodings.
    EucKr,
    /// `KSCms-UHC-H` / `KSCms-UHC-HW` Unified Hangul Code encodings.
    UhC,
    /// `Uni*-UTF8-H/V` predefined UTF-8 Unicode CMaps.
    Utf8,
}

/// The kind of embedded font program carried by a font dictionary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgramKind {
    /// TrueType (`/FontFile2`).
    TrueType,
    /// OpenType wrapper (`/FontFile3 /Subtype /OpenType`).
    OpenType,
    /// Bare Type 1C CFF (`/FontFile3 /Subtype /Type1C`).
    CffType1c,
    /// Bare CID-keyed CFF (`/FontFile3 /Subtype /CIDFontType0C`).
    CffCid,
    /// Type 1 PostScript font program (`/FontFile`).
    Type1,
}

/// Font information needed to advance, decode, and render text.
#[derive(Debug, Clone, Default)]
pub struct Font {
    /// Font subtype (`Type1`, `TrueType`, `Type0`, `Type3`, ...).
    pub subtype: String,
    /// BaseFont name.
    pub base_font: String,
    /// Whether codes are multi-byte CIDs (Type0).
    pub is_cid: bool,
    /// Default glyph width in 1000-unit glyph space.
    pub default_width: f64,
    /// Explicit glyph widths by code.
    pub widths: HashMap<u32, f64>,
    /// ToUnicode mapping.
    pub to_unicode: HashMap<u32, String>,
    /// Embedded font program, decoded and ready for a font parser.
    pub program: Option<Arc<Vec<u8>>>,
    /// Kind of the embedded font program.
    pub program_kind: Option<ProgramKind>,
    /// CID-to-GID map for Type0 fonts (identity when absent).
    pub cid_to_gid: Option<Vec<u16>>,
    /// Base encoding name for simple fonts.
    pub base_encoding: Option<String>,
    /// Encoding `/Differences` entries (code -> glyph name).
    pub differences: HashMap<u32, String>,
    /// Type3 `/CharProcs`: glyph name -> decoded content stream.
    pub char_procs: HashMap<String, Vec<u8>>,
    /// Type3 `/FontMatrix` (glyph space -> text space).
    pub font_matrix: Option<Matrix>,
    /// Type3 `/Resources` dictionary.
    pub resources: Option<Dict>,
    /// Writing mode from an embedded or named CMap (0 horizontal, 1 vertical).
    pub wmode: u8,
    /// CMap codespace ranges as raw big-endian low/high byte strings.
    pub cmap_code_ranges: Vec<(Vec<u8>, Vec<u8>)>,
    /// Byte width (2 for UCS-2/UTF-16, 4 for UTF-32) for predefined Unicode CMaps.
    pub unicode_cmap_width: u8,
    /// Legacy multibyte predefined CMap family when applicable.
    pub legacy_cmap: LegacyCmap,
    /// CMap CID ranges `(low, high, starting_cid)`.
    pub cid_ranges: Vec<(u32, u32, u32)>,
    /// CMap individual code-to-CID mappings.
    pub cid_chars: HashMap<u32, u32>,
    /// Vertical glyph metrics by CID `(w1_y, v_x, v_y)` in glyph units.
    pub vertical_metrics: HashMap<u32, (f64, f64, f64)>,
    /// Default vertical displacement `w1_y` (`DW2[1]`, default -1000).
    pub default_w1_y: f64,
    /// Default vertical origin `v_y` (`DW2[0]`, default 880).
    pub default_vy: f64,
}

impl Font {
    /// Builds font metrics and resources from a font dictionary.
    #[must_use]
    pub fn from_dict(document: &Document, dict: &Dict) -> Self {
        let subtype = dict.get_name("Subtype").unwrap_or_default().to_owned();
        let base_font = dict.get_name("BaseFont").unwrap_or_default().to_owned();
        let is_cid = subtype == "Type0";
        let mut font = Self {
            subtype: subtype.clone(),
            base_font,
            is_cid,
            default_width: if is_cid { 1000.0 } else { 500.0 },
            default_w1_y: if is_cid { -1000.0 } else { 0.0 },
            default_vy: if is_cid { 880.0 } else { 0.0 },
            ..Self::default()
        };

        if let Some(to_unicode) = dict.get("ToUnicode") {
            if let Ok(data) = document.decode_stream_object(to_unicode) {
                font.to_unicode = parse_to_unicode(&data);
            }
        }

        if let Some(encoding) = dict.get("Encoding").map(|value| document.resolve(value)) {
            match encoding {
                Object::Name(name) => {
                    if name == "Identity-V" || name.ends_with("-V") {
                        font.wmode = 1;
                    }
                    font.unicode_cmap_width = predefined_unicode_cmap_width(&name);
                    font.legacy_cmap = predefined_legacy_cmap(&name);
                    font.base_encoding = Some(name);
                }
                Object::Stream(stream) => {
                    if is_cid {
                        if let Ok(data) = crate::filters::decode_stream(&stream.dict, &stream.data)
                        {
                            parse_embedded_cmap(&data, &mut font);
                        }
                    }
                }
                Object::Dict(encoding_dict) => {
                    if let Some(base) = encoding_dict.get_name("BaseEncoding") {
                        font.base_encoding = Some(base.to_owned());
                    }
                    if let Some(array) = encoding_dict
                        .get("Differences")
                        .map(|value| document.resolve(value))
                        .and_then(|value| match value {
                            Object::Array(items) => Some(items),
                            _ => None,
                        })
                    {
                        let mut current = 0u32;
                        for item in &array {
                            match document.resolve(item) {
                                Object::Integer(value) if value >= 0 => current = value as u32,
                                Object::Name(name) => {
                                    font.differences.insert(current, name);
                                    current = current.saturating_add(1);
                                }
                                _ => {}
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        if is_cid {
            if let Some(descendant) = descendant_font(document, dict) {
                if let Some(default_width) = descendant.get_f64("DW") {
                    font.default_width = default_width;
                }
                if let Some(Object::Array(items)) = descendant.get("W").map(|v| document.resolve(v))
                {
                    parse_cid_widths(document, &items, &mut font.widths);
                }
                if let Some(Object::Array(items)) =
                    descendant.get("DW2").map(|value| document.resolve(value))
                {
                    let values: Vec<f64> = items
                        .iter()
                        .filter_map(|value| document.resolve(value).as_f64())
                        .collect();
                    if values.len() >= 2 {
                        font.default_vy = values[0];
                        font.default_w1_y = values[1];
                    }
                }
                if let Some(Object::Array(items)) =
                    descendant.get("W2").map(|value| document.resolve(value))
                {
                    parse_cid_vertical_metrics(document, &items, &mut font.vertical_metrics);
                }
                if let Some(map) = descendant.get("CIDToGIDMap") {
                    match document.resolve(map) {
                        Object::Stream(stream) => {
                            if let Ok(data) =
                                crate::filters::decode_stream(&stream.dict, &stream.data)
                            {
                                let entries: Vec<u16> = data
                                    .chunks(2)
                                    .map(|chunk| {
                                        let high = u16::from(chunk[0]);
                                        let low = chunk.get(1).map_or(0, |byte| u16::from(*byte));
                                        (high << 8) | low
                                    })
                                    .collect();
                                font.cid_to_gid = Some(entries);
                            }
                        }
                        Object::Name(name) if name == "Identity" => {}
                        _ => {}
                    }
                }
                let descriptor_dict = descendant
                    .get("FontDescriptor")
                    .map(|value| document.resolve(value))
                    .and_then(|value| match value {
                        Object::Dict(descriptor) => Some(descriptor),
                        _ => None,
                    });
                if let Some(descriptor) = descriptor_dict {
                    if let Some(missing) = descriptor.get_f64("MissingWidth") {
                        font.default_width = missing;
                    }
                    font.load_program(document, &descriptor);
                }
            }
        } else {
            let descriptor = dict
                .get("FontDescriptor")
                .map(|value| document.resolve(value))
                .and_then(|value| match value {
                    Object::Dict(descriptor) => Some(descriptor),
                    _ => None,
                });
            if let Some(descriptor) = descriptor {
                if let Some(missing) = descriptor.get_f64("MissingWidth") {
                    font.default_width = missing;
                }
                font.load_program(document, &descriptor);
            }
            let first_char = dict.get_int("FirstChar").unwrap_or(0).max(0) as u32;
            if let Some(Object::Array(widths)) =
                dict.get("Widths").map(|value| document.resolve(value))
            {
                for (index, item) in widths.iter().enumerate() {
                    if let Some(width) = document.resolve(item).as_f64() {
                        font.widths.insert(first_char + index as u32, width);
                    }
                }
            }
        }

        if subtype == "Type3" {
            if let Some(Object::Array(values)) =
                dict.get("FontMatrix").map(|value| document.resolve(value))
            {
                let numbers: Vec<f64> = values
                    .iter()
                    .filter_map(|value| document.resolve(value).as_f64())
                    .collect();
                if numbers.len() >= 6 {
                    font.font_matrix = Some(Matrix::new(
                        numbers[0], numbers[1], numbers[2], numbers[3], numbers[4], numbers[5],
                    ));
                }
            }
            if let Some(Object::Dict(char_procs)) =
                dict.get("CharProcs").map(|value| document.resolve(value))
            {
                for (name, reference) in char_procs.entries() {
                    if let Ok(data) = document.decode_stream_object(reference) {
                        font.char_procs.insert(name.clone(), data);
                    }
                }
            }
            if let Some(Object::Dict(resources)) =
                dict.get("Resources").map(|value| document.resolve(value))
            {
                font.resources = Some(resources);
            }
        }

        font
    }

    fn load_program(&mut self, document: &Document, descriptor: &Dict) {
        let stream_from = |key: &str| -> Option<(Vec<u8>, Dict)> {
            let object = descriptor.get(key)?;
            match document.resolve(object) {
                Object::Stream(stream) => {
                    let data = crate::filters::decode_stream(&stream.dict, &stream.data).ok()?;
                    Some((data, stream.dict))
                }
                _ => None,
            }
        };
        if let Some((data, _)) = stream_from("FontFile2") {
            self.program = Some(Arc::new(data));
            self.program_kind = Some(ProgramKind::TrueType);
            return;
        }
        if let Some((data, stream_dict)) = stream_from("FontFile3") {
            let kind = match stream_dict.get_name("Subtype") {
                Some("OpenType") => ProgramKind::OpenType,
                Some("CIDFontType0C") => ProgramKind::CffCid,
                Some("Type1C") | None => ProgramKind::CffType1c,
                Some(_) => ProgramKind::CffType1c,
            };
            self.program = Some(Arc::new(data));
            self.program_kind = Some(kind);
            return;
        }
        if let Some((data, _)) = stream_from("FontFile") {
            self.program = Some(Arc::new(data));
            self.program_kind = Some(ProgramKind::Type1);
        }
    }

    /// Splits a string operand into character codes.
    #[must_use]
    pub fn decode_codes(&self, bytes: &[u8]) -> Vec<u32> {
        if !self.is_cid {
            return bytes.iter().map(|byte| u32::from(*byte)).collect();
        }
        if self.legacy_cmap != LegacyCmap::None && self.cmap_code_ranges.is_empty() {
            return decode_legacy_codes(bytes, self.legacy_cmap);
        }
        if self.unicode_cmap_width == 4 {
            return bytes
                .chunks(4)
                .map(|chunk| {
                    let mut value = 0u32;
                    for &byte in chunk {
                        value = (value << 8) | u32::from(byte);
                    }
                    value
                })
                .collect();
        }
        if self.unicode_cmap_width == 2 {
            let mut codes = Vec::with_capacity(bytes.len().div_ceil(2));
            let mut index = 0usize;
            while index + 1 < bytes.len() {
                let unit = (u32::from(bytes[index]) << 8) | u32::from(bytes[index + 1]);
                index += 2;
                if (0xD800..=0xDBFF).contains(&unit) && index + 1 < bytes.len() {
                    let low = (u32::from(bytes[index]) << 8) | u32::from(bytes[index + 1]);
                    if (0xDC00..=0xDFFF).contains(&low) {
                        index += 2;
                        codes.push(0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00));
                        continue;
                    }
                }
                codes.push(unit);
            }
            if index < bytes.len() {
                codes.push(u32::from(bytes[index]));
            }
            return codes;
        }
        if self.cmap_code_ranges.is_empty() {
            return bytes
                .chunks(2)
                .map(|chunk| {
                    let code = if chunk.len() == 2 {
                        (u32::from(chunk[0]) << 8) | u32::from(chunk[1])
                    } else {
                        u32::from(chunk[0])
                    };
                    self.cid_for_code(code)
                })
                .collect();
        }
        let mut codes = Vec::new();
        let mut position = 0usize;
        while position < bytes.len() {
            let mut matched = None;
            for (low, high) in &self.cmap_code_ranges {
                let length = low.len();
                if length == 0 || length != high.len() || position + length > bytes.len() {
                    continue;
                }
                let code = hex_bytes_to_u32(&bytes[position..position + length]);
                let start = hex_bytes_to_u32(low);
                let end = hex_bytes_to_u32(high);
                if code >= start && code <= end {
                    matched = Some((length, code));
                    break;
                }
            }
            let (length, code) = matched.unwrap_or_else(|| {
                let length = if position + 2 <= bytes.len() { 2 } else { 1 };
                (
                    length,
                    hex_bytes_to_u32(&bytes[position..position + length]),
                )
            });
            codes.push(self.cid_for_code(code));
            position += length;
        }
        codes
    }

    /// Returns whether this font uses vertical writing mode.
    #[must_use]
    pub fn is_vertical(&self) -> bool {
        self.wmode != 0
    }

    /// Returns vertical metrics `(w1_y, v_x, v_y)` for a CID in glyph units.
    #[must_use]
    pub fn vertical_metrics(&self, code: u32) -> (f64, f64, f64) {
        if let Some(metrics) = self.vertical_metrics.get(&code) {
            return *metrics;
        }
        (self.default_w1_y, self.width(code) / 2.0, self.default_vy)
    }

    fn cid_for_code(&self, code: u32) -> u32 {
        for &(low, high, start) in &self.cid_ranges {
            if code >= low && code <= high {
                return start.saturating_add(code - low);
            }
        }
        self.cid_chars.get(&code).copied().unwrap_or(code)
    }

    /// Returns the glyph width for a code in 1000-unit glyph space.
    #[must_use]
    pub fn width(&self, code: u32) -> f64 {
        self.widths
            .get(&code)
            .copied()
            .unwrap_or(self.default_width)
    }

    /// Returns the Unicode text for a code when a ToUnicode map exists.
    #[must_use]
    pub fn unicode(&self, code: u32) -> Option<&str> {
        self.to_unicode.get(&code).map(String::as_str)
    }

    /// Returns the glyph name for a simple-font code using `/Differences` or
    /// the declared base encoding.
    #[must_use]
    pub fn glyph_name_for_code(&self, code: u32) -> Option<String> {
        if let Some(name) = self.differences.get(&code) {
            return Some(name.clone());
        }
        let encoding = self.base_encoding.as_deref().unwrap_or("StandardEncoding");
        base_glyph_name(encoding, code)
    }

    /// Maps a simple-font character code to a Unicode scalar value using the
    /// ToUnicode map, `/Differences`, or the declared base encoding.
    #[must_use]
    pub fn unicode_for_code(&self, code: u32) -> Option<char> {
        if let Some(text) = self.to_unicode.get(&code) {
            if let Some(ch) = text.chars().next() {
                return Some(ch);
            }
        }
        if let Some(name) = self.differences.get(&code) {
            if let Some(ch) = glyph_name_to_unicode(name) {
                return Some(ch);
            }
        }
        if let Some(encoding) = &self.base_encoding {
            match encoding.as_str() {
                "WinAnsiEncoding" | "MacRomanEncoding" | "StandardEncoding" => {
                    if let Some(ch) = win_ansi_char(code) {
                        return Some(ch);
                    }
                }
                _ => {}
            }
        }
        if self.unicode_cmap_width > 0 {
            if let Some(ch) = char::from_u32(code) {
                return Some(ch);
            }
        }
        if self.legacy_cmap == LegacyCmap::Utf8 {
            return char::from_u32(code);
        }
        if self.legacy_cmap != LegacyCmap::None {
            let encoding = match self.legacy_cmap {
                LegacyCmap::Gbk => encoding_rs::GBK,
                LegacyCmap::ShiftJis => encoding_rs::SHIFT_JIS,
                LegacyCmap::Big5 => encoding_rs::BIG5,
                LegacyCmap::EucKr | LegacyCmap::UhC => encoding_rs::EUC_KR,
                LegacyCmap::None | LegacyCmap::Utf8 => unreachable!(),
            };
            let bytes = if code <= 0xFF {
                vec![code as u8]
            } else {
                vec![((code >> 8) & 0xFF) as u8, (code & 0xFF) as u8]
            };
            let (decoded, _, _) = encoding.decode(&bytes);
            if let Some(ch) = decoded.chars().next() {
                return Some(ch);
            }
        }
        if (0x20..=0x7E).contains(&code) || (0xA0..=0xFF).contains(&code) {
            char::from_u32(code)
        } else {
            None
        }
    }
}

fn predefined_legacy_cmap(name: &str) -> LegacyCmap {
    match name {
        "GBK-EUC-H" | "GBK-EUC-V" | "GBKp-EUC-H" | "GBKp-EUC-V" => LegacyCmap::Gbk,
        "90ms-RKSJ-H" | "90ms-RKSJ-V" | "90msp-RKSJ-H" | "90msp-RKSJ-V" | "90pv-RKSJ-H"
        | "90pv-RKSJ-V" | "83pv-RKSJ-H" | "83pv-RKSJ-V" => LegacyCmap::ShiftJis,
        "B5pc-H" | "B5pc-V" | "ETen-B5-H" | "ETen-B5-V" | "ETenms-B5-H" | "ETenms-B5-V"
        | "HKscs-B5-H" | "HKscs-B5-V" => LegacyCmap::Big5,
        "KSC-EUC-H" | "KSC-EUC-V" | "KSCpc-EUC-H" | "KSCpc-EUC-V" => LegacyCmap::EucKr,
        "KSCms-UHC-H" | "KSCms-UHC-V" | "KSCms-UHC-HW" | "KSCms-UHC-HV" => LegacyCmap::UhC,
        "Uni-Utf8-H" | "Uni-Utf8-V" | "UniJIS-UTF8-H" | "UniJIS-UTF8-V" | "UniGB-UTF8-H"
        | "UniGB-UTF8-V" | "UniCNS-UTF8-H" | "UniCNS-UTF8-V" | "UniKS-UTF8-H" | "UniKS-UTF8-V" => {
            LegacyCmap::Utf8
        }
        _ => LegacyCmap::None,
    }
}

fn decode_legacy_codes(bytes: &[u8], encoding: LegacyCmap) -> Vec<u32> {
    if encoding == LegacyCmap::Utf8 {
        return String::from_utf8_lossy(bytes)
            .chars()
            .map(u32::from)
            .collect();
    }
    let mut codes = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        let first = bytes[index];
        let second = bytes.get(index + 1).copied();
        let pair = || second.map(|value| (u32::from(first) << 8) | u32::from(value));
        let (width, code) = match encoding {
            LegacyCmap::Gbk if (0x81..=0xFE).contains(&first) && second.is_some() => {
                (2, pair().unwrap_or(0))
            }
            LegacyCmap::ShiftJis
                if ((0x81..=0x9F).contains(&first) || (0xE0..=0xFC).contains(&first))
                    && second.is_some() =>
            {
                (2, pair().unwrap_or(0))
            }
            LegacyCmap::Big5
                if (0x81..=0xFE).contains(&first)
                    && second.is_some_and(|value| {
                        (0x40..=0x7E).contains(&value) || (0xA1..=0xFE).contains(&value)
                    }) =>
            {
                (2, pair().unwrap_or(0))
            }
            LegacyCmap::EucKr
                if (0xA1..=0xFE).contains(&first)
                    && second.is_some_and(|value| (0xA1..=0xFE).contains(&value)) =>
            {
                (2, pair().unwrap_or(0))
            }
            LegacyCmap::UhC
                if (0x81..=0xFE).contains(&first)
                    && second.is_some_and(|value| {
                        (0x41..=0x5A).contains(&value)
                            || (0x61..=0x7A).contains(&value)
                            || (0x81..=0xFE).contains(&value)
                    }) =>
            {
                (2, pair().unwrap_or(0))
            }
            LegacyCmap::None | LegacyCmap::Utf8 => (1, u32::from(first)),
            _ => (1, u32::from(first)),
        };
        codes.push(code);
        index += width;
    }
    codes
}

fn predefined_unicode_cmap_width(name: &str) -> u8 {
    if !name.starts_with("Uni") {
        return 0;
    }
    if name.contains("-UTF32") {
        4
    } else if name.contains("-UTF16") || name.contains("-UCS2") {
        2
    } else {
        0
    }
}

fn descendant_font(document: &Document, dict: &Dict) -> Option<Dict> {
    let descendant = dict.get("DescendantFonts")?;
    let resolved = document.resolve(descendant);
    let Object::Array(items) = resolved else {
        return None;
    };
    let first = document.resolve(items.first()?);
    match first {
        Object::Dict(dict) => Some(dict),
        _ => None,
    }
}

fn parse_cid_vertical_metrics(
    document: &Document,
    items: &[Object],
    metrics: &mut HashMap<u32, (f64, f64, f64)>,
) {
    let mut index = 0usize;
    while index + 1 < items.len() {
        let first = match document.resolve(&items[index]).as_int() {
            Some(value) if value >= 0 => value as u32,
            _ => {
                index += 1;
                continue;
            }
        };
        match document.resolve(&items[index + 1]) {
            Object::Array(values) => {
                for (offset, chunk) in values.chunks(3).enumerate() {
                    if let [a, b, c] = chunk {
                        if let (Some(w1y), Some(vx), Some(vy)) = (
                            document.resolve(a).as_f64(),
                            document.resolve(b).as_f64(),
                            document.resolve(c).as_f64(),
                        ) {
                            metrics.insert(first + offset as u32, (w1y, vx, vy));
                        }
                    }
                }
                index += 2;
            }
            Object::Integer(last) if last >= 0 => {
                if index + 4 < items.len() {
                    let values: Option<Vec<f64>> = items[index + 2..index + 5]
                        .iter()
                        .map(|value| document.resolve(value).as_f64())
                        .collect();
                    if let Some(values) = values {
                        let last = (last as u32).min(first + 65_536);
                        for code in first..=last {
                            metrics.insert(code, (values[0], values[1], values[2]));
                        }
                    }
                }
                index += 5;
            }
            _ => index += 1,
        }
    }
}

fn parse_embedded_cmap(data: &[u8], font: &mut Font) {
    let mut lexer = Lexer::new(data);
    let mut mode = 0u8;
    let mut low: Option<Vec<u8>> = None;
    let mut strings: Vec<Vec<u8>> = Vec::new();
    loop {
        match lexer.next_token() {
            Token::Eof => break,
            Token::Keyword(keyword) => match keyword.as_str() {
                "begincodespacerange" => mode = 1,
                "endcodespacerange" | "endcidrange" | "endcidchar" | "endbfchar" | "endbfrange" => {
                    mode = 0;
                    low = None;
                    strings.clear();
                }
                "begincidrange" => mode = 2,
                "begincidchar" => mode = 3,
                "beginbfchar" | "beginbfrange" => mode = 4,
                _ => {}
            },
            Token::Name(name) if name == "WMode" => {
                if let Token::Integer(value) = lexer.next_token() {
                    font.wmode = u8::from(value != 0);
                }
            }
            Token::String(bytes) if mode == 1 => {
                if let Some(low_bytes) = low.take() {
                    font.cmap_code_ranges.push((low_bytes, bytes));
                } else {
                    low = Some(bytes);
                }
            }
            Token::String(bytes) if mode == 2 => strings.push(bytes),
            Token::String(bytes) if mode == 3 => low = Some(bytes),
            Token::Integer(value) if value >= 0 && mode == 2 => {
                if strings.len() >= 2 {
                    let low_code = hex_bytes_to_u32(&strings[0]);
                    let high_code = hex_bytes_to_u32(&strings[1]);
                    font.cid_ranges.push((low_code, high_code, value as u32));
                    strings.clear();
                }
            }
            Token::Integer(value) if value >= 0 && mode == 3 => {
                if let Some(code) = low.take() {
                    font.cid_chars.insert(hex_bytes_to_u32(&code), value as u32);
                }
            }
            _ => {}
        }
    }
}

fn parse_cid_widths(document: &Document, items: &[Object], widths: &mut HashMap<u32, f64>) {
    let mut index = 0usize;
    while index + 1 < items.len() {
        let first = match document.resolve(&items[index]).as_int() {
            Some(value) if value >= 0 => value as u32,
            _ => {
                index += 1;
                continue;
            }
        };
        match document.resolve(&items[index + 1]) {
            Object::Array(values) => {
                for (offset, value) in values.iter().enumerate() {
                    if let Some(width) = document.resolve(value).as_f64() {
                        widths.insert(first + offset as u32, width);
                    }
                }
                index += 2;
            }
            Object::Integer(last) if last >= 0 => {
                if index + 2 < items.len() {
                    if let Some(width) = document.resolve(&items[index + 2]).as_f64() {
                        let last = last as u32;
                        for code in first..=last.min(first + 65_536) {
                            widths.insert(code, width);
                        }
                    }
                }
                index += 3;
            }
            _ => index += 1,
        }
    }
}

fn hex_bytes_to_u32(bytes: &[u8]) -> u32 {
    let mut value = 0u32;
    for &byte in bytes.iter().take(4) {
        value = (value << 8) | u32::from(byte);
    }
    value
}

fn utf16be_to_string(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks(2)
        .map(|chunk| {
            let high = u16::from(chunk[0]);
            let low = chunk.get(1).map_or(0, |byte| u16::from(*byte));
            (high << 8) | low
        })
        .collect();
    char::decode_utf16(units)
        .map(|result| result.unwrap_or('\u{FFFD}'))
        .collect()
}

fn parse_to_unicode(data: &[u8]) -> HashMap<u32, String> {
    let mut map = HashMap::new();
    let mut lexer = Lexer::new(data);
    loop {
        match lexer.next_token() {
            Token::Eof => break,
            Token::Keyword(keyword) if keyword == "beginbfchar" => {
                while let Token::String(source) = lexer.next_token() {
                    let Token::String(target) = lexer.next_token() else {
                        break;
                    };
                    map.insert(hex_bytes_to_u32(&source), utf16be_to_string(&target));
                }
            }
            Token::Keyword(keyword) if keyword == "beginbfrange" => {
                while let Token::String(low) = lexer.next_token() {
                    let Token::String(high) = lexer.next_token() else {
                        break;
                    };
                    let low = hex_bytes_to_u32(&low);
                    let high = hex_bytes_to_u32(&high);
                    match lexer.next_token() {
                        Token::String(target) => {
                            let mut units = utf16be_to_string(&target)
                                .encode_utf16()
                                .collect::<Vec<u16>>();
                            for code in low..=high.min(low + 65_536) {
                                let text: String = char::decode_utf16(units.iter().copied())
                                    .map(|result| result.unwrap_or('\u{FFFD}'))
                                    .collect();
                                map.insert(code, text);
                                if let Some(last) = units.last_mut() {
                                    *last = last.saturating_add(1);
                                }
                            }
                        }
                        Token::ArrayOpen => {
                            let mut offset = 0u32;
                            loop {
                                match lexer.next_token() {
                                    Token::String(target) => {
                                        if low + offset <= high {
                                            map.insert(low + offset, utf16be_to_string(&target));
                                        }
                                        offset += 1;
                                    }
                                    Token::ArrayClose => break,
                                    Token::Eof => break,
                                    _ => {}
                                }
                            }
                        }
                        _ => break,
                    }
                }
            }
            _ => {}
        }
    }
    map
}

/// Returns the StandardEncoding glyph name for a character code.
#[must_use]
pub fn standard_encoding_name(code: u32) -> Option<String> {
    if let Some(name) = ascii_glyph_name(code) {
        return Some(name.to_owned());
    }
    if (0x41..=0x5A).contains(&code) || (0x61..=0x7A).contains(&code) {
        return char::from_u32(code).map(String::from);
    }
    if (0xA0..=0xFF).contains(&code) {
        if let Some(name) = win_ansi_glyph_name(code) {
            return Some(name.to_owned());
        }
    }
    None
}

fn base_glyph_name(encoding: &str, code: u32) -> Option<String> {
    if encoding == "StandardEncoding" {
        return standard_encoding_name(code);
    }
    if matches!(
        encoding,
        "WinAnsiEncoding" | "MacRomanEncoding" | "StandardEncoding"
    ) {
        if let Some(name) = ascii_glyph_name(code) {
            return Some(name.to_owned());
        }
        if encoding == "WinAnsiEncoding" {
            if let Some(name) = win_ansi_glyph_name(code) {
                return Some(name.to_owned());
            }
        }
    }
    if (0x41..=0x5A).contains(&code) || (0x61..=0x7A).contains(&code) {
        return char::from_u32(code).map(String::from);
    }
    None
}

fn ascii_glyph_name(code: u32) -> Option<&'static str> {
    Some(match code {
        32 => "space",
        33 => "exclam",
        34 => "quotedbl",
        35 => "numbersign",
        36 => "dollar",
        37 => "percent",
        38 => "ampersand",
        39 => "quotesingle",
        40 => "parenleft",
        41 => "parenright",
        42 => "asterisk",
        43 => "plus",
        44 => "comma",
        45 => "hyphen",
        46 => "period",
        47 => "slash",
        48 => "zero",
        49 => "one",
        50 => "two",
        51 => "three",
        52 => "four",
        53 => "five",
        54 => "six",
        55 => "seven",
        56 => "eight",
        57 => "nine",
        58 => "colon",
        59 => "semicolon",
        60 => "less",
        61 => "equal",
        62 => "greater",
        63 => "question",
        64 => "at",
        91 => "bracketleft",
        92 => "backslash",
        93 => "bracketright",
        94 => "asciicircum",
        95 => "underscore",
        96 => "grave",
        123 => "braceleft",
        124 => "bar",
        125 => "braceright",
        126 => "asciitilde",
        _ => return None,
    })
}

fn win_ansi_glyph_name(code: u32) -> Option<&'static str> {
    if (0xC0..=0xFF).contains(&code) {
        return LATIN1_GLYPH_NAMES.get((code - 0xC0) as usize).copied();
    }
    Some(match code {
        0x80 => "Euro",
        0x82 => "quotesinglbase",
        0x83 => "florin",
        0x84 => "quotedblbase",
        0x85 => "ellipsis",
        0x86 => "dagger",
        0x87 => "daggerdbl",
        0x88 => "circumflex",
        0x89 => "perthousand",
        0x8A => "Scaron",
        0x8B => "guilsinglleft",
        0x8C => "OE",
        0x8E => "Zcaron",
        0x91 => "quoteleft",
        0x92 => "quoteright",
        0x93 => "quotedblleft",
        0x94 => "quotedblright",
        0x95 => "bullet",
        0x96 => "endash",
        0x97 => "emdash",
        0x98 => "tilde",
        0x99 => "trademark",
        0x9A => "scaron",
        0x9B => "guilsinglright",
        0x9C => "oe",
        0x9E => "zcaron",
        0x9F => "Ydieresis",
        0xA0 => "space",
        0xA1 => "exclamdown",
        0xA2 => "cent",
        0xA3 => "sterling",
        0xA4 => "currency",
        0xA5 => "yen",
        0xA6 => "brokenbar",
        0xA7 => "section",
        0xA8 => "dieresis",
        0xA9 => "copyright",
        0xAA => "ordfeminine",
        0xAB => "guillemotleft",
        0xAC => "logicalnot",
        0xAD => "hyphen",
        0xAE => "registered",
        0xAF => "macron",
        0xB0 => "degree",
        0xB1 => "plusminus",
        0xB2 => "twosuperior",
        0xB3 => "threesuperior",
        0xB4 => "acute",
        0xB5 => "mu",
        0xB6 => "paragraph",
        0xB7 => "periodcentered",
        0xB8 => "cedilla",
        0xB9 => "onesuperior",
        0xBA => "ordmasculine",
        0xBB => "guillemotright",
        0xBC => "onequarter",
        0xBD => "onehalf",
        0xBE => "threequarters",
        0xBF => "questiondown",
        _ => return None,
    })
}

const LATIN1_GLYPH_NAMES: [&str; 64] = [
    "Agrave",
    "Aacute",
    "Acircumflex",
    "Atilde",
    "Adieresis",
    "Aring",
    "AE",
    "Ccedilla",
    "Egrave",
    "Eacute",
    "Ecircumflex",
    "Edieresis",
    "Igrave",
    "Iacute",
    "Icircumflex",
    "Idieresis",
    "Eth",
    "Ntilde",
    "Ograve",
    "Oacute",
    "Ocircumflex",
    "Otilde",
    "Odieresis",
    "multiply",
    "Oslash",
    "Ugrave",
    "Uacute",
    "Ucircumflex",
    "Udieresis",
    "Yacute",
    "Thorn",
    "germandbls",
    "agrave",
    "aacute",
    "acircumflex",
    "atilde",
    "adieresis",
    "aring",
    "ae",
    "ccedilla",
    "egrave",
    "eacute",
    "ecircumflex",
    "edieresis",
    "igrave",
    "iacute",
    "icircumflex",
    "idieresis",
    "eth",
    "ntilde",
    "ograve",
    "oacute",
    "ocircumflex",
    "otilde",
    "odieresis",
    "divide",
    "oslash",
    "ugrave",
    "uacute",
    "ucircumflex",
    "udieresis",
    "yacute",
    "thorn",
    "ydieresis",
];

fn win_ansi_char(code: u32) -> Option<char> {
    match code {
        0x80 => Some('\u{20AC}'),
        0x82 => Some('\u{201A}'),
        0x83 => Some('\u{0192}'),
        0x84 => Some('\u{201E}'),
        0x85 => Some('\u{2026}'),
        0x86 => Some('\u{2020}'),
        0x87 => Some('\u{2021}'),
        0x88 => Some('\u{02C6}'),
        0x89 => Some('\u{2030}'),
        0x8A => Some('\u{0160}'),
        0x8B => Some('\u{2039}'),
        0x8C => Some('\u{0152}'),
        0x8E => Some('\u{017D}'),
        0x91 => Some('\u{2018}'),
        0x92 => Some('\u{2019}'),
        0x93 => Some('\u{201C}'),
        0x94 => Some('\u{201D}'),
        0x95 => Some('\u{2022}'),
        0x96 => Some('\u{2013}'),
        0x97 => Some('\u{2014}'),
        0x98 => Some('\u{02DC}'),
        0x99 => Some('\u{2122}'),
        0x9A => Some('\u{0161}'),
        0x9B => Some('\u{203A}'),
        0x9C => Some('\u{0153}'),
        0x9E => Some('\u{017E}'),
        0x9F => Some('\u{0178}'),
        _ => {
            if (0x20..=0x7E).contains(&code) || (0xA0..=0xFF).contains(&code) {
                char::from_u32(code)
            } else {
                None
            }
        }
    }
}

fn glyph_name_to_unicode(name: &str) -> Option<char> {
    if name.chars().count() == 1 {
        return name.chars().next();
    }
    if let Some(hex) = name.strip_prefix("uni") {
        if hex.len() == 4 {
            return u32::from_str_radix(hex, 16).ok().and_then(char::from_u32);
        }
    }
    if let Some(hex) = name.strip_prefix('u') {
        if (4..=6).contains(&hex.len()) {
            return u32::from_str_radix(hex, 16).ok().and_then(char::from_u32);
        }
    }
    let ch = match name {
        "space" => ' ',
        "exclam" => '!',
        "quotedbl" => '"',
        "numbersign" => '#',
        "dollar" => '$',
        "percent" => '%',
        "ampersand" => '&',
        "quotesingle" => '\'',
        "parenleft" => '(',
        "parenright" => ')',
        "asterisk" => '*',
        "plus" => '+',
        "comma" => ',',
        "hyphen" | "minus" => '-',
        "period" => '.',
        "slash" => '/',
        "zero" => '0',
        "one" => '1',
        "two" => '2',
        "three" => '3',
        "four" => '4',
        "five" => '5',
        "six" => '6',
        "seven" => '7',
        "eight" => '8',
        "nine" => '9',
        "colon" => ':',
        "semicolon" => ';',
        "less" => '<',
        "equal" => '=',
        "greater" => '>',
        "question" => '?',
        "at" => '@',
        "bracketleft" => '[',
        "backslash" => '\\',
        "bracketright" => ']',
        "asciicircum" => '^',
        "underscore" => '_',
        "grave" => '`',
        "braceleft" => '{',
        "bar" => '|',
        "braceright" => '}',
        "asciitilde" => '~',
        "bullet" => '\u{2022}',
        "endash" => '\u{2013}',
        "emdash" => '\u{2014}',
        "quoteleft" => '\u{2018}',
        "quoteright" => '\u{2019}',
        "quotedblleft" => '\u{201C}',
        "quotedblright" => '\u{201D}',
        "ellipsis" => '\u{2026}',
        "fi" => '\u{FB01}',
        "fl" => '\u{FB02}',
        "dagger" => '\u{2020}',
        "daggerdbl" => '\u{2021}',
        "perthousand" => '\u{2030}',
        "guilsinglleft" => '\u{2039}',
        "guilsinglright" => '\u{203A}',
        "trademark" => '\u{2122}',
        "Euro" => '\u{20AC}',
        "germandbls" => '\u{00DF}',
        _ => return None,
    };
    Some(ch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_codes() {
        let font = Font {
            is_cid: true,
            ..Font::default()
        };
        assert_eq!(
            font.decode_codes(&[0x00, 0x41, 0x4e, 0x2d]),
            vec![0x41, 0x4e2d]
        );
        let simple = Font::default();
        assert_eq!(simple.decode_codes(b"AB"), vec![65, 66]);
    }

    #[test]
    fn decodes_embedded_cmap_and_vertical_metrics() {
        let cmap = b"%!PS-Adobe-3.0\n/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/WMode 1 def\n2 begincodespacerange\n<00> <7F>\n<8000> <80FF>\nendcodespacerange\n2 begincidrange\n<20> <7E> 32\n<801E> <8040> 230\nendcidrange\n1 begincidchar\n<8060> 999\nendcidchar\nendcmap";
        let mut font = Font {
            is_cid: true,
            default_width: 1000.0,
            default_w1_y: -1000.0,
            default_vy: 880.0,
            ..Font::default()
        };
        parse_embedded_cmap(cmap, &mut font);
        assert!(font.is_vertical());
        assert_eq!(
            font.decode_codes(&[0x74, 0x6f, 0x80, 0x1e, 0x80, 0x60]),
            vec![0x74, 0x6f, 230, 999]
        );
        assert_eq!(font.vertical_metrics(32), (-1000.0, 500.0, 880.0));
        font.vertical_metrics.insert(32, (-900.0, 400.0, 800.0));
        assert_eq!(font.vertical_metrics(32), (-900.0, 400.0, 800.0));
    }

    #[test]
    fn predefined_unicode_cmap_decodes_codes_and_unicode() {
        let font = Font {
            is_cid: true,
            unicode_cmap_width: predefined_unicode_cmap_width("UniJIS-UTF16-V"),
            ..Font::default()
        };
        assert_eq!(
            font.decode_codes(&[0x30, 0x42, 0xD8, 0x3D, 0xDE, 0x00]),
            vec![0x3042, 0x1F600]
        );
        assert_eq!(font.unicode_for_code(0x3042), Some('あ'));
        let ucs2 = Font {
            is_cid: true,
            unicode_cmap_width: predefined_unicode_cmap_width("UniJIS-UCS2-H"),
            ..Font::default()
        };
        assert_eq!(
            ucs2.decode_codes(&[0x30, 0x6B, 0x30, 0x70]),
            vec![0x306B, 0x3070]
        );
        assert_eq!(ucs2.unicode_for_code(0x6B), Some('k'));
        let utf32 = Font {
            is_cid: true,
            unicode_cmap_width: predefined_unicode_cmap_width("UniGB-UTF32-H"),
            ..Font::default()
        };
        assert_eq!(utf32.decode_codes(&[0x00, 0x00, 0x4E, 0x2D]), vec![0x4E2D]);
    }

    #[test]
    fn legacy_predefined_cmap_decodes_and_maps_unicode() {
        let gbk = Font {
            is_cid: true,
            legacy_cmap: predefined_legacy_cmap("GBK-EUC-H"),
            ..Font::default()
        };
        assert_eq!(
            gbk.decode_codes(&[0x41, 0xD6, 0xD0, 0xCE, 0xC4]),
            vec![0x41, 0xD6D0, 0xCEC4]
        );
        assert_eq!(gbk.unicode_for_code(0xD6D0), Some('中'));
        let shift_jis = Font {
            is_cid: true,
            legacy_cmap: predefined_legacy_cmap("90ms-RKSJ-V"),
            ..Font::default()
        };
        assert_eq!(
            shift_jis.decode_codes(&[0x82, 0xA0, 0x41, 0xB1]),
            vec![0x82A0, 0x41, 0xB1]
        );
        assert_eq!(shift_jis.unicode_for_code(0x82A0), Some('あ'));
        let big5 = Font {
            is_cid: true,
            legacy_cmap: predefined_legacy_cmap("ETen-B5-H"),
            ..Font::default()
        };
        assert_eq!(big5.decode_codes(&[0x41, 0xA4, 0xA4]), vec![0x41, 0xA4A4]);
        assert_eq!(big5.unicode_for_code(0xA4A4), Some('中'));
        let euc_kr = Font {
            is_cid: true,
            legacy_cmap: predefined_legacy_cmap("KSC-EUC-H"),
            ..Font::default()
        };
        assert_eq!(euc_kr.decode_codes(&[0xB0, 0xA1, 0x41]), vec![0xB0A1, 0x41]);
        assert_eq!(euc_kr.unicode_for_code(0xB0A1), Some('가'));
        let uhc = Font {
            is_cid: true,
            legacy_cmap: predefined_legacy_cmap("KSCms-UHC-H"),
            ..Font::default()
        };
        assert_eq!(uhc.decode_codes(&[0x81, 0x41, 0x41]), vec![0x8141, 0x41]);
        let utf8 = Font {
            is_cid: true,
            legacy_cmap: predefined_legacy_cmap("Uni-Utf8-H"),
            ..Font::default()
        };
        assert_eq!(
            utf8.decode_codes(&[0xE4, 0xB8, 0xAD, 0x41]),
            vec![0x4E2D, 0x41]
        );
        assert_eq!(utf8.unicode_for_code(0x4E2D), Some('中'));
    }

    #[test]
    fn parses_to_unicode_bfchar_and_bfrange() {
        let cmap = b"begincmap\n1 beginbfchar\n<0041> <4E2D>\nendbfchar\n1 beginbfrange\n<0042> <0044> <0041>\nendbfrange\nendcmap";
        let map = parse_to_unicode(cmap);
        assert_eq!(map.get(&0x41).map(String::as_str), Some("中"));
        assert_eq!(map.get(&0x42).map(String::as_str), Some("A"));
        assert_eq!(map.get(&0x44).map(String::as_str), Some("C"));
    }

    #[test]
    fn maps_encoding_differences() {
        let font = Font {
            differences: [(65, "bullet".to_owned())].into_iter().collect(),
            base_encoding: Some("WinAnsiEncoding".to_owned()),
            ..Font::default()
        };
        assert_eq!(font.unicode_for_code(65), Some('\u{2022}'));
        assert_eq!(font.unicode_for_code(b'B' as u32), Some('B'));
    }
}

#[cfg(test)]
mod font_helper_tests {
    use super::*;

    #[test]
    fn simple_font_helpers() {
        let mut font = Font {
            base_encoding: Some("WinAnsiEncoding".to_owned()),
            default_width: 500.0,
            ..Font::default()
        };
        font.widths.insert(65, 600.0);
        font.to_unicode.insert(65, "A".to_owned());
        assert_eq!(font.width(65), 600.0);
        assert_eq!(font.width(66), 500.0);
        assert_eq!(font.unicode(65), Some("A"));
        assert_eq!(font.unicode(66), None);
        assert_eq!(font.unicode_for_code(65), Some('A'));
        assert_eq!(font.unicode_for_code(b'B' as u32), Some('B'));
        assert_eq!(font.glyph_name_for_code(32), Some("space".to_owned()));
        assert!(!font.is_vertical());
        assert_eq!(font.vertical_metrics(65), (0.0, 300.0, 0.0));
        assert_eq!(standard_encoding_name(32), Some("space".to_owned()));
        assert_eq!(standard_encoding_name(0x43), Some("C".to_owned()));
        assert_eq!(standard_encoding_name(0xC9), Some("Eacute".to_owned()));
        assert_eq!(
            base_glyph_name("MacRomanEncoding", 65),
            Some("A".to_owned())
        );
        assert_eq!(base_glyph_name("UnknownEncoding", 65), Some("A".to_owned()));
        assert_eq!(ascii_glyph_name(65), None);
        assert_eq!(win_ansi_glyph_name(0x80), Some("Euro"));
        assert_eq!(win_ansi_char(0xC9), Some('\u{00c9}'));
        let cid = Font {
            is_cid: true,
            default_width: 1000.0,
            ..Font::default()
        };
        assert!(cid.width(0x4e2d) == 1000.0);
    }

    #[test]
    fn simple_font_from_dict_parses_differences_and_widths() {
        let pdf = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /Font << /F1 4 0 R >> >> >>\nendobj\n4 0 obj\n<< /Type /Font /Subtype /TrueType /BaseFont /Arial /FirstChar 32 /Widths [100 200 300] /Encoding 6 0 R >>\nendobj\n6 0 obj\n<< /BaseEncoding /WinAnsiEncoding /Differences [32 /bullet] >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n";
        let document = Document::open(pdf.to_vec()).expect("document");
        let object = document.get_object(4).unwrap();
        let dict = match object {
            Object::Dict(d) => d,
            _ => panic!("expected dict"),
        };
        let font = Font::from_dict(&document, &dict);
        assert_eq!(font.width(32), 100.0);
        assert_eq!(font.width(33), 200.0);
        assert_eq!(font.width(34), 300.0);
        assert_eq!(font.width(35), 500.0);
        assert_eq!(font.glyph_name_for_code(32), Some("bullet".to_owned()));
    }

    #[test]
    fn type0_font_from_dict_parses_cid_metrics() {
        let pdf = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /Font << /F1 4 0 R >> >> >>\nendobj\n4 0 obj\n<< /Type /Font /Subtype /Type0 /BaseFont /NotoSans /Encoding /Identity-V /DescendantFonts [5 0 R] >>\nendobj\n5 0 obj\n<< /Type /Font /Subtype /CIDFontType2 /BaseFont /NotoSans /DW 700 /DW2 [800 -700] /W [1 1 800 2 2 900] /W2 [1 1 -800 2 2 -900] /CIDToGIDMap /Identity /FontDescriptor 6 0 R >>\nendobj\n6 0 obj\n<< /Type /FontDescriptor /FontName /NotoSans >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n";
        let document = Document::open(pdf.to_vec()).expect("document");
        let object = document.get_object(4).unwrap();
        let dict = match object {
            Object::Dict(d) => d,
            _ => panic!("expected dict"),
        };
        let font = Font::from_dict(&document, &dict);
        assert!(font.is_cid);
        assert!(font.is_vertical());
        assert_eq!(font.default_width, 700.0);
        assert_eq!(font.width(1), 800.0);
        assert_eq!(font.width(2), 900.0);
        assert_eq!(font.width(3), 700.0);
        assert!(font.cid_to_gid.is_none());
    }

    #[test]
    fn type3_font_from_dict_parses_matrix_and_char_procs() {
        let pdf = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /Font << /F1 4 0 R >> >> >>\nendobj\n4 0 obj\n<< /Type /Font /Subtype /Type3 /BaseFont /Custom /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /a 7 0 R >> /Resources << /ProcSet [] >> >>\nendobj\n7 0 obj\n<< /Length 4 >>\nstream\n BT ET\nendstream\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n";
        let document = Document::open(pdf.to_vec()).expect("document");
        let object = document.get_object(4).unwrap();
        let dict = match object {
            Object::Dict(d) => d,
            _ => panic!("expected dict"),
        };
        let font = Font::from_dict(&document, &dict);
        assert!(font.font_matrix.is_some());
        assert!(font.char_procs.contains_key("a"));
        assert!(font.resources.is_some());
    }

    #[test]
    fn font_descriptor_program_loading() {
        let pdf = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /Font << /F1 4 0 R >> >> >>\nendobj\n4 0 obj\n<< /Type /Font /Subtype /TrueType /BaseFont /Test /FontDescriptor 5 0 R >>\nendobj\n5 0 obj\n<< /Type /FontDescriptor /FontName /Test /FontFile 6 0 R /FontFile2 7 0 R /FontFile3 8 0 R >>\nendobj\n6 0 obj\n<< /Length 1 >>\nstream\nX\nendstream\nendobj\n7 0 obj\n<< /Length 1 >>\nstream\nY\nendstream\nendobj\n8 0 obj\n<< /Length 1 /Subtype /OpenType >>\nstream\nZ\nendstream\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n".to_vec();
        let document = Document::open(pdf).expect("document");
        let object = document.get_object(4).unwrap();
        let dict = match object {
            Object::Dict(d) => d,
            _ => panic!("expected dict"),
        };
        let font = Font::from_dict(&document, &dict);
        // FontFile2 wins over FontFile and FontFile3.
        assert_eq!(font.program.as_deref().unwrap(), &b"Y".to_vec());
        assert!(matches!(font.program_kind, Some(ProgramKind::TrueType)));

        // Only FontFile3.
        let pdf = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /Font << /F1 4 0 R >> >> >>\nendobj\n4 0 obj\n<< /Type /Font /Subtype /TrueType /BaseFont /Test /FontDescriptor 5 0 R >>\nendobj\n5 0 obj\n<< /Type /FontDescriptor /FontName /Test /FontFile3 8 0 R >>\nendobj\n8 0 obj\n<< /Length 1 /Subtype /OpenType >>\nstream\nZ\nendstream\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n";
        let document = Document::open(pdf.to_vec()).expect("document");
        let object = document.get_object(4).unwrap();
        let dict = match object {
            Object::Dict(d) => d,
            _ => panic!("expected dict"),
        };
        let font = Font::from_dict(&document, &dict);
        assert_eq!(font.program.as_deref().unwrap(), &b"Z".to_vec());
        assert!(matches!(font.program_kind, Some(ProgramKind::OpenType)));

        // Only FontFile.
        let pdf = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /Font << /F1 4 0 R >> >> >>\nendobj\n4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Test /FontDescriptor 5 0 R >>\nendobj\n5 0 obj\n<< /Type /FontDescriptor /FontName /Test /FontFile 6 0 R >>\nendobj\n6 0 obj\n<< /Length 1 >>\nstream\nX\nendstream\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n";
        let document = Document::open(pdf.to_vec()).expect("document");
        let object = document.get_object(4).unwrap();
        let dict = match object {
            Object::Dict(d) => d,
            _ => panic!("expected dict"),
        };
        let font = Font::from_dict(&document, &dict);
        assert_eq!(font.program.as_deref().unwrap(), &b"X".to_vec());
        assert!(matches!(font.program_kind, Some(ProgramKind::Type1)));
    }

    #[test]
    fn cid_for_code_uses_ranges_then_chars_then_identity() {
        let mut font = Font {
            is_cid: true,
            ..Font::default()
        };
        font.cid_ranges.push((0x20, 0x7E, 100));
        font.cid_chars.insert(0x80, 500);
        assert_eq!(font.cid_for_code(0x41), 133);
        assert_eq!(font.cid_for_code(0x20), 100);
        assert_eq!(font.cid_for_code(0x7E), 194);
        assert_eq!(font.cid_for_code(0x80), 500);
        // Unmapped CID falls through to identity.
        assert_eq!(font.cid_for_code(0x01), 0x01);
    }

    #[test]
    fn vertical_metrics_preferred_over_defaults() {
        let mut font = Font {
            is_cid: true,
            wmode: 1,
            default_w1_y: -1000.0,
            default_vy: 880.0,
            default_width: 1000.0,
            ..Font::default()
        };
        assert!(font.is_vertical());
        // Default: (dw1_y, width/2, default_vy) with an explicit width.
        font.widths.insert(65, 1000.0);
        assert_eq!(font.vertical_metrics(65), (-1000.0, 500.0, 880.0));
        // Explicit metric wins.
        font.vertical_metrics.insert(65, (-500.0, 250.0, 100.0));
        assert_eq!(font.vertical_metrics(65), (-500.0, 250.0, 100.0));
        // Horizontal font with zeroed defaults.
        let horizontal = Font::default();
        assert!(!horizontal.is_vertical());
        assert_eq!(horizontal.vertical_metrics(65), (0.0, 0.0, 0.0));
    }

    #[test]
    fn glyph_name_falls_back_to_base_encoding() {
        let font = Font {
            base_encoding: Some("WinAnsiEncoding".to_owned()),
            ..Font::default()
        };
        assert_eq!(font.glyph_name_for_code(65), Some("A".to_owned()));
        // 233 = U+00E9 (e-acute) in WinAnsi.
        assert_eq!(font.unicode_for_code(233), Some('\u{e9}'));
    }

    #[test]
    fn unicode_for_code_resolves_encoding_and_differences() {
        let mut font = Font {
            base_encoding: Some("MacRomanEncoding".to_owned()),
            ..Font::default()
        };
        assert_eq!(font.unicode_for_code(65), Some('A'));
        // Lock the observed behavior: glyph_name_to_unicode("Aacute") is None,
        // so the base encoding still answers for code 65.
        font.differences.insert(65, "Aacute".to_owned());
        assert_eq!(font.unicode_for_code(65), Some('A'));
        // Lock the observed behavior: non-ASCII difference names fall
        // through to the base encoding table (233 -> U+00E9 in MacRoman).
        // Hex-style difference names do override the encoding.
        font.differences.insert(65, "u00E1".to_owned());
        assert_eq!(font.unicode_for_code(65), Some('\u{e1}'));
        // Single-character difference names do override the encoding.
        font.differences.insert(65, "\u{e1}".to_owned());
        assert_eq!(font.unicode_for_code(65), Some('\u{e1}'));
        // Lock the observed behavior: 0xA0..=0xFF maps to raw Latin-1
        // scalars, so 255 resolves to U+00FF rather than None.
        assert_eq!(font.unicode_for_code(255), Some('\u{ff}'));
        // Codes outside the tables (e.g. 0x08) yield None.
        assert!(font.unicode_for_code(0x08).is_none());
    }

    #[test]
    fn standard_encoding_name_covers_common_glyphs() {
        assert_eq!(standard_encoding_name(65), Some("A".to_owned()));
        assert_eq!(standard_encoding_name(233), Some("eacute".to_owned()));
        assert_eq!(standard_encoding_name(32), Some("space".to_owned()));
        // Unmapped control codes yield None.
        assert!(standard_encoding_name(0).is_none());
    }

    #[test]
    fn unicode_cmap_helpers_and_program_kinds() {
        // The predefined Unicode CMap width drives decode_codes byte widths.
        let font = Font {
            is_cid: true,
            unicode_cmap_width: 2,
            ..Font::default()
        };
        let bytes: Vec<u8> = vec![0x01, 0x00, b'A'];
        assert_eq!(font.decode_codes(&bytes), vec![0x0100, 0x0041]);
        let font = Font {
            is_cid: true,
            unicode_cmap_width: 4,
            ..Font::default()
        };
        let bytes: Vec<u8> = vec![0x00, 0x00, 0x00, b'A'];
        assert_eq!(font.decode_codes(&bytes), vec![65]);
    }
}

#[cfg(test)]
mod fonts_helper_decode_tests {
    use super::*;

    #[test]
    fn predefined_legacy_cmap_aliases() {
        assert!(matches!(
            predefined_legacy_cmap("GBK-EUC-H"),
            LegacyCmap::Gbk
        ));
        assert!(matches!(
            predefined_legacy_cmap("90ms-RKSJ-H"),
            LegacyCmap::ShiftJis
        ));
        assert!(matches!(predefined_legacy_cmap("B5pc-H"), LegacyCmap::Big5));
        assert!(matches!(
            predefined_legacy_cmap("KSC-EUC-H"),
            LegacyCmap::EucKr
        ));
        assert!(matches!(
            predefined_legacy_cmap("KSCms-UHC-H"),
            LegacyCmap::UhC
        ));
        assert!(matches!(
            predefined_legacy_cmap("Uni-Utf8-H"),
            LegacyCmap::Utf8
        ));
        assert!(matches!(predefined_legacy_cmap("Nope"), LegacyCmap::None));
    }

    #[test]
    fn decode_legacy_codes_utf8_and_none() {
        assert_eq!(decode_legacy_codes(b"AB", LegacyCmap::Utf8), vec![65, 66]);
        assert_eq!(decode_legacy_codes(&[0x41], LegacyCmap::None), vec![65]);
    }

    #[test]
    fn decode_legacy_codes_gbk() {
        assert_eq!(
            decode_legacy_codes(&[0x81, 0x40], LegacyCmap::Gbk),
            vec![0x8140]
        );
    }

    #[test]
    fn decode_legacy_codes_shiftjis() {
        assert_eq!(
            decode_legacy_codes(&[0x82, 0x40], LegacyCmap::ShiftJis),
            vec![0x8240]
        );
    }

    #[test]
    fn decode_legacy_codes_big5() {
        assert_eq!(
            decode_legacy_codes(&[0xA1, 0x41], LegacyCmap::Big5),
            vec![0xA141]
        );
    }

    #[test]
    fn decode_legacy_codes_eucr() {
        assert_eq!(
            decode_legacy_codes(&[0xA1, 0xA1], LegacyCmap::EucKr),
            vec![0xA1A1]
        );
    }

    #[test]
    fn decode_legacy_codes_uhc() {
        assert_eq!(
            decode_legacy_codes(&[0x81, 0x41], LegacyCmap::UhC),
            vec![0x8141]
        );
    }

    #[test]
    fn hex_bytes_to_u32_works() {
        assert_eq!(hex_bytes_to_u32(&[0x12, 0x34, 0x56, 0x78]), 0x12345678);
        assert_eq!(hex_bytes_to_u32(&[0x00, 0x41]), 0x41);
    }

    #[test]
    fn utf16be_to_string_basic() {
        assert_eq!(utf16be_to_string(&[0x00, 0x41]), "A");
        assert_eq!(utf16be_to_string(&[0x00, 0x42]), "B");
    }

    #[test]
    fn predefined_unicode_cmap_width_values() {
        assert_eq!(predefined_unicode_cmap_width("Uni-UTF16"), 2);
        assert_eq!(predefined_unicode_cmap_width("Uni-UTF32"), 4);
        assert_eq!(predefined_unicode_cmap_width("Uni-Utf8"), 0);
    }

    #[test]
    fn standard_encoding_name_basic() {
        assert_eq!(standard_encoding_name(32), Some("space".to_owned()));
        assert_eq!(standard_encoding_name(65), Some("A".to_owned()));
        assert_eq!(standard_encoding_name(126), Some("asciitilde".to_owned()));
    }

    #[test]
    fn base_glyph_name_standard() {
        assert_eq!(
            base_glyph_name("StandardEncoding", 32),
            Some("space".to_owned())
        );
        assert_eq!(
            base_glyph_name("StandardEncoding", 65),
            Some("A".to_owned())
        );
    }

    #[test]
    fn parse_to_unicode_bfchar() {
        let data = b"beginbfchar\n<0041> <0042>\nendbfchar";
        let map = parse_to_unicode(data);
        assert_eq!(map.get(&65), Some(&"B".to_owned()));
    }

    #[test]
    fn parse_to_unicode_bfrange() {
        // <0041> <0042> <0043>: codes 0x41,0x42 map to "<0043>"
        // (the target is the starting code point; each subsequent code
        // steps by one UTF-16 unit).
        let data = b"beginbfrange\n<0041> <0042> <0043>\nendbfrange";
        let map = parse_to_unicode(data);
        assert_eq!(map.get(&65), Some(&"C".to_owned()));
        assert_eq!(map.get(&66), Some(&"D".to_owned()));
    }
}
