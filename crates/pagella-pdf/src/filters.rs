//! PDF stream filters: Flate, LZW, ASCIIHex, ASCII85, RunLength, with
//! PNG/TIFF predictors.

use crate::error::PdfError;
use crate::object::{Dict, Object};

/// Decodes a stream using its `/Filter` and `/DecodeParms` entries.
///
/// Image-specific filters (DCT, JPX, CCITT, JBIG2) are left to the image
/// decoders and return [`PdfError::Unsupported`] here.
pub fn decode_stream(dict: &Dict, data: &[u8]) -> Result<Vec<u8>, PdfError> {
    decode_stream_owned(dict, data.to_vec())
}

/// Decodes a stream taking ownership of `data` so unfiltered streams do not
/// need a second full-size copy.
pub fn decode_stream_owned(dict: &Dict, mut current: Vec<u8>) -> Result<Vec<u8>, PdfError> {
    let filters = filter_names(dict)?;
    if filters.is_empty() {
        return Ok(current);
    }
    let params = decode_params(dict, filters.len());
    for (index, filter) in filters.iter().enumerate() {
        let params = params.get(index).and_then(|value| value.as_dict());
        if filter == "Crypt" {
            continue;
        }
        current = match filter.as_str() {
            "FlateDecode" | "Fl" => {
                let decoded = flate_decode(&current)?;
                apply_predictor(decoded, params)?
            }
            "LZWDecode" | "LZW" => {
                let early_change = params
                    .and_then(|params| params.get_int("EarlyChange"))
                    .unwrap_or(1)
                    != 0;
                let decoded = lzw_decode(&current, early_change)?;
                apply_predictor(decoded, params)?
            }
            "ASCIIHexDecode" | "AHx" => ascii_hex_decode(&current),
            "ASCII85Decode" | "A85" => ascii85_decode(&current)?,
            "RunLengthDecode" | "RL" => run_length_decode(&current),
            "DCTDecode" | "DCT" | "JPXDecode" | "CCITTFaxDecode" | "CCF" | "JBIG2Decode" => {
                return Err(PdfError::Unsupported(format!(
                    "image filter `{filter}` must be decoded by the image path"
                )));
            }
            other => {
                return Err(PdfError::Filter(format!("unknown filter `{other}`")));
            }
        };
    }
    Ok(current)
}

fn filter_names(dict: &Dict) -> Result<Vec<String>, PdfError> {
    match dict.get("Filter") {
        None => Ok(Vec::new()),
        Some(Object::Name(name)) => Ok(vec![name.clone()]),
        Some(Object::Array(items)) => {
            let mut names = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Object::Name(name) => names.push(name.clone()),
                    other => {
                        return Err(PdfError::Filter(format!(
                            "filter array contains non-name {other}"
                        )));
                    }
                }
            }
            Ok(names)
        }
        Some(other) => Err(PdfError::Filter(format!("invalid /Filter value {other}"))),
    }
}

fn decode_params(dict: &Dict, count: usize) -> Vec<Object> {
    match dict.get("DecodeParms") {
        Some(Object::Array(items)) => items.clone(),
        Some(Object::Dict(params)) => vec![Object::Dict(params.clone())],
        _ => vec![Object::Null; count],
    }
}

fn flate_decode(data: &[u8]) -> Result<Vec<u8>, PdfError> {
    if let Ok(decoded) = miniz_oxide::inflate::decompress_to_vec_zlib(data) {
        return Ok(decoded);
    }
    if let Ok(decoded) = miniz_oxide::inflate::decompress_to_vec(data) {
        return Ok(decoded);
    }
    // Some producers emit zlib streams with trailing garbage; try skipping
    // leading whitespace before giving up.
    let trimmed: Vec<u8> = data
        .iter()
        .copied()
        .skip_while(|byte| matches!(byte, 9 | 10 | 12 | 13 | 32))
        .collect();
    if trimmed.len() != data.len() {
        if let Ok(decoded) = miniz_oxide::inflate::decompress_to_vec_zlib(&trimmed) {
            return Ok(decoded);
        }
        if let Ok(decoded) = miniz_oxide::inflate::decompress_to_vec(&trimmed) {
            return Ok(decoded);
        }
    }
    Err(PdfError::Filter("FlateDecode failed".to_owned()))
}

