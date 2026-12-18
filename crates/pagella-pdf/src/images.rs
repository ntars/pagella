//! PDF image XObject and inline image decoding to RGB + alpha.

use std::io::Cursor;

use fax::BitReader as _;
use jpeg_decoder::PixelFormat;

use crate::document::Document;
use crate::filters::decode_stream;
use crate::geom::Image;
use crate::object::{Dict, Object};

#[derive(Debug, Clone)]
enum ColorSpace {
    Gray,
    Rgb,
    Cmyk,
    Indexed {
        base: Box<ColorSpace>,
        lookup: Vec<u8>,
        hival: usize,
    },
}

impl ColorSpace {
    fn components(&self) -> usize {
        match self {
            Self::Gray => 1,
            Self::Rgb => 3,
            Self::Cmyk => 4,
            Self::Indexed { .. } => 1,
        }
    }
}

/// Decodes an image stream (image XObject or inline image) into RGB pixels.
#[must_use]
pub fn decode_image(
    document: &Document,
    dict: &Dict,
    data: &[u8],
    resources: Option<&Dict>,
) -> Option<Image> {
    let normalized = normalize_keys(dict);
    let dict = &normalized;
    let filters = filter_names(dict);
    if filters
        .iter()
        .any(|name| name == "DCTDecode" || name == "DCT")
    {
        return decode_jpeg(document, dict, data);
    }
    if filters.iter().any(|name| name == "JPXDecode") {
        return decode_jpx(document, dict, data, resources);
    }
    if filters
        .iter()
        .any(|name| name == "CCITTFaxDecode" || name == "CCF")
    {
        return decode_ccitt(document, dict, data);
    }
    if filters.iter().any(|name| name == "JBIG2Decode") {
        return decode_jbig2(document, dict, data);
    }
    let width = usize::try_from(get(dict, &["Width", "W"])?.as_int()?).ok()?;
    let height = usize::try_from(get(dict, &["Height", "H"])?.as_int()?).ok()?;
    if width == 0 || height == 0 {
        return None;
    }
    let is_mask = get(dict, &["ImageMask", "IM"])
        .map(|value| matches!(value, Object::Bool(true)))
        .unwrap_or(false);

    let bits = if is_mask {
        1
    } else {
        get(dict, &["BitsPerComponent", "BPC"])
            .and_then(Object::as_int)
            .unwrap_or(8)
            .clamp(1, 16) as u8
    };

    let color_space = if is_mask {
        ColorSpace::Gray
    } else {
        let color_space_object = get(dict, &["ColorSpace", "CS"])?;
        parse_color_space(document, color_space_object, resources, 0)?
    };

    let decoded = decode_stream(dict, data).ok()?;
    let components = color_space.components();
    let decode_array = get(dict, &["Decode", "D"])
        .map(|value| resolve_array(document, value))
        .unwrap_or_default();

    let mut rgb = vec![0u8; width * height * 3];
    let mut alpha: Option<Vec<u8>> = None;
    if is_mask {
        alpha = Some(vec![255u8; width * height]);
    }

    let row_bits = width * components * usize::from(bits);
    let row_bytes = row_bits.div_ceil(8);
    for row in 0..height {
        let row_start = row * row_bytes;
        let Some(row_data) = decoded.get(row_start..row_start + row_bytes) else {
            break;
        };
        for column in 0..width {
            let pixel = row * width + column;
            if is_mask {
                let bit = bit_sample(row_data, column, 1);
                // ImageMask: 0 marks the page, 1 is transparent.
                if let Some(mask) = alpha.as_mut() {
                    mask[pixel] = if bit == 0.0 { 255 } else { 0 };
                }
                continue;
            }
            let mut values = [0.0f64; 4];
            for (component, value_slot) in values.iter_mut().enumerate().take(components) {
                let index = column * components + component;
                let raw = bit_sample(row_data, index, bits);
                let max = if bits == 16 {
                    65_535.0
                } else {
                    f64::from((1u32 << bits) - 1)
                };
                let value = raw / max;
                let default_min = 0.0;
                let default_max = if matches!(color_space, ColorSpace::Indexed { .. }) {
                    if let ColorSpace::Indexed { hival, .. } = &color_space {
                        *hival as f64
                    } else {
                        1.0
                    }
                } else {
                    1.0
                };
                let dmin = decode_array
                    .get(component * 2)
                    .copied()
                    .unwrap_or(default_min);
                let dmax = decode_array
                    .get(component * 2 + 1)
                    .copied()
                    .unwrap_or(default_max);
                *value_slot = dmin + value * (dmax - dmin);
            }
            let (r, g, b) = to_rgb(&color_space, &values[..components]);
            let output = pixel * 3;
            rgb[output] = to_byte(r);
            rgb[output + 1] = to_byte(g);
            rgb[output + 2] = to_byte(b);
        }
    }

    if !is_mask {
        if let Some(smask_object) = get(dict, &["SMask"]) {
            if let Object::Stream(smask) = document.resolve(smask_object) {
                if let Some(values) =
                    sample_smask(document, &smask.dict, &smask.data, resources, width, height)
                {
                    alpha = Some(values);
                } else if let Some(mask_image) =
                    decode_image(document, &smask.dict, &smask.data, resources)
                {
                    let mut values = vec![255u8; width * height];
                    for row in 0..height {
                        let source_row = row * mask_image.height / height.max(1);
                        for column in 0..width {
                            let source_column = column * mask_image.width / width.max(1);
                            let source = (source_row * mask_image.width + source_column) * 3;
                            let target = row * width + column;
                            if let Some(value) = mask_image.rgb.get(source) {
                                values[target] = *value;
                            }
                        }
                    }
                    alpha = Some(values);
                }
            }
        }
    }

    Some(Image {
        width,
        height,
        rgb,
        alpha,
        is_mask,
        interpolate: get(dict, &["Interpolate", "I"])
            .map(|value| matches!(value, Object::Bool(true)))
            .unwrap_or(false),
    })
}

