//! Standard security handler (RC4, AES-128, AES-256) decryption for PDF.

use aes::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit, block_padding::NoPadding};
use sha2::{Digest, Sha256, Sha384, Sha512};

use crate::document::Document;
use crate::error::PdfError;
use crate::object::{Dict, Object};

const PADDING: [u8; 32] = [
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08,
    0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
];

type Aes128Dec = cbc::Decryptor<aes::Aes128>;
type Aes256Dec = cbc::Decryptor<aes::Aes256>;
type Aes128Enc = cbc::Encryptor<aes::Aes128>;
type Aes256Enc = cbc::Encryptor<aes::Aes256>;

/// Crypt filter method used for strings and streams.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Method {
    Identity,
    Rc4,
    Aes128,
    Aes256,
}

/// Decryption state derived from the `/Encrypt` dictionary.
#[derive(Debug, Clone)]
pub(crate) struct Encryption {
    key: Vec<u8>,
    str_method: Method,
    stm_method: Method,
}

impl Encryption {
    /// Derives the file key from the encrypt dictionary and an optional password.
    pub(crate) fn from_document(
        document: &Document,
        encrypt: &Object,
        password: Option<&str>,
    ) -> Result<Self, PdfError> {
        let Object::Dict(dict) = document.resolve(encrypt) else {
            return Err(PdfError::Encrypted);
        };
        if dict.get_name("Filter").unwrap_or("Standard") != "Standard" {
            return Err(PdfError::Unsupported(
                "non-standard security handlers are not supported".to_owned(),
            ));
        }
        let v = dict.get_int("V").unwrap_or(0).max(0) as u32;
        let r = dict.get_int("R").unwrap_or(2).max(0) as u32;
        let length_bits = dict.get_int("Length").unwrap_or(40).clamp(40, 256) as usize;
        let o = string_value(document, &dict, "O")?;
        let u = string_value(document, &dict, "U")?;
        let oe = string_value(document, &dict, "OE").unwrap_or_default();
        let ue = string_value(document, &dict, "UE").unwrap_or_default();
        let owner_encrypted = dict.get_bool("EncryptMetadata").unwrap_or(true);
        let id0 = document
            .trailer
            .get("ID")
            .and_then(|value| match document.resolve(value) {
                Object::Array(items) => items.first().cloned(),
                _ => None,
            })
            .and_then(|item| match document.resolve(&item) {
                Object::String(bytes) => Some(bytes),
                _ => None,
            })
            .unwrap_or_default();
        let p = dict.get_int("P").unwrap_or(0);

        let password = password.unwrap_or("");
        let key = if r >= 5 {
            let mut pw = password.as_bytes().to_vec();
            pw.truncate(127);
            authenticate_aes256(r, &pw, &o, &u, &oe, &ue).ok_or(PdfError::InvalidPassword)?
        } else {
            let n = if r == 2 {
                5
            } else {
                (length_bits / 8).clamp(5, 16)
            };
            let padded = pad_password(password.as_bytes());
            let mut key = compute_file_key(&padded, &o, p, &id0, r, n, owner_encrypted);
            if !validate_user_key(&key, r, &u, &id0) {
                // Try the owner password path.
                let owner_key = compute_owner_key(password.as_bytes(), r, n);
                let user_padded = recover_user_password(&owner_key, &o, r);
                key = compute_file_key(&user_padded, &o, p, &id0, r, n, owner_encrypted);
                if !validate_user_key(&key, r, &u, &id0) {
                    return Err(PdfError::InvalidPassword);
                }
            }
            key
        };

        let (str_method, stm_method) = if v >= 4 {
            (
                resolve_method(document, &dict, "StrF", v)?,
                resolve_method(document, &dict, "StmF", v)?,
            )
        } else {
            (Method::Rc4, Method::Rc4)
        };
        Ok(Self {
            key,
            str_method,
            stm_method,
        })
    }

    /// Decrypts a string belonging to an indirect object.
    pub(crate) fn decrypt_string(
        &self,
        object_number: u32,
        generation: u16,
        data: &[u8],
    ) -> Vec<u8> {
        self.decrypt_data(self.str_method, object_number, generation, data)
    }

    /// Decrypts stream data belonging to an indirect object.
    pub(crate) fn decrypt_stream(
        &self,
        object_number: u32,
        generation: u16,
        data: &[u8],
    ) -> Vec<u8> {
        self.decrypt_data(self.stm_method, object_number, generation, data)
    }

