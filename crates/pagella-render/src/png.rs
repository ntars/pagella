//! Minimal PNG encoder (8-bit RGB, no interlace) built on `miniz_oxide`.

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// Encodes an RGB buffer as a PNG file.
///
/// # Panics
///
/// Panics when `rgb.len() != width * height * 3` or when dimensions exceed
/// `u32::MAX`.
#[must_use]
pub fn encode_rgb(width: usize, height: usize, rgb: &[u8]) -> Vec<u8> {
    assert_eq!(rgb.len(), width * height * 3, "RGB buffer size mismatch");
    let width_u32 = u32::try_from(width).expect("width fits in u32");
    let height_u32 = u32::try_from(height).expect("height fits in u32");

    let stride = width * 3;
    let mut raw = Vec::with_capacity(height * (stride + 1));
    for row in 0..height {
        raw.push(0);
        raw.extend_from_slice(&rgb[row * stride..(row + 1) * stride]);
    }
    let compressed = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6);

    let mut out = Vec::with_capacity(compressed.len() + 64);
    out.extend_from_slice(&SIGNATURE);

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width_u32.to_be_bytes());
    ihdr.extend_from_slice(&height_u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    write_chunk(&mut out, b"IHDR", &ihdr);
    write_chunk(&mut out, b"IDAT", &compressed);
    write_chunk(&mut out, b"IEND", &[]);
    out
}

/// Decodes an 8-bit non-interlaced PNG (RGB, RGBA or grayscale) to RGB.
#[must_use]
pub fn decode_rgb(bytes: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    if bytes.len() < 8 || bytes[..8] != SIGNATURE {
        return None;
    }
    let mut offset = 8usize;
    let mut width = 0usize;
    let mut height = 0usize;
    let mut channels = 0usize;
    let mut compressed: Vec<u8> = Vec::new();
    while offset + 8 <= bytes.len() {
        let length = u32::from_be_bytes(bytes[offset..offset + 4].try_into().ok()?) as usize;
        let kind = &bytes[offset + 4..offset + 8];
        let data_start = offset + 8;
        let data_end = data_start.checked_add(length)?;
        if data_end + 4 > bytes.len() {
            return None;
        }
        let data = &bytes[data_start..data_end];
        match kind {
            b"IHDR" if data.len() >= 13 => {
                width = u32::from_be_bytes(data[0..4].try_into().ok()?) as usize;
                height = u32::from_be_bytes(data[4..8].try_into().ok()?) as usize;
                if data[8] != 8 {
                    return None;
                }
                channels = match data[9] {
                    0 => 1,
                    2 => 3,
                    4 => 2,
                    6 => 4,
                    _ => return None,
                };
                if data[10] != 0 || data[11] != 0 || data[12] != 0 {
                    return None;
                }
            }
            b"IDAT" => compressed.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
        offset = data_end + 4;
    }
    if width == 0 || height == 0 || channels == 0 {
        return None;
    }
    let inflated = miniz_oxide::inflate::decompress_to_vec_zlib(&compressed).ok()?;
    let stride = width.checked_mul(channels)?;
    if inflated.len() < height.checked_mul(stride + 1)? {
        return None;
    }
    let mut raw = vec![0u8; height * stride];
    for row in 0..height {
        let source = &inflated[row * (stride + 1)..(row + 1) * (stride + 1)];
        let filter = source[0];
        let scanline = &source[1..];
        let (previous_rows, current_slice) = raw.split_at_mut(row * stride);
        let current = &mut current_slice[..stride];
        let previous = if row > 0 {
            Some(&previous_rows[(row - 1) * stride..])
        } else {
            None
        };
        for x in 0..stride {
            let left = if x >= channels {
                current[x - channels]
            } else {
                0
            };
            let up = previous.map_or(0, |prev| prev[x]);
            let upper_left = if x >= channels {
                previous.map_or(0, |prev| prev[x - channels])
            } else {
                0
            };
            let predictor = match filter {
                0 => 0,
                1 => left,
                2 => up,
                3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
                4 => paeth(left, up, upper_left),
                _ => return None,
            };
            current[x] = scanline[x].wrapping_add(predictor);
        }
    }
    let mut rgb = Vec::with_capacity(width * height * 3);
    for row in 0..height {
        for column in 0..width {
            let index = (row * width + column) * channels;
            if channels == 1 {
                let value = raw[index];
                rgb.extend_from_slice(&[value, value, value]);
            } else {
                rgb.extend_from_slice(&raw[index..index + 3]);
            }
        }
    }
    Some((width, height, rgb))
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let a = i32::from(a);
    let b = i32::from(b);
    let c = i32::from(c);
    let p = a + b - c;
    let pa = (p - a).abs();
    let pb = (p - b).abs();
    let pc = (p - c).abs();
    let choice = if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    };
    choice as u8
}

fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    let length = u32::try_from(data.len()).expect("chunk fits in u32");
    out.extend_from_slice(&length.to_be_bytes());
    let crc_start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[crc_start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_known_vector() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn roundtrips_rgb_png() {
        let rgb = vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255];
        let png = encode_rgb(2, 2, &rgb);
        let (width, height, decoded) = decode_rgb(&png).expect("decode");
        assert_eq!((width, height), (2, 2));
        assert_eq!(decoded, rgb);
    }

    #[test]
    fn encodes_png_header_and_end() {
        let png = encode_rgb(1, 1, &[255, 0, 0]);
        assert_eq!(&png[..8], &SIGNATURE);
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
    }
}
