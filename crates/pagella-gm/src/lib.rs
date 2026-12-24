//! Self-developed Chinese commercial cryptography primitives.
//!
//! Implements the standardised SM3 cryptographic hash (GB/T 32905-2016), the
//! SM4 block cipher (GB/T 32907-2016), SM2 public-key algorithms
//! (GB/T 32918.1-4) and GM CMS detached signatures from scratch in pure Rust,
//! with no third-party crypto dependencies.

#![forbid(unsafe_code)]

pub mod cms;
pub mod sm2;
pub mod sm3;
pub mod sm4;

pub use cms::{
    GmCmsError, build_detached_cms, issuer_and_serial, public_key_from_certificate,
    self_signed_certificate, verify_detached_cms,
};
pub use sm2::{
    DEFAULT_ID, KeyPair, Point, Signature, Sm2Error, compute_za, decrypt, encrypt, kdf,
    message_digest, sign, sign_with_k, verify,
};
pub use sm3::{Sm3, sm3};
pub use sm4::{
    Sm4, sm4_cbc_decrypt, sm4_cbc_encrypt, sm4_ctr, sm4_decrypt_block, sm4_encrypt_block,
};