    fn decrypt_data(
        &self,
        method: Method,
        object_number: u32,
        generation: u16,
        data: &[u8],
    ) -> Vec<u8> {
        match method {
            Method::Identity => data.to_vec(),
            Method::Rc4 => {
                let key = self.object_key(method, object_number, generation);
                rc4(&key, data)
            }
            Method::Aes128 => {
                let key = self.object_key(method, object_number, generation);
                aes_decrypt(&key, data).unwrap_or_default()
            }
            Method::Aes256 => aes_decrypt(&self.key, data).unwrap_or_default(),
        }
    }

    /// Encrypts a string belonging to an indirect object (for re-saving).
    pub(crate) fn encrypt_string(
        &self,
        object_number: u32,
        generation: u16,
        data: &[u8],
    ) -> Vec<u8> {
        self.encrypt_data(self.str_method, object_number, generation, data)
    }

    /// Encrypts stream data belonging to an indirect object (for re-saving).
    pub(crate) fn encrypt_stream(
        &self,
        object_number: u32,
        generation: u16,
        data: &[u8],
    ) -> Vec<u8> {
        self.encrypt_data(self.stm_method, object_number, generation, data)
    }

    fn encrypt_data(
        &self,
        method: Method,
        object_number: u32,
        generation: u16,
        data: &[u8],
    ) -> Vec<u8> {
        match method {
            Method::Identity => data.to_vec(),
            Method::Rc4 => {
                let key = self.object_key(method, object_number, generation);
                rc4(&key, data)
            }
            Method::Aes128 => {
                let key = self.object_key(method, object_number, generation);
                let iv = derive_iv(&key, object_number, generation, data);
                aes_encrypt_with_iv(&key, &iv, data).unwrap_or_default()
            }
            Method::Aes256 => {
                let iv = derive_iv(&self.key, object_number, generation, data);
                aes_encrypt_with_iv(&self.key, &iv, data).unwrap_or_default()
            }
        }
    }

    fn object_key(&self, method: Method, object_number: u32, generation: u16) -> Vec<u8> {
        let mut input = self.key.clone();
        input.extend_from_slice(&object_number.to_le_bytes()[..3]);
        input.extend_from_slice(&generation.to_le_bytes());
        if method == Method::Aes128 {
            input.extend_from_slice(b"sAlT");
        }
        let digest = md5_bytes(&input);
        let length = (self.key.len() + 5).min(16);
        digest[..length].to_vec()
    }
}

/// Deterministic IV derivation (self-developed; md5 over key + object id + length).
fn derive_iv(key: &[u8], object_number: u32, generation: u16, data: &[u8]) -> [u8; 16] {
    let mut input = key.to_vec();
    input.extend_from_slice(&object_number.to_le_bytes());
    input.extend_from_slice(&generation.to_le_bytes());
    input.extend_from_slice(&(data.len() as u32).to_le_bytes());
    md5_bytes(&input)
}

/// PKCS#7-padded CBC encryption with a prefixed 16-byte IV.
fn aes_encrypt_with_iv(key: &[u8], iv: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    if iv.len() != 16 {
        return None;
    }
    let pad = 16 - (data.len() % 16);
    let mut buffer = Vec::with_capacity(data.len() + pad);
    buffer.extend_from_slice(data);
    buffer.extend(std::iter::repeat_n(pad as u8, pad));
    let length = buffer.len();
    match key.len() {
        16 => {
            let cipher = Aes128Enc::new_from_slices(key, iv).ok()?;
            cipher
                .encrypt_padded_mut::<NoPadding>(&mut buffer, length)
                .ok()?;
        }
        32 => {
            let cipher = Aes256Enc::new_from_slices(key, iv).ok()?;
            cipher
                .encrypt_padded_mut::<NoPadding>(&mut buffer, length)
                .ok()?;
        }
        _ => return None,
    }
    let mut out = Vec::with_capacity(16 + buffer.len());
    out.extend_from_slice(iv);
    out.extend_from_slice(&buffer);
    Some(out)
}

/// Encrypts strings and streams of an object in place (inverse of `decrypt_object`).
pub(crate) fn encrypt_object(
    encryption: &Encryption,
    object_number: u32,
    generation: u16,
    object: &mut Object,
) {
    encrypt_value(encryption, object_number, generation, object);
}

