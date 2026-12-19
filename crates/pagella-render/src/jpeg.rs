//! Minimal baseline JPEG encoder (8-bit RGB, 4:4:4, standard Huffman tables).

use std::f64::consts::PI;

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

const LUMA_QUANT: [i32; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113,
    92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];

const CHROMA_QUANT: [i32; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];

const DC_LUMA_BITS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const DC_LUMA_VALUES: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const DC_CHROMA_BITS: [u8; 16] = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
const DC_CHROMA_VALUES: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const AC_LUMA_BITS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 125];
const AC_LUMA_VALUES: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07,
    0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0,
    0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28,
    0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
    0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
    0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7,
    0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5,
    0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2,
    0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];
const AC_CHROMA_BITS: [u8; 16] = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 119];
const AC_CHROMA_VALUES: [u8; 162] = [
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71,
    0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0,
    0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18, 0x19, 0x1a, 0x26,
    0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48,
    0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68,
    0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87,
    0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5,
    0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3,
    0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda,
    0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

struct Huffman {
    codes: [u16; 256],
    lengths: [u8; 256],
}

impl Huffman {
    fn new(bits: &[u8; 16], values: &[u8]) -> Self {
        let mut codes = [0u16; 256];
        let mut lengths = [0u8; 256];
        let mut code = 0u16;
        let mut index = 0usize;
        for (bit_length, count) in (1u8..=16).zip(bits.iter().copied()) {
            for _ in 0..count {
                let symbol = values[index] as usize;
                codes[symbol] = code;
                lengths[symbol] = bit_length;
                code = code.wrapping_add(1);
                index += 1;
            }
            code <<= 1;
        }
        Self { codes, lengths }
    }
}

struct BitWriter {
    out: Vec<u8>,
    byte: u8,
    filled: u8,
}

impl BitWriter {
    fn new() -> Self {
        Self {
            out: Vec::new(),
            byte: 0,
            filled: 0,
        }
    }

    fn write(&mut self, value: u32, count: u8) {
        for shift in (0..count).rev() {
            self.byte = (self.byte << 1) | ((value >> shift) as u8 & 1);
            self.filled += 1;
            if self.filled == 8 {
                self.out.push(self.byte);
                if self.byte == 0xFF {
                    self.out.push(0x00);
                }
                self.byte = 0;
                self.filled = 0;
            }
        }
    }

    fn symbol(&mut self, table: &Huffman, symbol: u8) {
        let length = table.lengths[symbol as usize];
        self.write(u32::from(table.codes[symbol as usize]), length);
    }

    fn finish(mut self) -> Vec<u8> {
        if self.filled > 0 {
            let pad = 8 - self.filled;
            self.write((1u32 << pad) - 1, pad);
        }
        self.out
    }
}

/// Encodes an 8-bit RGB buffer as a baseline JPEG (4:4:4) with standard tables.
///
/// `quality` is clamped to `1..=100`.
///
/// # Panics
///
/// Panics when `rgb.len() != width * height * 3` or dimensions exceed
/// `u16::MAX`.
#[must_use]
pub fn encode_rgb(width: usize, height: usize, rgb: &[u8], quality: u8) -> Vec<u8> {
    assert_eq!(rgb.len(), width * height * 3, "RGB buffer size mismatch");
    assert!(width > 0 && height > 0, "image dimensions must be non-zero");
    let width_u16 = u16::try_from(width).expect("width fits in u16");
    let height_u16 = u16::try_from(height).expect("height fits in u16");
    let quality = quality.clamp(1, 100);
    let luma_quant = scale_quant(&LUMA_QUANT, quality);
    let chroma_quant = scale_quant(&CHROMA_QUANT, quality);

    let pixel_count = width * height;
    let mut y_plane = vec![0u8; pixel_count];
    let mut cb_plane = vec![0u8; pixel_count];
    let mut cr_plane = vec![0u8; pixel_count];
    for (index, pixel) in rgb.chunks_exact(3).enumerate() {
        let (red, green, blue) = (
            f64::from(pixel[0]),
            f64::from(pixel[1]),
            f64::from(pixel[2]),
        );
        y_plane[index] = clamp_u8(0.299 * red + 0.587 * green + 0.114 * blue);
        cb_plane[index] = clamp_u8(-0.168_736 * red - 0.331_264 * green + 0.5 * blue + 128.0);
        cr_plane[index] = clamp_u8(0.5 * red - 0.418_688 * green - 0.081_312 * blue + 128.0);
    }

    let mut cos_table = [[0.0f64; 8]; 8];
    for (x, row) in cos_table.iter_mut().enumerate() {
        for (u, value) in row.iter_mut().enumerate() {
            *value = (((2 * x + 1) as f64) * (u as f64) * PI / 16.0).cos();
        }
    }

    let dc_luma = Huffman::new(&DC_LUMA_BITS, &DC_LUMA_VALUES);
    let dc_chroma = Huffman::new(&DC_CHROMA_BITS, &DC_CHROMA_VALUES);
    let ac_luma = Huffman::new(&AC_LUMA_BITS, &AC_LUMA_VALUES);
    let ac_chroma = Huffman::new(&AC_CHROMA_BITS, &AC_CHROMA_VALUES);

    let mut out = Vec::new();
    out.extend_from_slice(&[0xFF, 0xD8]);
    out.extend_from_slice(&[
        0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0x01, 0x00, 0x00, 0x01, 0x00,
        0x01, 0x00, 0x00,
    ]);
    write_dqt(&mut out, 0, &luma_quant);
    write_dqt(&mut out, 1, &chroma_quant);
    out.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
    out.extend_from_slice(&height_u16.to_be_bytes());
    out.extend_from_slice(&width_u16.to_be_bytes());
    out.extend_from_slice(&[0x03, 0x01, 0x11, 0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01]);
    write_dht(&mut out, 0x00, &DC_LUMA_BITS, &DC_LUMA_VALUES);
    write_dht(&mut out, 0x10, &AC_LUMA_BITS, &AC_LUMA_VALUES);
    write_dht(&mut out, 0x01, &DC_CHROMA_BITS, &DC_CHROMA_VALUES);
    write_dht(&mut out, 0x11, &AC_CHROMA_BITS, &AC_CHROMA_VALUES);
    out.extend_from_slice(&[
        0xFF, 0xDA, 0x00, 0x0C, 0x03, 0x01, 0x00, 0x02, 0x11, 0x03, 0x11, 0x00, 0x3F, 0x00,
    ]);

    let mut writer = BitWriter::new();
    let mut previous_dc = [0i32; 3];
    for block_y in (0..height).step_by(8) {
        for block_x in (0..width).step_by(8) {
            for (component, previous_dc) in previous_dc.iter_mut().enumerate() {
                let (plane, quant, dc_table, ac_table) = match component {
                    0 => (&y_plane, &luma_quant, &dc_luma, &ac_luma),
                    1 => (&cb_plane, &chroma_quant, &dc_chroma, &ac_chroma),
                    _ => (&cr_plane, &chroma_quant, &dc_chroma, &ac_chroma),
                };
                encode_block(
                    &mut writer,
                    plane,
                    width,
                    height,
                    block_x,
                    block_y,
                    quant,
                    dc_table,
                    ac_table,
                    previous_dc,
                    &cos_table,
                );
            }
        }
    }
    out.extend_from_slice(&writer.finish());
    out.extend_from_slice(&[0xFF, 0xD9]);
    out
}

fn write_dqt(out: &mut Vec<u8>, id: u8, quant: &[i32; 64]) {
    out.extend_from_slice(&[0xFF, 0xDB, 0x00, 0x43, id]);
    for &natural in &ZIGZAG {
        out.push(quant[natural] as u8);
    }
}

fn write_dht(out: &mut Vec<u8>, class_id: u8, bits: &[u8; 16], values: &[u8]) {
    let length = 2 + 1 + 16 + values.len();
    out.extend_from_slice(&[0xFF, 0xC4]);
    out.extend_from_slice(&(length as u16).to_be_bytes());
    out.push(class_id);
    out.extend_from_slice(bits);
    out.extend_from_slice(values);
}

#[allow(clippy::too_many_arguments)]
fn encode_block(
    writer: &mut BitWriter,
    plane: &[u8],
    width: usize,
    height: usize,
    block_x: usize,
    block_y: usize,
    quant: &[i32; 64],
    dc_table: &Huffman,
    ac_table: &Huffman,
    previous_dc: &mut i32,
    cos_table: &[[f64; 8]; 8],
) {
    let mut block = [0.0f64; 64];
    for y in 0..8 {
        let source_y = (block_y + y).min(height - 1);
        for x in 0..8 {
            let source_x = (block_x + x).min(width - 1);
            block[y * 8 + x] = f64::from(plane[source_y * width + source_x]) - 128.0;
        }
    }
    let mut rows = [0.0f64; 64];
    for y in 0..8 {
        for u in 0..8 {
            let mut sum = 0.0;
            for x in 0..8 {
                sum += block[y * 8 + x] * cos_table[x][u];
            }
            rows[y * 8 + u] = sum;
        }
    }
    let inv_sqrt2 = std::f64::consts::FRAC_1_SQRT_2;
    let mut coefficients = [0.0f64; 64];
    for v in 0..8 {
        let cv = if v == 0 { inv_sqrt2 } else { 1.0 };
        for u in 0..8 {
            let cu = if u == 0 { inv_sqrt2 } else { 1.0 };
            let mut sum = 0.0;
            for y in 0..8 {
                sum += rows[y * 8 + u] * cos_table[y][v];
            }
            coefficients[v * 8 + u] = 0.25 * cu * cv * sum;
        }
    }
    let mut zigzag = [0i32; 64];
    for (slot, &natural) in zigzag.iter_mut().zip(ZIGZAG.iter()) {
        *slot = (coefficients[natural] / f64::from(quant[natural])).round() as i32;
    }
    let dc = zigzag[0];
    let difference = dc - *previous_dc;
    *previous_dc = dc;
    let (dc_category, dc_bits) = magnitude(difference);
    writer.symbol(dc_table, dc_category);
    writer.write(dc_bits, dc_category);

    let mut zero_run = 0u8;
    for &value in &zigzag[1..] {
        if value == 0 {
            zero_run += 1;
            if zero_run == 16 {
                writer.symbol(ac_table, 0xF0);
                zero_run = 0;
            }
        } else {
            let (category, bits) = magnitude(value);
            let symbol = (zero_run << 4) | category;
            writer.symbol(ac_table, symbol);
            writer.write(bits, category);
            zero_run = 0;
        }
    }
    if zero_run > 0 {
        writer.symbol(ac_table, 0x00);
    }
}

fn magnitude(value: i32) -> (u8, u32) {
    if value == 0 {
        return (0, 0);
    }
    let absolute = value.unsigned_abs();
    let category = (32 - absolute.leading_zeros()) as u8;
    let bits = if value > 0 {
        value as u32
    } else {
        (value + ((1i32 << category) - 1)) as u32
    };
    (category, bits)
}

fn scale_quant(table: &[i32; 64], quality: u8) -> [i32; 64] {
    let quality = i32::from(quality);
    let scale = if quality < 50 {
        5000 / quality
    } else {
        200 - 2 * quality
    };
    let mut scaled = [0i32; 64];
    for (slot, &base) in scaled.iter_mut().zip(table.iter()) {
        *slot = ((base * scale + 50) / 100).clamp(1, 255);
    }
    scaled
}

fn clamp_u8(value: f64) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_decodes_solid_color_jpeg() {
        let rgb = [255u8, 0, 0].repeat(16 * 16);
        let encoded = encode_rgb(16, 16, &rgb, 90);
        assert_eq!(&encoded[..2], &[0xFF, 0xD8]);
        assert_eq!(&encoded[encoded.len() - 2..], &[0xFF, 0xD9]);
        let mut decoder = jpeg_decoder::Decoder::new(std::io::Cursor::new(&encoded));
        let pixels = decoder.decode().expect("decode jpeg");
        let info = decoder.info().expect("jpeg info");
        assert_eq!((info.width, info.height), (16, 16));
        let rgb_out = match info.pixel_format {
            jpeg_decoder::PixelFormat::RGB24 => pixels,
            other => panic!("unexpected pixel format {other:?}"),
        };
        let center = (8 * 16 + 8) * 3;
        assert!(rgb_out[center] > 245, "red={}", rgb_out[center]);
        assert!(rgb_out[center + 1] < 15, "green={}", rgb_out[center + 1]);
        assert!(rgb_out[center + 2] < 15, "blue={}", rgb_out[center + 2]);
    }

    #[test]
    fn encodes_odd_dimensions_and_clamps_quality() {
        let mut rgb = Vec::new();
        for y in 0..7 {
            for x in 0..9 {
                rgb.extend_from_slice(&[(x * 20) as u8, (y * 30) as u8, 100]);
            }
        }
        let low = encode_rgb(9, 7, &rgb, 1);
        let high = encode_rgb(9, 7, &rgb, 250);
        assert!(low.len() < high.len());
        let mut decoder = jpeg_decoder::Decoder::new(std::io::Cursor::new(&low));
        let pixels = decoder.decode().expect("decode low quality");
        let info = decoder.info().expect("info");
        assert_eq!((info.width, info.height), (9, 7));
        assert_eq!(pixels.len(), 9 * 7 * 3);
        assert!(!ZIGZAG.contains(&64));
        assert_eq!(DC_LUMA_VALUES.len(), 12);
        assert_eq!(AC_LUMA_VALUES.len(), 162);
        assert_eq!(AC_CHROMA_VALUES.len(), 162);
    }
}