fn apply_predictor(data: Vec<u8>, params: Option<&Dict>) -> Result<Vec<u8>, PdfError> {
    let Some(params) = params else {
        return Ok(data);
    };
    let predictor = params.get_int("Predictor").unwrap_or(1);
    if predictor == 1 {
        return Ok(data);
    }
    let colors = usize::try_from(params.get_int("Colors").unwrap_or(1).max(1)).unwrap_or(1);
    let bpc = usize::try_from(params.get_int("BitsPerComponent").unwrap_or(8).max(1)).unwrap_or(8);
    let columns = usize::try_from(params.get_int("Columns").unwrap_or(1).max(1)).unwrap_or(1);
    let bytes_per_pixel = ((colors * bpc).div_ceil(8)).max(1);
    let row_len = (colors * bpc * columns).div_ceil(8);

    if predictor == 2 {
        return Ok(tiff_predictor(&data, colors, bpc, row_len));
    }
    if predictor >= 10 {
        return png_predictor(&data, bytes_per_pixel, row_len);
    }
    Err(PdfError::Filter(format!(
        "unsupported predictor {predictor}"
    )))
}

fn tiff_predictor(data: &[u8], colors: usize, bpc: usize, row_len: usize) -> Vec<u8> {
    if bpc != 8 || row_len == 0 {
        return data.to_vec();
    }
    let mut out = data.to_vec();
    for row in out.chunks_mut(row_len) {
        for index in colors..row.len() {
            row[index] = row[index].wrapping_add(row[index - colors]);
        }
    }
    out
}

fn png_predictor(data: &[u8], bytes_per_pixel: usize, row_len: usize) -> Result<Vec<u8>, PdfError> {
    if row_len == 0 {
        return Ok(Vec::new());
    }
    let stride = row_len + 1;
    let mut out = Vec::with_capacity(data.len() / stride * row_len);
    let mut previous = vec![0u8; row_len];
    let mut current = vec![0u8; row_len];
    let mut offset = 0usize;
    while offset < data.len() {
        if offset + stride > data.len() {
            // Tolerate a truncated final row by stopping.
            break;
        }
        let filter = data[offset];
        let row = &data[offset + 1..offset + stride];
        offset += stride;
        for index in 0..row_len {
            let left = if index >= bytes_per_pixel {
                current[index - bytes_per_pixel]
            } else {
                0
            };
            let up = previous[index];
            let up_left = if index >= bytes_per_pixel {
                previous[index - bytes_per_pixel]
            } else {
                0
            };
            let value = match filter {
                0 => row[index],
                1 => row[index].wrapping_add(left),
                2 => row[index].wrapping_add(up),
                3 => row[index].wrapping_add(((u16::from(left) + u16::from(up)) / 2) as u8),
                4 => row[index].wrapping_add(paeth(left, up, up_left)),
                other => {
                    return Err(PdfError::Filter(format!(
                        "invalid PNG predictor filter {other}"
                    )));
                }
            };
            current[index] = value;
        }
        out.extend_from_slice(&current);
        previous.copy_from_slice(&current);
    }
    Ok(out)
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let a = i32::from(a);
    let b = i32::from(b);
    let c = i32::from(c);
    let p = a + b - c;
    let pa = (p - a).abs();
    let pb = (p - b).abs();
    let pc = (p - c).abs();
    if pa <= pb && pa <= pc {
        a as u8
    } else if pb <= pc {
        b as u8
    } else {
        c as u8
    }
}

fn ascii_hex_decode(data: &[u8]) -> Vec<u8> {
    let mut digits = Vec::new();
    for &byte in data {
        if byte == b'>' {
            break;
        }
        if byte.is_ascii_hexdigit() {
            digits.push(byte);
        }
    }
    let mut out = Vec::with_capacity(digits.len().div_ceil(2));
    let mut index = 0;
    while index < digits.len() {
        let high = hex_value(digits[index]);
        let low = digits.get(index + 1).map_or(0, |byte| hex_value(*byte));
        out.push((high << 4) | low);
        index += 2;
    }
    out
}

fn hex_value(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        b'A'..=b'F' => byte - b'A' + 10,
        _ => 0,
    }
}