fn encrypt_value(
    encryption: &Encryption,
    object_number: u32,
    generation: u16,
    object: &mut Object,
) {
    match object {
        Object::String(bytes) => {
            *bytes = encryption.encrypt_string(object_number, generation, bytes);
        }
        Object::Array(items) => {
            for item in items {
                encrypt_value(encryption, object_number, generation, item);
            }
        }
        Object::Dict(dict) => encrypt_dict(encryption, object_number, generation, dict),
        Object::Stream(stream) => {
            encrypt_dict(encryption, object_number, generation, &mut stream.dict);
            stream.data = encryption.encrypt_stream(object_number, generation, &stream.data);
        }
        _ => {}
    }
}

fn encrypt_dict(encryption: &Encryption, object_number: u32, generation: u16, dict: &mut Dict) {
    let keys: Vec<String> = dict.entries().iter().map(|(key, _)| key.clone()).collect();
    for key in keys {
        if let Some(mut value) = dict.get(&key).cloned() {
            encrypt_value(encryption, object_number, generation, &mut value);
            dict.insert(key, value);
        }
    }
}

/// Decrypts strings and stream bytes in place using the owning object number.
pub(crate) fn decrypt_object(
    encryption: &Encryption,
    object_number: u32,
    generation: u16,
    object: &mut Object,
) {
    decrypt_value(encryption, object_number, generation, object);
}

fn decrypt_value(
    encryption: &Encryption,
    object_number: u32,
    generation: u16,
    object: &mut Object,
) {
    match object {
        Object::String(bytes) => {
            *bytes = encryption.decrypt_string(object_number, generation, bytes);
        }
        Object::Array(items) => {
            for item in items {
                decrypt_value(encryption, object_number, generation, item);
            }
        }
        Object::Dict(dict) => decrypt_dict(encryption, object_number, generation, dict),
        Object::Stream(stream) => {
            decrypt_dict(encryption, object_number, generation, &mut stream.dict);
            stream.data = encryption.decrypt_stream(object_number, generation, &stream.data);
        }
        _ => {}
    }
}

fn decrypt_dict(encryption: &Encryption, object_number: u32, generation: u16, dict: &mut Dict) {
    let keys: Vec<String> = dict.entries().iter().map(|(key, _)| key.clone()).collect();
    for key in keys {
        if let Some(mut value) = dict.get(&key).cloned() {
            decrypt_value(encryption, object_number, generation, &mut value);
            dict.insert(key, value);
        }
    }
}

fn string_value(document: &Document, dict: &Dict, key: &str) -> Result<Vec<u8>, PdfError> {
    match dict.get(key).map(|value| document.resolve(value)) {
        Some(Object::String(bytes)) => Ok(bytes),
        _ => Err(PdfError::Encrypted),
    }
}

fn resolve_method(
    document: &Document,
    encrypt: &Dict,
    key: &str,
    v: u32,
) -> Result<Method, PdfError> {
    let name = encrypt.get_name(key).unwrap_or("Identity");
    if name == "Identity" {
        return Ok(Method::Identity);
    }
    if v >= 5 {
        return Ok(Method::Aes256);
    }
    let Some(Object::Dict(cf)) = encrypt.get("CF").map(|value| document.resolve(value)) else {
        return Ok(Method::Rc4);
    };
    let Some(Object::Dict(filter)) = cf.get(name).map(|value| document.resolve(value)) else {
        return Ok(Method::Rc4);
    };
    let cfm = filter.get_name("CFM").unwrap_or("V2");
    Ok(match cfm {
        "V2" => Method::Rc4,
        "AESV2" => Method::Aes128,
        "AESV3" => Method::Aes256,
        "None" => Method::Identity,
        _ => Method::Rc4,
    })
}

fn pad_password(password: &[u8]) -> [u8; 32] {
    let mut padded = [0u8; 32];
    let take = password.len().min(32);
    padded[..take].copy_from_slice(&password[..take]);
    padded[take..].copy_from_slice(&PADDING[..32 - take]);
    padded
}

fn compute_file_key(
    padded_password: &[u8; 32],
    o: &[u8],
    p: i64,
    id0: &[u8],
    r: u32,
    n: usize,
    encrypt_metadata: bool,
) -> Vec<u8> {
    let mut input = Vec::with_capacity(96);
    input.extend_from_slice(padded_password);
    input.extend_from_slice(o);
    let p32 = (p as i32).to_le_bytes();
    input.extend_from_slice(&p32);
    input.extend_from_slice(id0);
    if r >= 4 && !encrypt_metadata {
        input.extend_from_slice(&[0xff, 0xff, 0xff, 0xff]);
    }
    let mut digest = md5_bytes(&input);
    if r >= 3 {
        for _ in 0..50 {
            digest = md5_bytes(&digest[..n]);
        }
    }
    digest[..n].to_vec()
}