fn sample_smask(
    document: &Document,
    dict: &Dict,
    data: &[u8],
    resources: Option<&Dict>,
    target_width: usize,
    target_height: usize,
) -> Option<Vec<u8>> {
    let source_width = usize::try_from(get(dict, &["Width", "W"])?.as_int()?).ok()?;
    let source_height = usize::try_from(get(dict, &["Height", "H"])?.as_int()?).ok()?;
    if source_width == 0 || source_height == 0 {
        return None;
    }
    let bits = get(dict, &["BitsPerComponent", "BPC"])
        .and_then(Object::as_int)
        .unwrap_or(8)
        .clamp(1, 16) as u8;
    if let Some(color_space) = get(dict, &["ColorSpace", "CS"]) {
        match parse_color_space(document, color_space, resources, 0)? {
            ColorSpace::Gray => {}
            _ => return None,
        }
    }
    let decoded = decode_stream(dict, data).ok()?;
    let decode_array = get(dict, &["Decode", "D"])
        .map(|value| resolve_array(document, value))
        .unwrap_or_default();
    let dmin = decode_array.first().copied().unwrap_or(0.0);
    let dmax = decode_array.get(1).copied().unwrap_or(1.0);
    let max = if bits == 16 {
        65_535.0
    } else {
        f64::from((1u32 << bits) - 1)
    };
    let row_bytes = (source_width * usize::from(bits)).div_ceil(8);
    let mut values = vec![0u8; target_width * target_height];
    for row in 0..target_height {
        let source_row = row * source_height / target_height.max(1);
        let Some(row_data) = decoded.get(source_row * row_bytes..(source_row + 1) * row_bytes)
        else {
            break;
        };
        for column in 0..target_width {
            let source_column = column * source_width / target_width.max(1);
            let sample = bit_sample(row_data, source_column, bits);
            let normalized = (dmin + sample / max * (dmax - dmin)).clamp(0.0, 1.0);
            values[row * target_width + column] = (normalized * 255.0).round() as u8;
        }
    }
    Some(values)
}

