//! PDF image XObject and inline image decoding to RGB + alpha.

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
                if let Some(mask_image) =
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