fn compute_owner_key(owner_password: &[u8], r: u32, n: usize) -> Vec<u8> {
    let padded = pad_password(owner_password);
    let mut digest = md5_bytes(&padded);
    if r >= 3 {
        for _ in 0..50 {
            digest = md5_bytes(&digest);
        }
    }
    digest[..n].to_vec()
}

fn recover_user_password(owner_key: &[u8], o: &[u8], r: u32) -> [u8; 32] {
    let mut data = o.to_vec();
    if r == 2 {
        data = rc4(owner_key, &data);
    } else {
        for index in (0..20u8).rev() {
            let key: Vec<u8> = owner_key.iter().map(|byte| byte ^ index).collect();
            data = rc4(&key, &data);
        }
    }
    let mut padded = [0u8; 32];
    let take = data.len().min(32);
    padded[..take].copy_from_slice(&data[..take]);
    padded
}

fn validate_user_key(key: &[u8], r: u32, u: &[u8], id0: &[u8]) -> bool {
    if r == 2 {
        let computed = rc4(key, &PADDING);
        computed.as_slice() == u
    } else {
        let mut input = Vec::with_capacity(48);
        input.extend_from_slice(&PADDING);
        input.extend_from_slice(id0);
        let mut value = md5_bytes(&input).to_vec();
        value = rc4(key, &value);
        for index in 1..=19u8 {
            let round_key: Vec<u8> = key.iter().map(|byte| byte ^ index).collect();
            value = rc4(&round_key, &value);
        }
        value.as_slice() == &u[..value.len().min(u.len())] && u.len() >= value.len()
    }
}

fn authenticate_aes256(
    r: u32,
    password: &[u8],
    o: &[u8],
    u: &[u8],
    oe: &[u8],
    ue: &[u8],
) -> Option<Vec<u8>> {
    if u.len() < 48 || o.len() < 48 {
        return None;
    }
    let check = |password: &[u8], entry: &[u8], salt_offset: usize, extra: &[u8]| {
        let salt = &entry[salt_offset..salt_offset + 8];
        if r >= 6 {
            hash_r6(password, salt, extra)
        } else {
            let mut hasher = Sha256::new();
            hasher.update(password);
            hasher.update(salt);
            hasher.update(extra);
            hasher.finalize().to_vec()
        }
    };
    // User password.
    let user_extra: &[u8] = &[];
    let candidate = check(password, u, 32, user_extra);
    if candidate.as_slice() == &u[..32] {
        let key_hash = check(password, u, 40, user_extra);
        let file_key = aes256_decrypt(&key_hash[..32], ue)?;
        if file_key.len() == 32 {
            return Some(file_key);
        }
    }
    // Owner password.
    let owner_candidate = check(password, o, 32, &u[..48]);
    if owner_candidate.as_slice() == &o[..32] {
        let key_hash = check(password, o, 40, &u[..48]);
        let file_key = aes256_decrypt(&key_hash[..32], oe)?;
        if file_key.len() == 32 {
            return Some(file_key);
        }
    }
    None
}

fn hash_r6(password: &[u8], salt: &[u8], extra: &[u8]) -> Vec<u8> {
    let mut input = Vec::with_capacity(password.len() + salt.len() + extra.len());
    input.extend_from_slice(password);
    input.extend_from_slice(salt);
    input.extend_from_slice(extra);
    let mut key = Sha256::digest(&input).to_vec();
    let mut encrypted = Vec::new();
    let mut round = 0u32;
    loop {
        if round >= 64 {
            let last = *encrypted.last().unwrap_or(&0) as u32;
            if last <= round - 32 {
                break;
            }
        }
        let mut unit = Vec::with_capacity(password.len() + key.len() + extra.len());
        unit.extend_from_slice(password);
        unit.extend_from_slice(&key);
        unit.extend_from_slice(extra);
        let mut block = Vec::with_capacity(unit.len() * 64);
        for _ in 0..64 {
            block.extend_from_slice(&unit);
        }
        let Some(next) = aes128_encrypt_no_pad(&key[..16], &key[16..32], &block) else {
            break;
        };
        encrypted = next;
        let sum: u32 = encrypted.iter().take(16).map(|byte| u32::from(*byte)).sum();
        key = match sum % 3 {
            0 => Sha256::digest(&encrypted).to_vec(),
            1 => Sha384::digest(&encrypted).to_vec(),
            _ => Sha512::digest(&encrypted).to_vec(),
        };
        round += 1;
    }
    key.truncate(32);
    key
}