fn ascii85_decode(data: &[u8]) -> Result<Vec<u8>, PdfError> {
    // PDF allows an optional leading `<~` marker (ISO 32000-1 §7.4.3).
    let mut start = 0usize;
    while start < data.len() && data[start].is_ascii_whitespace() {
        start += 1;
    }
    if data.get(start) == Some(&b'<') && data.get(start + 1) == Some(&b'~') {
        start += 2;
    }
    let data = &data[start..];
    let mut out = Vec::new();
    let mut group = [0u8; 5];
    let mut count = 0usize;
    for &byte in data {
        if matches!(byte, 9 | 10 | 12 | 13 | 32) {
            continue;
        }
        if byte == b'~' {
            break;
        }
        if byte == b'z' && count == 0 {
            out.extend_from_slice(&[0, 0, 0, 0]);
            continue;
        }
        if !(b'!'..=b'u').contains(&byte) {
            continue;
        }
        group[count] = byte - b'!';
        count += 1;
        if count == 5 {
            let mut value = 0u32;
            for digit in group {
                value = value
                    .checked_mul(85)
                    .and_then(|v| v.checked_add(u32::from(digit)))
                    .ok_or_else(|| PdfError::Filter("ASCII85 group overflow".to_owned()))?;
            }
            out.extend_from_slice(&value.to_be_bytes());
            count = 0;
        }
    }
    if count > 0 {
        if count == 1 {
            return Err(PdfError::Filter("ASCII85 dangling character".to_owned()));
        }
        for slot in group.iter_mut().skip(count) {
            *slot = 84;
        }
        let mut value = 0u32;
        for digit in group {
            value = value
                .checked_mul(85)
                .and_then(|v| v.checked_add(u32::from(digit)))
                .ok_or_else(|| PdfError::Filter("ASCII85 group overflow".to_owned()))?;
        }
        let bytes = value.to_be_bytes();
        out.extend_from_slice(&bytes[..count - 1]);
    }
    Ok(out)
}

fn run_length_decode(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut index = 0usize;
    while index < data.len() {
        let length = data[index];
        index += 1;
        match length {
            0..=127 => {
                let count = usize::from(length) + 1;
                let end = (index + count).min(data.len());
                out.extend_from_slice(&data[index..end]);
                index = end;
            }
            128 => break,
            129..=255 => {
                let Some(&byte) = data.get(index) else {
                    break;
                };
                index += 1;
                let count = 257 - usize::from(length);
                out.extend(std::iter::repeat_n(byte, count));
            }
        }
    }
    out
}

fn lzw_decode(data: &[u8], early_change: bool) -> Result<Vec<u8>, PdfError> {
    const CLEAR: u16 = 256;
    const EOD: u16 = 257;

    let mut reader = BitReader::new(data);
    let mut table: Vec<Vec<u8>> = (0..=255u16).map(|byte| vec![byte as u8]).collect();
    table.push(Vec::new()); // 256 clear
    table.push(Vec::new()); // 257 EOD
    let mut code_size = 9u32;
    let mut previous: Option<Vec<u8>> = None;
    let mut out = Vec::new();

    while let Some(code) = reader.read(code_size) {
        if code == CLEAR {
            table.truncate(258);
            code_size = 9;
            previous = None;
            continue;
        }
        if code == EOD {
            break;
        }
        let entry = if (code as usize) < table.len() {
            table[code as usize].clone()
        } else if let Some(previous) = &previous {
            if usize::from(code) == table.len() {
                let mut entry = previous.clone();
                entry.push(previous[0]);
                entry
            } else {
                return Err(PdfError::Filter("invalid LZW code".to_owned()));
            }
        } else {
            return Err(PdfError::Filter("invalid LZW stream start".to_owned()));
        };
        out.extend_from_slice(&entry);
        if let Some(previous) = previous {
            let mut new_entry = previous;
            new_entry.push(entry[0]);
            table.push(new_entry);
        }
        previous = Some(entry);

        let limit = (1usize << code_size) + usize::from(early_change);
        if table.len() >= limit && code_size < 12 {
            code_size += 1;
        }
    }
    Ok(out)
}