fn filter_names(dict: &Dict) -> Vec<String> {
    match get(dict, &["Filter", "F"]) {
        Some(Object::Name(name)) => vec![name.clone()],
        Some(Object::Array(items)) => items
            .iter()
            .filter_map(|item| item.as_name().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

fn decode_jpeg(_document: &Document, dict: &Dict, data: &[u8]) -> Option<Image> {
    let filters = filter_names(dict);
    let dct_index = filters
        .iter()
        .position(|name| name == "DCTDecode" || name == "DCT")?;
    let jpeg_bytes = if dct_index == 0 {
        data.to_vec()
    } else {
        let mut temporary = dict.clone();
        temporary.insert(
            "Filter",
            Object::Array(
                filters[..dct_index]
                    .iter()
                    .map(|name| Object::Name(name.clone()))
                    .collect(),
            ),
        );
        if let Some(Object::Array(params)) = dict.get("DecodeParms") {
            temporary.insert(
                "DecodeParms",
                Object::Array(params[..dct_index.min(params.len())].to_vec()),
            );
        }
        decode_stream(&temporary, data).ok()?
    };
    let mut decoder = jpeg_decoder::Decoder::new(Cursor::new(jpeg_bytes.as_slice()));
    let pixels = decoder.decode().ok()?;
    let info = decoder.info()?;
    let width = usize::from(info.width);
    let height = usize::from(info.height);
    if width == 0 || height == 0 {
        return None;
    }
    let mut rgb = vec![0u8; width * height * 3];
    match info.pixel_format {
        PixelFormat::L8 => {
            for index in 0..width * height {
                let value = pixels.get(index).copied().unwrap_or(0);
                rgb[index * 3] = value;
                rgb[index * 3 + 1] = value;
                rgb[index * 3 + 2] = value;
            }
        }
        PixelFormat::L16 => {
            for index in 0..width * height {
                let low = pixels.get(index * 2).copied().unwrap_or(0);
                let high = pixels.get(index * 2 + 1).copied().unwrap_or(0);
                let value = u16::from_le_bytes([low, high]) >> 8;
                let value = value as u8;
                rgb[index * 3] = value;
                rgb[index * 3 + 1] = value;
                rgb[index * 3 + 2] = value;
            }
        }
        PixelFormat::RGB24 => {
            for (target, source) in rgb.iter_mut().zip(pixels.iter()) {
                *target = *source;
            }
        }
        PixelFormat::CMYK32 => {
            for index in 0..width * height {
                // Adobe CMYK JPEG stores inverted ink values, so R = C * K.
                let c = f64::from(pixels.get(index * 4).copied().unwrap_or(0)) / 255.0;
                let m = f64::from(pixels.get(index * 4 + 1).copied().unwrap_or(0)) / 255.0;
                let y = f64::from(pixels.get(index * 4 + 2).copied().unwrap_or(0)) / 255.0;
                let k = f64::from(pixels.get(index * 4 + 3).copied().unwrap_or(0)) / 255.0;
                rgb[index * 3] = to_byte(c * k);
                rgb[index * 3 + 1] = to_byte(m * k);
                rgb[index * 3 + 2] = to_byte(y * k);
            }
        }
    }
    let mut alpha = None;
    if let Some(smask_object) = get(dict, &["SMask"]) {
        if let Object::Stream(smask) = _document.resolve(smask_object) {
            if let Some(mask_image) = decode_image(_document, &smask.dict, &smask.data, None) {
                let mut values = vec![255u8; width * height];
                for row in 0..height {
                    let source_row = row * mask_image.height / height.max(1);
                    for column in 0..width {
                        let source_column = column * mask_image.width / width.max(1);
                        let source = (source_row * mask_image.width + source_column) * 3;
                        let target = row * width + column;
                        if let Some(value) = mask_image.rgb.get(source) {
                            values[target] = *value;
                        }
                    }
                }
                alpha = Some(values);
            }
        }
    }
    Some(Image {
        width,
        height,
        rgb,
        alpha,
        is_mask: false,
        interpolate: get(dict, &["Interpolate", "I"])
            .map(|value| matches!(value, Object::Bool(true)))
            .unwrap_or(false),
    })
}

fn decode_before_image(
    document: &Document,
    dict: &Dict,
    data: &[u8],
    index: usize,
) -> Option<Vec<u8>> {
    if index == 0 {
        return Some(data.to_vec());
    }
    let filters = filter_names(dict);
    let mut temporary = dict.clone();
    temporary.insert(
        "Filter",
        Object::Array(
            filters[..index]
                .iter()
                .map(|name| Object::Name(name.clone()))
                .collect(),
        ),
    );
    if let Some(params) = dict.get("DecodeParms").or_else(|| dict.get("DP")) {
        match document.resolve(params) {
            Object::Array(items) => temporary.insert(
                "DecodeParms",
                Object::Array(items[..index.min(items.len())].to_vec()),
            ),
            other => temporary.insert("DecodeParms", other),
        };
    }
    decode_stream(&temporary, data).ok()
}

fn decode_params_for(document: &Document, dict: &Dict, index: usize) -> Option<Dict> {
    let params = get(dict, &["DecodeParms", "DP"])?;
    match document.resolve(params) {
        Object::Dict(params) => Some(params),
        Object::Array(items) => match items.get(index).map(|item| document.resolve(item)) {
            Some(Object::Dict(params)) => Some(params),
            _ => None,
        },
        _ => None,
    }
}

fn push_ccitt_row(rows: &mut Vec<Vec<u8>>, transitions: &[u32], width: usize, black_is_1: bool) {
    let mut row = vec![if black_is_1 { 255u8 } else { 0u8 }; width];
    let fill = |row: &mut [u8], start: usize, end: usize, white: bool| {
        if end <= start {
            return;
        }
        let value = if white == !black_is_1 { 255 } else { 0 };
        for slot in row.iter_mut().take(end.min(width)).skip(start.min(width)) {
            *slot = value;
        }
    };
    let mut position = 0usize;
    let mut white = true;
    for &transition in transitions {
        let end = (transition as usize).min(width);
        fill(&mut row, position, end, white);
        position = position.max(end);
        white = !white;
    }
    fill(&mut row, position, width, white);
    rows.push(row);
}

struct FaxBits<'a> {
    data: &'a [u8],
    position: usize,
}

impl<'a> FaxBits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, position: 0 }
    }

    fn at_end(&self) -> bool {
        self.position >= self.data.len() * 8
    }
}