fn md5_bytes(data: &[u8]) -> [u8; 16] {
    md5::compute(data).0
}

fn rc4(key: &[u8], data: &[u8]) -> Vec<u8> {
    if key.is_empty() {
        return data.to_vec();
    }
    let mut state = [0u8; 256];
    for (index, slot) in state.iter_mut().enumerate() {
        *slot = index as u8;
    }
    let mut j = 0usize;
    for i in 0..256usize {
        j = (j + usize::from(state[i]) + usize::from(key[i % key.len()])) & 0xff;
        state.swap(i, j);
    }
    let mut i = 0usize;
    let mut j = 0usize;
    let mut out = Vec::with_capacity(data.len());
    for &byte in data {
        i = (i + 1) & 0xff;
        j = (j + usize::from(state[i])) & 0xff;
        state.swap(i, j);
        let k = state[(usize::from(state[i]) + usize::from(state[j])) & 0xff];
        out.push(byte ^ k);
    }
    out
}

fn aes_decrypt(key: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 16 || (data.len() - 16) % 16 != 0 {
        return None;
    }
    let iv = &data[..16];
    let body = &data[16..];
    let mut buffer = body.to_vec();
    let plain = match key.len() {
        16 => Aes128Dec::new_from_slices(key, iv)
            .ok()
            .and_then(|cipher| {
                cipher
                    .decrypt_padded_mut::<NoPadding>(&mut buffer)
                    .ok()
                    .map(|slice| slice.to_vec())
            })?,
        32 => Aes256Dec::new_from_slices(key, iv)
            .ok()
            .and_then(|cipher| {
                cipher
                    .decrypt_padded_mut::<NoPadding>(&mut buffer)
                    .ok()
                    .map(|slice| slice.to_vec())
            })?,
        _ => return None,
    };
    Some(unpad_pkcs7(plain))
}

fn aes256_decrypt(key: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    if key.len() != 32 {
        return None;
    }
    let nil_iv = [0u8; 16];
    let mut buffer = data.to_vec();
    if buffer.len() % 16 != 0 {
        return None;
    }
    let cipher = Aes256Dec::new_from_slices(key, &nil_iv).ok()?;
    let plain = cipher.decrypt_padded_mut::<NoPadding>(&mut buffer).ok()?;
    Some(plain.to_vec())
}

fn aes128_encrypt_no_pad(key: &[u8], iv: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    if key.len() != 16 || iv.len() != 16 || data.len() % 16 != 0 {
        return None;
    }
    let cipher = Aes128Enc::new_from_slices(key, iv).ok()?;
    let mut buffer = data.to_vec();
    let message_len = buffer.len();
    cipher
        .encrypt_padded_mut::<NoPadding>(&mut buffer, message_len)
        .ok()?;
    Some(buffer)
}

fn unpad_pkcs7(mut data: Vec<u8>) -> Vec<u8> {
    let Some(&last) = data.last() else {
        return data;
    };
    let pad = usize::from(last);
    if pad == 0 || pad > 16 || pad > data.len() {
        return data;
    }
    if data[data.len() - pad..].iter().all(|byte| *byte == last) {
        data.truncate(data.len() - pad);
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rc4_matches_reference_vector() {
        let output = rc4(b"Key", b"Plaintext");
        assert_eq!(
            output,
            [0xBB, 0xF3, 0x16, 0xE8, 0xD9, 0x40, 0xAF, 0x0A, 0xD3]
        );
    }

    #[test]
    fn aes128_roundtrip_with_iv_and_padding() {
        let key = [0x11u8; 16];
        let iv = [0x22u8; 16];
        let mut plain = b"hello world".to_vec();
        let pad = 16 - plain.len() % 16;
        plain.extend(std::iter::repeat_n(pad as u8, pad));
        let encrypted = aes128_encrypt_no_pad(&key, &iv, &plain).expect("encrypt");
        let mut data = iv.to_vec();
        data.extend_from_slice(&encrypted);
        let decrypted = aes_decrypt(&key, &data).expect("decrypt");
        assert_eq!(decrypted, b"hello world");
    }
}