struct BitReader<'a> {
    data: &'a [u8],
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    const fn new(data: &'a [u8]) -> Self {
        Self { data, bit_pos: 0 }
    }

    fn read(&mut self, bits: u32) -> Option<u16> {
        let total = self.data.len() * 8;
        if self.bit_pos + bits as usize > total {
            return None;
        }
        let mut value = 0u16;
        for _ in 0..bits {
            let byte = self.data[self.bit_pos / 8];
            let bit = (byte >> (7 - (self.bit_pos % 8))) & 1;
            value = (value << 1) | u16::from(bit);
            self.bit_pos += 1;
        }
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_ascii_hex() {
        assert_eq!(ascii_hex_decode(b"48 65 6c 6c 6f>"), b"Hello");
        assert_eq!(ascii_hex_decode(b"4>"), vec![0x40]);
    }

    #[test]
    fn decodes_run_length() {
        let data = [2, b'a', b'b', b'c', 254, b'x', 128];
        assert_eq!(run_length_decode(&data), b"abcxxx");
    }

    #[test]
    fn decodes_ascii85() {
        assert_eq!(
            ascii85_decode(b"87cURD]i,\"Ebo80~>").unwrap(),
            b"Hello World!"
        );
        assert_eq!(ascii85_decode(b"z~>").unwrap(), vec![0, 0, 0, 0]);
        // Optional `<~` prefix inside a PDF stream.
        assert_eq!(
            ascii85_decode(b"<~87cURD]i,\"Ebo80~>").unwrap(),
            b"Hello World!"
        );
    }

    #[test]
    fn decodes_flate_and_png_predictor() {
        let original = b"hello hello hello";
        let compressed = miniz_oxide::deflate::compress_to_vec_zlib(original, 6);
        assert_eq!(flate_decode(&compressed).unwrap(), original);

        // Two rows of 3 bytes, filter 2 (Up): second row is delta from first.
        let data = [2, 1, 2, 3, 2, 1, 1, 1];
        let mut params = Dict::new();
        params.insert("Predictor", Object::Integer(12));
        params.insert("Colors", Object::Integer(1));
        params.insert("BitsPerComponent", Object::Integer(8));
        params.insert("Columns", Object::Integer(3));
        let decoded = apply_predictor(data.to_vec(), Some(&params)).unwrap();
        assert_eq!(decoded, vec![1, 2, 3, 2, 3, 4]);
    }

    #[test]
    fn lzw_decodes_known_stream() {
        // "-----A---B" encoded with LZW early change (from the PDF spec example).
        let encoded = [0x80, 0x0b, 0x60, 0x50, 0x22, 0x0c, 0x0c, 0x85, 0x01];
        assert_eq!(lzw_decode(&encoded, true).unwrap(), b"-----A---B");
    }
    #[test]
    fn decode_stream_chains_ascii_hex_then_flate() {
        let original = b"chained filter content";
        let compressed = miniz_oxide::deflate::compress_to_vec_zlib(original, 6);
        let mut hex = String::new();
        for b in &compressed {
            hex.push_str(&format!("{b:02X}"));
        }
        let mut dict = Dict::new();
        dict.insert(
            "Filter",
            Object::Array(vec![
                Object::Name("ASCIIHexDecode".to_owned()),
                Object::Name("FlateDecode".to_owned()),
            ]),
        );
        let decoded = decode_stream(&dict, hex.as_bytes()).unwrap();
        assert_eq!(decoded, original);
    }

    #[test]
    fn decode_stream_applies_tiff_predictor() {
        // TIFF predictor 2 (horizontal differencing): row of 3 bytes.
        let data = vec![10u8, 1, 2];
        let mut params = Dict::new();
        params.insert("Predictor", Object::Integer(2));
        params.insert("Colors", Object::Integer(1));
        params.insert("BitsPerComponent", Object::Integer(8));
        params.insert("Columns", Object::Integer(3));
        let decoded = apply_predictor(data, Some(&params)).unwrap();
        assert_eq!(decoded, vec![10, 11, 13]);
    }

    #[test]
    fn decode_stream_rejects_unknown_and_image_filters() {
        let mut dict = Dict::new();
        dict.insert("Filter", Object::Name("NopeDecode".to_owned()));
        assert!(decode_stream(&dict, b"x").is_err());
        let mut image_dict = Dict::new();
        image_dict.insert("Filter", Object::Name("DCTDecode".to_owned()));
        assert!(decode_stream(&image_dict, b"x").is_err());
    }

    #[test]
    fn decode_stream_handles_crypt_and_empty_filters() {
        let dict = Dict::new();
        assert_eq!(decode_stream(&dict, b"raw").unwrap(), b"raw");
        let mut crypt = Dict::new();
        crypt.insert("Filter", Object::Name("Crypt".to_owned()));
        assert_eq!(decode_stream(&crypt, b"raw").unwrap(), b"raw");
    }
}