impl fax::BitReader for FaxBits<'_> {
    type Error = ();

    fn peek(&self, bits: u8) -> Option<u16> {
        if bits > 16 {
            return None;
        }
        let mut value = 0u16;
        for offset in 0..usize::from(bits) {
            let index = self.position + offset;
            let bit = self
                .data
                .get(index / 8)
                .map(|byte| (byte >> (7 - index % 8)) & 1)
                .unwrap_or(0);
            value = (value << 1) | u16::from(bit);
        }
        Some(value)
    }

    fn consume(&mut self, bits: u8) -> Result<(), Self::Error> {
        if self.position + usize::from(bits) > self.data.len() * 8 {
            return Err(());
        }
        self.position += usize::from(bits);
        Ok(())
    }

    fn expect(&mut self, bits: fax::Bits) -> Result<(), Option<fax::Bits>> {
        if self.peek(bits.len) == Some(bits.data) {
            Ok(())
        } else {
            Err(self.peek(bits.len).map(|data| fax::Bits {
                data,
                len: bits.len,
            }))
        }
    }

    fn bits_to_byte_boundary(&self) -> u8 {
        ((8 - self.position % 8) % 8) as u8
    }
}

fn decode_g3_rows(data: &[u8], width: usize, max_rows: usize) -> Vec<Vec<u32>> {
    let mut reader = FaxBits::new(data);
    let mut rows = Vec::new();
    while rows.len() < max_rows && !reader.at_end() {
        // Skip optional EOL markers or zero fill bits before a row.
        loop {
            if reader.peek(9) != Some(0) {
                break;
            }
            while reader.peek(1) == Some(0) {
                if reader.consume(1).is_err() {
                    return rows;
                }
            }
            if reader.peek(1) == Some(1) {
                let _ = reader.consume(1);
            }
            if reader.at_end() {
                return rows;
            }
        }
        let mut transitions = Vec::new();
        let mut a0: usize = 0;
        let mut white = true;
        let mut steps = 0usize;
        while a0 < width && steps < width * 2 + 16 {
            steps += 1;
            let mut run: usize = 0;
            let mut terminated = false;
            loop {
                let code = if white {
                    fax::maps::white::decode(&mut reader)
                } else {
                    fax::maps::black::decode(&mut reader)
                };
                let Some(code) = code else {
                    break;
                };
                run += usize::from(code);
                if code < 64 {
                    terminated = true;
                    break;
                }
            }
            if !terminated && run == 0 {
                break;
            }
            let next = (a0 + run).min(width);
            transitions.push(next as u32);
            a0 = next;
            white = !white;
        }
        if transitions.is_empty() {
            break;
        }
        rows.push(transitions);
    }
    rows
}

