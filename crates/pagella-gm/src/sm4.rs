//! SM4 block cipher (GB/T 32907-2016) with ECB/CBC/CTR helpers.

const SBOX: [u8; 256] = [
    0xd6, 0x90, 0xe9, 0xfe, 0xcc, 0xe1, 0x3d, 0xb7, 0x16, 0xb6, 0x14, 0xc2, 0x28, 0xfb, 0x2c, 0x05,
    0x2b, 0x67, 0x9a, 0x76, 0x2a, 0xbe, 0x04, 0xc3, 0xaa, 0x44, 0x13, 0x26, 0x49, 0x86, 0x06, 0x99,
    0x9c, 0x42, 0x50, 0xf4, 0x91, 0xef, 0x98, 0x7a, 0x33, 0x54, 0x0b, 0x43, 0xed, 0xcf, 0xac, 0x62,
    0xe4, 0xb3, 0x1c, 0xa9, 0xc9, 0x08, 0xe8, 0x95, 0x80, 0xdf, 0x94, 0xfa, 0x75, 0x8f, 0x3f, 0xa6,
    0x47, 0x07, 0xa7, 0xfc, 0xf3, 0x73, 0x17, 0xba, 0x83, 0x59, 0x3c, 0x19, 0xe6, 0x85, 0x4f, 0xa8,
    0x68, 0x6b, 0x81, 0xb2, 0x71, 0x64, 0xda, 0x8b, 0xf8, 0xeb, 0x0f, 0x4b, 0x70, 0x56, 0x9d, 0x35,
    0x1e, 0x24, 0x0e, 0x5e, 0x63, 0x58, 0xd1, 0xa2, 0x25, 0x22, 0x7c, 0x3b, 0x01, 0x21, 0x78, 0x87,
    0xd4, 0x00, 0x46, 0x57, 0x9f, 0xd3, 0x27, 0x52, 0x4c, 0x36, 0x02, 0xe7, 0xa0, 0xc4, 0xc8, 0x9e,
    0xea, 0xbf, 0x8a, 0xd2, 0x40, 0xc7, 0x38, 0xb5, 0xa3, 0xf7, 0xf2, 0xce, 0xf9, 0x61, 0x15, 0xa1,
    0xe0, 0xae, 0x5d, 0xa4, 0x9b, 0x34, 0x1a, 0x55, 0xad, 0x93, 0x32, 0x30, 0xf5, 0x8c, 0xb1, 0xe3,
    0x1d, 0xf6, 0xe2, 0x2e, 0x82, 0x66, 0xca, 0x60, 0xc0, 0x29, 0x23, 0xab, 0x0d, 0x53, 0x4e, 0x6f,
    0xd5, 0xdb, 0x37, 0x45, 0xde, 0xfd, 0x8e, 0x2f, 0x03, 0xff, 0x6a, 0x72, 0x6d, 0x6c, 0x5b, 0x51,
    0x8d, 0x1b, 0xaf, 0x92, 0xbb, 0xdd, 0xbc, 0x7f, 0x11, 0xd9, 0x5c, 0x41, 0x1f, 0x10, 0x5a, 0xd8,
    0x0a, 0xc1, 0x31, 0x88, 0xa5, 0xcd, 0x7b, 0xbd, 0x2d, 0x74, 0xd0, 0x12, 0xb8, 0xe5, 0xb4, 0xb0,
    0x89, 0x69, 0x97, 0x4a, 0x0c, 0x96, 0x77, 0x7e, 0x65, 0xb9, 0xf1, 0x09, 0xc5, 0x6e, 0xc6, 0x84,
    0x18, 0xf0, 0x7d, 0xec, 0x3a, 0xdc, 0x4d, 0x20, 0x79, 0xee, 0x5f, 0x3e, 0xd7, 0xcb, 0x39, 0x48,
];

const FK: [u32; 4] = [0xa3b1_bac6, 0x56aa_3350, 0x677d_9197, 0xb270_22dc];

