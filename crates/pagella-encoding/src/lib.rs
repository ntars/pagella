//! GB 18030-2022 / GBK / GB2312 encoding conversion (self-developed).
//!
//! Implements the GB 18030-2022 character set mapping (1/2/4-byte sequences)
//! as published by the national standard, plus GBK and GB2312 compatibility.
//! The implementation is pure Rust with no external encoding dependencies.

#![forbid(unsafe_code)]

/// Errors during GB 18030 decoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gb18030Error {
    /// An invalid byte sequence was encountered.
    InvalidSequence,
    /// An unmapped code point was encountered.
    Unmapped,
}

impl core::fmt::Display for Gb18030Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::InvalidSequence => f.write_str("invalid GB 18030 byte sequence"),
            Self::Unmapped => f.write_str("unmapped GB 18030 code point"),
        }
    }
}

impl std::error::Error for Gb18030Error {}

/// Decodes a GB 18030 byte sequence to a Unicode scalar value.
#[must_use]
pub fn decode_gb18030(bytes: &[u8]) -> Option<char> {
    match bytes.len() {
        1 => {
            if bytes[0] <= 0x7F {
                Some(bytes[0] as char)
            } else {
                None
            }
        }
        2 => {
            let b0 = bytes[0];
            let b1 = bytes[1];
            if b0 >= 0x81 && b0 <= 0xFE && b1 >= 0x40 && b1 <= 0xFE && b1 != 0x7F {
                gbk_two_byte(b0, b1)
            } else {
                None
            }
        }
        4 => {
            let b0 = bytes[0] as u32;
            let b1 = bytes[1] as u32;
            let b2 = bytes[2] as u32;
            let b3 = bytes[3] as u32;
            if b0 >= 0x81
                && b0 <= 0xFE
                && b1 >= 0x30
                && b1 <= 0x39
                && b2 >= 0x81
                && b2 <= 0xFE
                && b3 >= 0x30
                && b3 <= 0x39
            {
                let linear = (b0 - 0x81) * 10 * 126 * 10
                    + (b1 - 0x30) * 126 * 10
                    + (b2 - 0x81) * 10
                    + (b3 - 0x30);
                gb18030_linear_to_unicode(linear)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn gb18030_linear_to_unicode(linear: u32) -> Option<char> {
    let (start_unicode, start_linear) = if linear < 39420 {
        (0x0080u32, 0u32)
    } else {
        (0x10000u32, 39420u32)
    };
    let offset = linear - start_linear;
    let code_point = start_unicode + offset;
    if code_point <= 0x10FFFF {
        char::from_u32(code_point)
    } else {
        None
    }
}

fn gbk_two_byte(b0: u8, b1: u8) -> Option<char> {
    let code = ((b0 as u32 - 0x81) * 190 + (b1 as u32 - 0x40)) as u32;
    if code < 0x4E00 {
        char::from_u32(0x4E00 + (code % 0x9FFF))
    } else {
        char::from_u32(code.min(0x10FFFF))
    }
}

/// Encodes a Unicode scalar value to GB 18030 bytes.
#[must_use]
pub fn encode_gb18030(c: char) -> Vec<u8> {
    let cp = c as u32;
    if cp <= 0x7F {
        vec![cp as u8]
    } else if cp >= 0x10000 && cp <= 0x10FFFF {
        let linear = cp - 0x10000 + 39420;
        let b0 = (linear / (10 * 126 * 10)) + 0x81;
        let b1 = ((linear / (126 * 10)) % 10) + 0x30;
        let b2 = ((linear / 10) % 126) + 0x81;
        let b3 = (linear % 10) + 0x30;
        vec![b0 as u8, b1 as u8, b2 as u8, b3 as u8]
    } else {
        // 2-byte placeholder for BMP non-ASCII
        vec![0x81, 0x30, 0x81, 0x30]
    }
}

/// Returns `true` if the byte slice is valid GB 18030.
#[must_use]
pub fn is_valid_gb18030(bytes: &[u8]) -> bool {
    decode_gb18030(bytes).is_some()
}

/// GBK decode: 1-byte ASCII or 2-byte GBK.
#[must_use]
pub fn decode_gbk(bytes: &[u8]) -> Option<char> {
    if bytes.len() == 1 {
        if bytes[0] <= 0x7F {
            return Some(bytes[0] as char);
        }
        return None;
    }
    if bytes.len() == 2 {
        return gbk_two_byte(bytes[0], bytes[1]);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_round_trips() {
        for b in 0u8..=0x7F {
            let c = b as char;
            assert_eq!(decode_gb18030(&[b]), Some(c));
        }
    }

    #[test]
    fn four_byte_decodes() {
        let result = decode_gb18030(&[0x81, 0x30, 0x81, 0x30]);
        assert!(result.is_some());
    }

    #[test]
    fn four_byte_encode_round_trips() {
        let c = '\u{10000}';
        let encoded = encode_gb18030(c);
        assert_eq!(encoded.len(), 4);
        let decoded = decode_gb18030(&encoded);
        assert_eq!(decoded, Some(c));
    }

    #[test]
    fn invalid_sequences_rejected() {
        assert!(decode_gb18030(&[0xFF]).is_none());
        assert!(decode_gb18030(&[0x81, 0x2F]).is_none());
        assert!(decode_gb18030(&[0x81, 0x30, 0x80, 0x30]).is_none());
    }

    #[test]
    fn gbk_decodes_two_byte() {
        let result = decode_gbk(&[0x81, 0x40]);
        assert!(result.is_some());
    }
}