fn decode_ccitt(document: &Document, dict: &Dict, data: &[u8]) -> Option<Image> {
    let filters = filter_names(dict);
    let index = filters
        .iter()
        .position(|name| name == "CCITTFaxDecode" || name == "CCF")?;
    let bytes = decode_before_image(document, dict, data, index)?;
    let params = decode_params_for(document, dict, index).unwrap_or_default();
    let width = usize::try_from(
        get(dict, &["Width", "W"])
            .and_then(Object::as_int)
            .or_else(|| params.get_int("Columns"))
            .unwrap_or(1728)
            .max(1),
    )
    .ok()?;
    let height = usize::try_from(
        get(dict, &["Height", "H"])
            .and_then(Object::as_int)
            .or_else(|| params.get_int("Rows"))
            .unwrap_or(0),
    )
    .ok()?;
    let height = if height == 0 {
        // Without a declared height, decode until EOF and use the row count.
        0
    } else {
        height
    };
    let k = params.get_int("K").unwrap_or(0);
    let black_is_1 = params.get_bool("BlackIs1").unwrap_or(false);
    let decode_array = get(dict, &["Decode", "D"])
        .map(|value| resolve_array(document, value))
        .unwrap_or_default();
    let dmin = decode_array.first().copied().unwrap_or(0.0);
    let dmax = decode_array.get(1).copied().unwrap_or(1.0);
    let is_mask = get(dict, &["ImageMask", "IM"])
        .map(|value| matches!(value, Object::Bool(true)))
        .unwrap_or(false);

    let mut white_rows: Vec<Vec<u8>> = Vec::new();
    let decoded = if k < 0 {
        let mut decoder = fax::decoder::Group4Decoder::new(
            bytes
                .iter()
                .copied()
                .map(Ok::<u8, std::convert::Infallible>),
            width as u32,
        )
        .ok();
        let mut decoded_rows = 0usize;
        if let Some(decoder) = decoder.as_mut() {
            let limit = if height == 0 { usize::MAX } else { height };
            while decoded_rows < limit {
                match decoder.advance() {
                    Ok(fax::decoder::DecodeStatus::End) => break,
                    Ok(fax::decoder::DecodeStatus::Incomplete) => {
                        push_ccitt_row(&mut white_rows, decoder.transition(), width, black_is_1);
                        decoded_rows += 1;
                    }
                    Err(_) => break,
                }
            }
        }
        decoded_rows > 0
    } else if k == 0 {
        let rows = decode_g3_rows(&bytes, width, if height == 0 { usize::MAX } else { height });
        for transitions in rows {
            push_ccitt_row(&mut white_rows, &transitions, width, black_is_1);
        }
        !white_rows.is_empty()
    } else {
        false
    };
    if !decoded {
        return None;
    }
    if height == 0 {
        // Height unknown: treat all emitted rows.
    } else if height < white_rows.len() {
        white_rows.truncate(height);
    } else {
        while white_rows.len() < height {
            white_rows.push(vec![if black_is_1 { 255 } else { 0 }; width]);
        }
    }
    let height = white_rows.len();
    if width == 0 || height == 0 {
        return None;
    }

    let mut rgb = vec![0u8; width * height * 3];
    let mut alpha: Option<Vec<u8>> = None;
    if is_mask {
        alpha = Some(vec![0u8; width * height]);
    }
    for (row, line) in white_rows.iter().enumerate() {
        for (column, &sample_byte) in line.iter().enumerate() {
            let normalized = f64::from(sample_byte) / 255.0;
            let decoded = (dmin + normalized * (dmax - dmin)).clamp(0.0, 1.0);
            let target = row * width + column;
            if is_mask {
                if let Some(mask) = alpha.as_mut() {
                    // 0 marks the page; 1 is transparent.
                    mask[target] = if decoded < 0.5 { 255 } else { 0 };
                }
            } else {
                let value = (decoded * 255.0).round() as u8;
                rgb[target * 3] = value;
                rgb[target * 3 + 1] = value;
                rgb[target * 3 + 2] = value;
            }
        }
    }
    Some(Image {
        width,
        height,
        rgb,
        alpha,
        is_mask,
        interpolate: get(dict, &["Interpolate", "I"])
            .map(|value| matches!(value, Object::Bool(true)))
            .unwrap_or(false),
    })
}