const CK: [u32; 32] = [
    0x0007_0e15,
    0x1c23_2a31,
    0x383f_464d,
    0x545b_6269,
    0x7077_7e85,
    0x8c93_9aa1,
    0xa8af_b6bd,
    0xc4cb_d2d9,
    0xe0e7_eef5,
    0xfc03_0a11,
    0x181f_262d,
    0x343b_4249,
    0x5057_5e65,
    0x6c73_7a81,
    0x888f_969d,
    0xa4ab_b2b9,
    0xc0c7_ced5,
    0xdce3_eaf1,
    0xf8ff_060d,
    0x141b_2229,
    0x3037_3e45,
    0x4c53_5a61,
    0x686f_767d,
    0x848b_9299,
    0xa0a7_aeb5,
    0xbcc3_cad1,
    0xd8df_e6ed,
    0xf4fb_0209,
    0x1017_1e25,
    0x2c33_3a41,
    0x484f_565d,
    0x646b_7279,
];

/// SM4 block cipher key schedule.
#[derive(Debug, Clone)]
pub struct Sm4 {
    round_keys: [u32; 32],
}

impl Sm4 {
    /// Builds a key schedule from a 16-byte key.
    #[must_use]
    pub fn new(key: [u8; 16]) -> Self {
        let mut k = [0u32; 4];
        for (index, chunk) in key.chunks_exact(4).enumerate() {
            k[index] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) ^ FK[index];
        }
        let mut round_keys = [0u32; 32];
        for i in 0..32 {
            let temp = k[1] ^ k[2] ^ k[3] ^ CK[i];
            let next = k[0] ^ t_prime(temp);
            round_keys[i] = next;
            k[0] = k[1];
            k[1] = k[2];
            k[2] = k[3];
            k[3] = next;
        }
        Self { round_keys }
    }

    /// Encrypts a single 16-byte block.
    #[must_use]
    pub fn encrypt_block(&self, block: [u8; 16]) -> [u8; 16] {
        let mut x = [0u32; 4];
        for (index, chunk) in block.chunks_exact(4).enumerate() {
            x[index] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for round_key in &self.round_keys {
            let next = x[0] ^ t(x[1] ^ x[2] ^ x[3] ^ *round_key);
            x[0] = x[1];
            x[1] = x[2];
            x[2] = x[3];
            x[3] = next;
        }
        let out = [x[3], x[2], x[1], x[0]];
        let mut bytes = [0u8; 16];
        for (chunk, word) in bytes.chunks_exact_mut(4).zip(out.iter()) {
            chunk.copy_from_slice(&word.to_be_bytes());
        }
        bytes
    }

    /// Decrypts a single 16-byte block.
    #[must_use]
    pub fn decrypt_block(&self, block: [u8; 16]) -> [u8; 16] {
        let mut x = [0u32; 4];
        for (index, chunk) in block.chunks_exact(4).enumerate() {
            x[index] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for round_key in self.round_keys.iter().rev() {
            let next = x[0] ^ t(x[1] ^ x[2] ^ x[3] ^ *round_key);
            x[0] = x[1];
            x[1] = x[2];
            x[2] = x[3];
            x[3] = next;
        }
        let out = [x[3], x[2], x[1], x[0]];
        let mut bytes = [0u8; 16];
        for (chunk, word) in bytes.chunks_exact_mut(4).zip(out.iter()) {
            chunk.copy_from_slice(&word.to_be_bytes());
        }
        bytes
    }
}

fn t(value: u32) -> u32 {
    let b = value.to_be_bytes();
    let sub = [
        SBOX[b[0] as usize],
        SBOX[b[1] as usize],
        SBOX[b[2] as usize],
        SBOX[b[3] as usize],
    ];
    let b = u32::from_be_bytes(sub);
    b ^ b.rotate_left(2) ^ b.rotate_left(10) ^ b.rotate_left(18) ^ b.rotate_left(24)
}

fn t_prime(value: u32) -> u32 {
    let b = value.to_be_bytes();
    let sub = [
        SBOX[b[0] as usize],
        SBOX[b[1] as usize],
        SBOX[b[2] as usize],
        SBOX[b[3] as usize],
    ];
    let b = u32::from_be_bytes(sub);
    b ^ b.rotate_left(13) ^ b.rotate_left(23)
}

/// Encrypts a single block with SM4.
#[must_use]
pub fn sm4_encrypt_block(key: [u8; 16], block: [u8; 16]) -> [u8; 16] {
    Sm4::new(key).encrypt_block(block)
}

/// Decrypts a single block with SM4.
#[must_use]
pub fn sm4_decrypt_block(key: [u8; 16], block: [u8; 16]) -> [u8; 16] {
    Sm4::new(key).decrypt_block(block)
}

/// Encrypts with SM4-CBC and PKCS#7 padding.
#[must_use]
pub fn sm4_cbc_encrypt(key: [u8; 16], iv: [u8; 16], plaintext: &[u8]) -> Vec<u8> {
    let cipher = Sm4::new(key);
    let pad = 16 - (plaintext.len() % 16);
    let mut padded = plaintext.to_vec();
    padded.extend(std::iter::repeat_n(pad as u8, pad));
    let mut out = Vec::with_capacity(padded.len());
    let mut prev = iv;
    for chunk in padded.chunks_exact(16) {
        let mut block = [0u8; 16];
        for index in 0..16 {
            block[index] = chunk[index] ^ prev[index];
        }
        let encrypted = cipher.encrypt_block(block);
        out.extend_from_slice(&encrypted);
        prev = encrypted;
    }
    out
}

/// Decrypts with SM4-CBC and PKCS#7 padding.
#[must_use]
pub fn sm4_cbc_decrypt(key: [u8; 16], iv: [u8; 16], ciphertext: &[u8]) -> Option<Vec<u8>> {
    if ciphertext.is_empty() || ciphertext.len() % 16 != 0 {
        return None;
    }
    let cipher = Sm4::new(key);
    let mut out = Vec::with_capacity(ciphertext.len());
    let mut prev = iv;
    for chunk in ciphertext.chunks_exact(16) {
        let mut block = [0u8; 16];
        block.copy_from_slice(chunk);
        let decrypted = cipher.decrypt_block(block);
        for index in 0..16 {
            out.push(decrypted[index] ^ prev[index]);
        }
        prev = block;
    }
    let pad = *out.last()? as usize;
    if pad == 0 || pad > 16 || out.len() < pad {
        return None;
    }
    if out[out.len() - pad..]
        .iter()
        .any(|byte| *byte as usize != pad)
    {
        return None;
    }
    out.truncate(out.len() - pad);
    Some(out)
}

/// Encrypts with SM4-CTR using a big-endian 128-bit counter in the `iv`.
#[must_use]
pub fn sm4_ctr(key: [u8; 16], iv: [u8; 16], data: &[u8]) -> Vec<u8> {
    let cipher = Sm4::new(key);
    let mut out = Vec::with_capacity(data.len());
    let mut counter = u128::from_be_bytes(iv);
    for chunk in data.chunks(16) {
        let keystream = cipher.encrypt_block(counter.to_be_bytes());
        for (index, byte) in chunk.iter().enumerate() {
            out.push(byte ^ keystream[index]);
        }
        counter = counter.wrapping_add(1);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn encrypts_standard_vector() {
        let key = [
            0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0xfe, 0xdc, 0xba, 0x98, 0x76, 0x54,
            0x32, 0x10,
        ];
        let block = key;
        assert_eq!(
            hex(&sm4_encrypt_block(key, block)),
            "681edf34d206965e86b3e94f536e4246"
        );
        assert_eq!(sm4_decrypt_block(key, sm4_encrypt_block(key, block)), block);
    }

    #[test]
    fn cbc_and_ctr_match_standard_vectors() {
        let key = [
            0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0xfe, 0xdc, 0xba, 0x98, 0x76, 0x54,
            0x32, 0x10,
        ];
        let iv = [
            0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d,
            0x0e, 0x0f,
        ];
        assert_eq!(
            hex(&sm4_cbc_encrypt(key, iv, b"hello world!")),
            "a64620bb8d94a98452b1e7ac547eb7e7"
        );
        assert_eq!(
            hex(&sm4_ctr(key, iv, b"hello world!")),
            "6efdf00d52861fc258e193a3"
        );
        assert_eq!(
            sm4_ctr(key, iv, &sm4_ctr(key, iv, b"hello world!")),
            b"hello world!"
        );
        assert_eq!(
            sm4_cbc_decrypt(key, iv, &sm4_cbc_encrypt(key, iv, b"hello world!")).as_deref(),
            Some(&b"hello world!"[..])
        );
    }
}