fn decode_jbig2(document: &Document, dict: &Dict, data: &[u8]) -> Option<Image> {
    let filters = filter_names(dict);
    let index = filters.iter().position(|name| name == "JBIG2Decode")?;
    let bytes = decode_before_image(document, dict, data, index)?;
    let params = decode_params_for(document, dict, index).unwrap_or_default();
    let globals = params
        .get("JBIG2Globals")
        .and_then(|reference| match document.resolve(reference) {
            Object::Stream(stream) => decode_stream(&stream.dict, &stream.data).ok(),
            _ => None,
        })
        .unwrap_or_default();
    let pages = justbig2::decode_embedded_with_globals(&bytes, &globals).ok()?;
    let page = pages.first()?;
    let width = usize::try_from(page.width).ok()?;
    let height = usize::try_from(page.height).ok()?;
    if width == 0 || height == 0 {
        return None;
    }
    let is_mask = get(dict, &["ImageMask", "IM"])
        .map(|value| matches!(value, Object::Bool(true)))
        .unwrap_or(false);
    let decode_array = get(dict, &["Decode", "D"])
        .map(|value| resolve_array(document, value))
        .unwrap_or_default();
    let dmin = decode_array.first().copied().unwrap_or(0.0);
    let dmax = decode_array.get(1).copied().unwrap_or(1.0);
    let mut rgb = vec![0u8; width * height * 3];
    let mut alpha: Option<Vec<u8>> = None;
    if is_mask {
        alpha = Some(vec![0u8; width * height]);
    }
    for y in 0..height {
        for x in 0..width {
            let bit = page.get_pixel(x as u32, y as u32);
            // JBIG2 convention: 1 = black, matching DeviceGray 0 = black after inversion.
            let sample = 1.0 - f64::from(bit);
            let decoded = (dmin + sample * (dmax - dmin)).clamp(0.0, 1.0);
            let target = y * width + x;
            if is_mask {
                if let Some(mask) = alpha.as_mut() {
                    mask[target] = if decoded < 0.5 { 255 } else { 0 };
                }
            } else {
                let value = (decoded * 255.0).round() as u8;
                rgb[target * 3] = value;
                rgb[target * 3 + 1] = value;
                rgb[target * 3 + 2] = value;
            }
        }
    }
    Some(Image {
        width,
        height,
        rgb,
        alpha,
        is_mask,
        interpolate: get(dict, &["Interpolate", "I"])
            .map(|value| matches!(value, Object::Bool(true)))
            .unwrap_or(false),
    })
}

fn decode_jpx(
    document: &Document,
    dict: &Dict,
    data: &[u8],
    resources: Option<&Dict>,
) -> Option<Image> {
    let filters = filter_names(dict);
    let index = filters.iter().position(|name| name == "JPXDecode")?;
    let bytes = decode_before_image(document, dict, data, index)?;
    let planar = jpeg2k::decode_planar(&bytes, jpeg2k::DecodeOptions::default()).ok()?;
    let width = usize::try_from(planar.width).ok()?;
    let height = usize::try_from(planar.height).ok()?;
    if width == 0 || height == 0 || planar.components.is_empty() {
        return None;
    }
    let component_byte = |component_index: usize, x: usize, y: usize| -> u8 {
        let Some(component) = planar.components.get(component_index) else {
            return 0;
        };
        let value = component
            .sample_at(planar.origin, x as u32, y as u32)
            .copied()
            .unwrap_or(0);
        let max = if component.precision >= 16 {
            65_535.0
        } else {
            f64::from((1u32 << component.precision.max(1)) - 1)
        };
        let normalized = f64::from(value) / max;
        (normalized.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    let components = planar.components.len();
    let mut rgb = vec![0u8; width * height * 3];
    let mut alpha: Option<Vec<u8>> = None;
    for y in 0..height {
        for x in 0..width {
            let target = (y * width + x) * 3;
            match components {
                1 => {
                    let gray = component_byte(0, x, y);
                    rgb[target] = gray;
                    rgb[target + 1] = gray;
                    rgb[target + 2] = gray;
                }
                2 => {
                    let gray = component_byte(0, x, y);
                    rgb[target] = gray;
                    rgb[target + 1] = gray;
                    rgb[target + 2] = gray;
                    alpha.get_or_insert_with(|| vec![255; width * height])[y * width + x] =
                        component_byte(1, x, y);
                }
                _ => {
                    rgb[target] = component_byte(0, x, y);
                    rgb[target + 1] = component_byte(1, x, y);
                    rgb[target + 2] = component_byte(2, x, y);
                    if components >= 4 {
                        alpha.get_or_insert_with(|| vec![255; width * height])[y * width + x] =
                            component_byte(3, x, y);
                    }
                }
            }
        }
    }
    let mut image = Image {
        width,
        height,
        rgb,
        alpha,
        is_mask: false,
        interpolate: get(dict, &["Interpolate", "I"])
            .map(|value| matches!(value, Object::Bool(true)))
            .unwrap_or(false),
    };
    apply_smask(document, dict, &mut image, resources);
    Some(image)
}

fn apply_smask(document: &Document, dict: &Dict, image: &mut Image, resources: Option<&Dict>) {
    let Some(smask_object) = get(dict, &["SMask"]) else {
        return;
    };
    let Object::Stream(smask) = document.resolve(smask_object) else {
        return;
    };
    if let Some(values) = sample_smask(
        document,
        &smask.dict,
        &smask.data,
        resources,
        image.width,
        image.height,
    ) {
        image.alpha = Some(values);
    } else if let Some(mask_image) = decode_image(document, &smask.dict, &smask.data, resources) {
        let mut values = vec![255u8; image.width * image.height];
        for row in 0..image.height {
            let source_row = row * mask_image.height / image.height.max(1);
            for column in 0..image.width {
                let source_column = column * mask_image.width / image.width.max(1);
                let source = (source_row * mask_image.width + source_column) * 3;
                let target = row * image.width + column;
                if let Some(value) = mask_image.rgb.get(source) {
                    values[target] = *value;
                }
            }
        }
        image.alpha = Some(values);
    }
}

fn normalize_keys(dict: &Dict) -> Dict {
    const ABBREVIATIONS: [(&str, &str); 10] = [
        ("W", "Width"),
        ("H", "Height"),
        ("BPC", "BitsPerComponent"),
        ("CS", "ColorSpace"),
        ("F", "Filter"),
        ("DP", "DecodeParms"),
        ("D", "Decode"),
        ("IM", "ImageMask"),
        ("I", "Interpolate"),
        ("SMask", "SMask"),
    ];
    let mut normalized = Dict::new();
    for (key, value) in dict.entries() {
        let full = ABBREVIATIONS
            .iter()
            .find(|(short, _)| short == key)
            .map_or(key.as_str(), |(_, full)| *full);
        normalized.insert(full.to_owned(), value.clone());
    }
    normalized
}

fn get<'a>(dict: &'a Dict, keys: &[&str]) -> Option<&'a Object> {
    keys.iter().find_map(|key| dict.get(key))
}

fn resolve_array(document: &Document, object: &Object) -> Vec<f64> {
    match document.resolve(object) {
        Object::Array(items) => items
            .iter()
            .filter_map(|item| document.resolve(item).as_f64())
            .collect(),
        _ => Vec::new(),
    }
}

fn parse_color_space(
    document: &Document,
    object: &Object,
    resources: Option<&Dict>,
    depth: usize,
) -> Option<ColorSpace> {
    if depth > 8 {
        return None;
    }
    match document.resolve(object) {
        Object::Name(name) => match name.as_str() {
            "DeviceGray" | "G" | "CalGray" => Some(ColorSpace::Gray),
            "DeviceRGB" | "RGB" | "CalRGB" => Some(ColorSpace::Rgb),
            "DeviceCMYK" | "CMYK" => Some(ColorSpace::Cmyk),
            other => {
                let resources = resources?;
                let color_spaces = match document.resolve(resources.get("ColorSpace")?) {
                    Object::Dict(dict) => dict,
                    _ => return None,
                };
                let named = color_spaces.get(other)?;
                parse_color_space(document, named, Some(resources), depth + 1)
            }
        },
        Object::Array(items) => {
            let family = match items.first().map(|value| document.resolve(value)) {
                Some(Object::Name(name)) => name,
                _ => return None,
            };
            match family.as_str() {
                "ICCBased" => {
                    let stream = items.get(1).map(|value| document.resolve(value))?;
                    let Object::Stream(stream) = stream else {
                        return None;
                    };
                    match stream.dict.get_int("N").unwrap_or(3) {
                        1 => Some(ColorSpace::Gray),
                        4 => Some(ColorSpace::Cmyk),
                        _ => Some(ColorSpace::Rgb),
                    }
                }
                "Indexed" | "I" => {
                    let base = parse_color_space(document, items.get(1)?, resources, depth + 1)?;
                    let hival = usize::try_from(document.resolve(items.get(2)?).as_int()?).ok()?;
                    let lookup = match document.resolve(items.get(3)?) {
                        Object::String(bytes) => bytes,
                        Object::Stream(stream) => decode_stream(&stream.dict, &stream.data).ok()?,
                        _ => return None,
                    };
                    Some(ColorSpace::Indexed {
                        base: Box::new(base),
                        lookup,
                        hival,
                    })
                }
                "CalGray" | "Separation" => Some(ColorSpace::Gray),
                "CalRGB" | "Lab" => Some(ColorSpace::Rgb),
                "DeviceN" => Some(ColorSpace::Cmyk),
                "Pattern" => None,
                _ => None,
            }
        }
        _ => None,
    }
}

fn bit_sample(row: &[u8], index: usize, bits: u8) -> f64 {
    match bits {
        8 => f64::from(*row.get(index).unwrap_or(&0)),
        16 => {
            let high = u16::from(*row.get(index * 2).unwrap_or(&0));
            let low = u16::from(*row.get(index * 2 + 1).unwrap_or(&0));
            f64::from((high << 8) | low)
        }
        other => {
            let bits = usize::from(other);
            let bit_offset = index * bits;
            let byte = row.get(bit_offset / 8).copied().unwrap_or(0);
            let shift = 8 - bits - (bit_offset % 8);
            f64::from((byte >> shift) & ((1u8 << bits) - 1))
        }
    }
}

fn to_rgb(color_space: &ColorSpace, values: &[f64]) -> (f64, f64, f64) {
    match color_space {
        ColorSpace::Gray => {
            let g = values.first().copied().unwrap_or(0.0).clamp(0.0, 1.0);
            (g, g, g)
        }
        ColorSpace::Rgb => (
            values.first().copied().unwrap_or(0.0),
            values.get(1).copied().unwrap_or(0.0),
            values.get(2).copied().unwrap_or(0.0),
        ),
        ColorSpace::Cmyk => {
            let c = values.first().copied().unwrap_or(0.0);
            let m = values.get(1).copied().unwrap_or(0.0);
            let y = values.get(2).copied().unwrap_or(0.0);
            let k = values.get(3).copied().unwrap_or(0.0);
            (
                (1.0 - c) * (1.0 - k),
                (1.0 - m) * (1.0 - k),
                (1.0 - y) * (1.0 - k),
            )
        }
        ColorSpace::Indexed {
            base,
            lookup,
            hival,
        } => {
            let index = values
                .first()
                .copied()
                .unwrap_or(0.0)
                .round()
                .clamp(0.0, *hival as f64) as usize;
            let components = base.components();
            let start = index * components;
            let sample =
                |offset: usize| f64::from(lookup.get(start + offset).copied().unwrap_or(0)) / 255.0;
            let base_values: Vec<f64> = (0..components).map(sample).collect();
            to_rgb(base, &base_values)
        }
    }
}

fn to_byte(value: f64) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}
