//! SM2 public-key cryptography (GB/T 32918.1-4): curve arithmetic, signing,
//! signature verification, key exchange-free encryption/decryption and KDF.
//!
//! The implementation is self-contained: 256-bit modular arithmetic uses
//! Montgomery multiplication, and elliptic-curve point operations use
//! Jacobian coordinates with mixed additions.

use crate::sm3::Sm3;

// Recommended curve parameters over F_p (GB/T 32918.5).
const P: [u64; 4] = [
    0xFFFF_FFFF_FFFF_FFFF,
    0xFFFF_FFFF_0000_0000,
    0xFFFF_FFFF_FFFF_FFFF,
    0xFFFF_FFFE_FFFF_FFFF,
];
const A: [u64; 4] = [
    0xFFFF_FFFF_FFFF_FFFC,
    0xFFFF_FFFF_0000_0000,
    0xFFFF_FFFF_FFFF_FFFF,
    0xFFFF_FFFE_FFFF_FFFF,
];
const B: [u64; 4] = [
    0xDDBC_BD41_4D94_0E93,
    0xF397_89F5_15AB_8F92,
    0x4D5A_9E4B_CF65_09A7,
    0x28E9_FA9E_9D9F_5E34,
];
const N: [u64; 4] = [
    0x53BB_F409_39D5_4123,
    0x7203_DF6B_21C6_052B,
    0xFFFF_FFFF_FFFF_FFFF,
    0xFFFF_FFFE_FFFF_FFFF,
];
const GX: [u64; 4] = [
    0x715A_4589_334C_74C7,
    0x8FE3_0BBF_F266_0BE1,
    0x5F99_0446_6A39_C994,
    0x32C4_AE2C_1F19_8119,
];
const GY: [u64; 4] = [
    0x02DF_32E5_2139_F0A0,
    0xD0A9_877C_C62A_4740,
    0x59BD_CEE3_6B69_2153,
    0xBC37_36A2_F4F6_779C,
];

const ZERO: [u64; 4] = [0, 0, 0, 0];
const ONE: [u64; 4] = [1, 0, 0, 0];
/// Default user identifier used by SM2 signatures when none is supplied.
pub const DEFAULT_ID: &[u8] = b"1234567812345678";

/// Errors produced by SM2 operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sm2Error {
    /// A scalar or field element was outside the valid range.
    InvalidScalar,
    /// A point is not on the SM2 curve or is the point at infinity.
    InvalidPoint,
    /// Signature verification failed.
    VerificationFailed,
    /// Ciphertext is malformed or failed the C3 integrity check.
    InvalidCiphertext,
    /// Randomness generation failed.
    Randomness,
}

impl core::fmt::Display for Sm2Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::InvalidScalar => f.write_str("invalid SM2 scalar"),
            Self::InvalidPoint => f.write_str("invalid SM2 curve point"),
            Self::VerificationFailed => f.write_str("SM2 signature verification failed"),
            Self::InvalidCiphertext => f.write_str("invalid SM2 ciphertext"),
            Self::Randomness => f.write_str("SM2 randomness source failed"),
        }
    }
}

impl std::error::Error for Sm2Error {}

/// Compressed or uncompressed affine curve point encoded as 64 bytes
/// (`x || y`, big-endian each).
pub type PointBytes = [u8; 64];

/// An SM2 affine point (x, y); `None` represents infinity at the API level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Point {
    x: [u64; 4],
    y: [u64; 4],
}

impl Point {
    /// Returns the standard generator `G`.
    #[must_use]
    pub fn generator() -> Self {
        Self { x: GX, y: GY }
    }

    /// Decodes a 64-byte big-endian `x || y` point and validates it.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Sm2Error> {
        let bytes: &[u8; 64] = bytes.try_into().map_err(|_| Sm2Error::InvalidPoint)?;
        let x = limbs_from_be(&bytes[..32]);
        let y = limbs_from_be(&bytes[32..]);
        let point = Self { x, y };
        if !point.is_on_curve() {
            return Err(Sm2Error::InvalidPoint);
        }
        Ok(point)
    }

    /// Encodes the point as big-endian `x || y` (64 bytes).
    #[must_use]
    pub fn to_bytes(self) -> PointBytes {
        let mut out = [0u8; 64];
        out[..32].copy_from_slice(&limbs_to_be(self.x));
        out[32..].copy_from_slice(&limbs_to_be(self.y));
        out
    }

    /// Checks whether the point lies on `y^2 = x^3 + ax + b (mod p)`.
    #[must_use]
    pub fn is_on_curve(self) -> bool {
        let lhs = fp_mul(self.y, self.y);
        let x2 = fp_mul(self.x, self.x);
        let x3 = fp_mul(x2, self.x);
        let ax = fp_mul(A, self.x);
        let rhs = fp_add(fp_add(x3, ax), B);
        lhs == rhs
    }
}

/// An SM2 key pair.
#[derive(Debug, Clone)]
pub struct KeyPair {
    /// Secret scalar in `[1, n-2]`.
    pub secret: [u8; 32],
    /// Public point `[d]G`.
    pub public: Point,
}

impl KeyPair {
    /// Generates a key pair from the operating system randomness.
    pub fn generate() -> Result<Self, Sm2Error> {
        loop {
            let mut buf = [0u8; 32];
            getrandom::getrandom(&mut buf).map_err(|_| Sm2Error::Randomness)?;
            if let Ok(pair) = Self::from_secret(&buf) {
                return Ok(pair);
            }
        }
    }

    /// Builds a key pair from a 32-byte big-endian secret scalar.
    pub fn from_secret(secret: &[u8; 32]) -> Result<Self, Sm2Error> {
        let d = limbs_from_be(secret);
        if scalar_valid(&d) {
            let point = scalar_mult(Point::generator(), d)?;
            Ok(Self {
                secret: *secret,
                public: point,
            })
        } else {
            Err(Sm2Error::InvalidScalar)
        }
    }
}

/// A 64-byte SM2 signature (`r || s`, big-endian).
pub type Signature = [u8; 64];

/// Computes `ZA = SM3(ENTLA || ID || a || b || Gx || Gy || xA || yA)`.
#[must_use]
pub fn compute_za(public: Point, id: &[u8]) -> [u8; 32] {
    let entl = (id.len() as u16) * 8;
    let mut hasher = Sm3::new();
    hasher.update(&entl.to_be_bytes());
    hasher.update(id);
    for scalar in [A, B, GX, GY, public.x, public.y] {
        hasher.update(&limbs_to_be(scalar));
    }
    hasher.finalize()
}

/// Hashes the message with the signer's `ZA`: `e = SM3(ZA || M)`.
#[must_use]
pub fn message_digest(public: Point, id: &[u8], message: &[u8]) -> [u8; 32] {
    let za = compute_za(public, id);
    let mut hasher = Sm3::new();
    hasher.update(&za);
    hasher.update(message);
    hasher.finalize()
}

/// Signs `message` with deterministic nonce `k` (for tests/vectors).
pub fn sign_with_k(
    key: &KeyPair,
    message: &[u8],
    id: &[u8],
    k: [u8; 32],
) -> Result<Signature, Sm2Error> {
    let d = limbs_from_be(&key.secret);
    let k = limbs_from_be(&k);
    if !scalar_valid(&k) || !scalar_valid(&d) {
        return Err(Sm2Error::InvalidScalar);
    }
    let e = limbs_from_be(&message_digest(key.public, id, message));
    let kg = scalar_mult(Point::generator(), k)?;
    let r = scalar_add_mod(e, kg.x, &N);
    if is_zero(&r) || scalar_add_mod(r, k, &N) == ZERO {
        return Err(Sm2Error::InvalidScalar);
    }
    let r_d = scalar_mul(r, d, &N);
    let k_minus_rd = scalar_sub_mod(k, r_d, &N);
    let one_plus_d = scalar_add_mod(ONE, d, &N);
    let inv = scalar_inv(one_plus_d, &N)?;
    let s = scalar_mul(inv, k_minus_rd, &N);
    if is_zero(&s) {
        return Err(Sm2Error::InvalidScalar);
    }
    let mut out = [0u8; 64];
    out[..32].copy_from_slice(&limbs_to_be(r));
    out[32..].copy_from_slice(&limbs_to_be(s));
    Ok(out)
}

/// Signs `message` using OS randomness for the nonce.
pub fn sign(key: &KeyPair, message: &[u8], id: &[u8]) -> Result<Signature, Sm2Error> {
    loop {
        let mut k = [0u8; 32];
        getrandom::getrandom(&mut k).map_err(|_| Sm2Error::Randomness)?;
        if let Ok(signature) = sign_with_k(key, message, id, k) {
            return Ok(signature);
        }
    }
}

/// Verifies an SM2 signature over `message` with optional user ID
/// (pass `DEFAULT_ID` when the signer used the default ID).
pub fn verify(public: Point, message: &[u8], id: &[u8], signature: &[u8]) -> Result<(), Sm2Error> {
    let signature: &[u8; 64] = signature
        .try_into()
        .map_err(|_| Sm2Error::VerificationFailed)?;
    let r = limbs_from_be(&signature[..32]);
    let s = limbs_from_be(&signature[32..]);
    if !scalar_valid(&r) || !scalar_valid(&s) || !public.is_on_curve() {
        return Err(Sm2Error::VerificationFailed);
    }
    let e = limbs_from_be(&message_digest(public, id, message));
    let t = scalar_add_mod(r, s, &N);
    if is_zero(&t) {
        return Err(Sm2Error::VerificationFailed);
    }
    let p1 = scalar_mult(Point::generator(), s)?;
    let p2 = scalar_mult(public, t)?;
    let sum = point_add_affine(p1, p2).ok_or(Sm2Error::VerificationFailed)?;
    let rr = scalar_add_mod(e, sum.x, &N);
    if rr == r {
        Ok(())
    } else {
        Err(Sm2Error::VerificationFailed)
    }
}

/// SM2 key derivation function (GB/T 32918.4 §5.4.3).
#[must_use]
pub fn kdf(input: &[u8], length: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(length);
    let mut counter: u32 = 1;
    while out.len() < length {
        let mut hasher = Sm3::new();
        hasher.update(input);
        hasher.update(&counter.to_be_bytes());
        out.extend_from_slice(&hasher.finalize());
        counter = counter.wrapping_add(1);
    }
    out.truncate(length);
    out
}

/// Encrypts `message` to `public` with deterministic nonce `k` and returns
/// `C1 || C3 || C2` (C1 is the 64-byte uncompressed point `x || y`).
pub fn encrypt_with_k(public: Point, message: &[u8], k: [u8; 32]) -> Result<Vec<u8>, Sm2Error> {
    let k_limbs = limbs_from_be(&k);
    if !scalar_valid(&k_limbs) || !public.is_on_curve() {
        return Err(Sm2Error::InvalidScalar);
    }
    let c1 = scalar_mult(Point::generator(), k_limbs)?;
    let s = scalar_mult(public, k_limbs)?;
    let mut x2y2 = [0u8; 64];
    x2y2[..32].copy_from_slice(&limbs_to_be(s.x));
    x2y2[32..].copy_from_slice(&limbs_to_be(s.y));
    let t = kdf(&x2y2, message.len());
    if t.iter().all(|byte| *byte == 0) {
        return Err(Sm2Error::InvalidScalar);
    }
    let c2: Vec<u8> = message.iter().zip(t.iter()).map(|(m, t)| m ^ t).collect();
    let mut hasher = Sm3::new();
    hasher.update(&x2y2);
    hasher.update(message);
    let c3 = hasher.finalize();
    let mut out = Vec::with_capacity(64 + 32 + c2.len());
    out.extend_from_slice(&c1.to_bytes());
    out.extend_from_slice(&c3);
    out.extend_from_slice(&c2);
    Ok(out)
}

/// Encrypts `message` to `public` using OS randomness.
pub fn encrypt(public: Point, message: &[u8]) -> Result<Vec<u8>, Sm2Error> {
    loop {
        let mut k = [0u8; 32];
        getrandom::getrandom(&mut k).map_err(|_| Sm2Error::Randomness)?;
        if let Ok(out) = encrypt_with_k(public, message, k) {
            return Ok(out);
        }
    }
}

/// Decrypts `C1 || C3 || C2` with the secret scalar.
pub fn decrypt(key: &KeyPair, ciphertext: &[u8]) -> Result<Vec<u8>, Sm2Error> {
    if ciphertext.len() < 64 + 32 {
        return Err(Sm2Error::InvalidCiphertext);
    }
    let c1 = Point::from_bytes(&ciphertext[..64]).map_err(|_| Sm2Error::InvalidCiphertext)?;
    let c3 = &ciphertext[64..96];
    let c2 = &ciphertext[96..];
    let d = limbs_from_be(&key.secret);
    let s = scalar_mult(c1, d)?;
    let mut x2y2 = [0u8; 64];
    x2y2[..32].copy_from_slice(&limbs_to_be(s.x));
    x2y2[32..].copy_from_slice(&limbs_to_be(s.y));
    let t = kdf(&x2y2, c2.len());
    if t.iter().all(|byte| *byte == 0) {
        return Err(Sm2Error::InvalidCiphertext);
    }
    let message: Vec<u8> = c2.iter().zip(t.iter()).map(|(c, t)| c ^ t).collect();
    let mut hasher = Sm3::new();
    hasher.update(&x2y2);
    hasher.update(&message);
    if hasher.finalize().as_slice() != c3 {
        return Err(Sm2Error::InvalidCiphertext);
    }
    Ok(message)
}

// ---------------------------------------------------------------------------
// 256-bit arithmetic
// ---------------------------------------------------------------------------

fn limbs_from_be(bytes: &[u8]) -> [u64; 4] {
    let mut out = [0u64; 4];
    for (index, chunk) in bytes.chunks_exact(8).enumerate() {
        let mut word = [0u8; 8];
        word.copy_from_slice(chunk);
        out[3 - index] = u64::from_be_bytes(word);
    }
    out
}

fn limbs_to_be(limbs: [u64; 4]) -> [u8; 32] {
    let mut out = [0u8; 32];
    for index in 0..4 {
        out[index * 8..(index + 1) * 8].copy_from_slice(&limbs[3 - index].to_be_bytes());
    }
    out
}

fn is_zero(a: &[u64; 4]) -> bool {
    a.iter().all(|limb| *limb == 0)
}

fn cmp(a: &[u64; 4], b: &[u64; 4]) -> core::cmp::Ordering {
    for index in (0..4).rev() {
        match a[index].cmp(&b[index]) {
            core::cmp::Ordering::Equal => {}
            other => return other,
        }
    }
    core::cmp::Ordering::Equal
}

fn add_raw(a: &[u64; 4], b: &[u64; 4]) -> ([u64; 4], u64) {
    let mut out = [0u64; 4];
    let mut carry: u128 = 0;
    for index in 0..4 {
        let sum = a[index] as u128 + b[index] as u128 + carry;
        out[index] = sum as u64;
        carry = sum >> 64;
    }
    (out, carry as u64)
}

fn sub_raw(a: &[u64; 4], b: &[u64; 4]) -> ([u64; 4], u64) {
    let mut out = [0u64; 4];
    let mut borrow: u128 = 0;
    for index in 0..4 {
        let lhs = a[index] as u128;
        let rhs = b[index] as u128 + borrow;
        if lhs >= rhs {
            out[index] = (lhs - rhs) as u64;
            borrow = 0;
        } else {
            out[index] = (lhs + (1u128 << 64) - rhs) as u64;
            borrow = 1;
        }
    }
    (out, borrow as u64)
}

fn add_mod(a: [u64; 4], b: [u64; 4], modulus: &[u64; 4]) -> [u64; 4] {
    let (sum, carry) = add_raw(&a, &b);
    if carry != 0 || cmp(&sum, modulus) != core::cmp::Ordering::Less {
        sub_raw(&sum, modulus).0
    } else {
        sum
    }
}

fn sub_mod(a: [u64; 4], b: [u64; 4], modulus: &[u64; 4]) -> [u64; 4] {
    let (diff, borrow) = sub_raw(&a, &b);
    if borrow != 0 {
        add_raw(&diff, modulus).0
    } else {
        diff
    }
}

fn montgomery_n0(modulus: &[u64; 4]) -> u64 {
    let m0 = modulus[0];
    let mut x = 1u64;
    for _ in 0..6 {
        x = x.wrapping_mul(2u64.wrapping_sub(m0.wrapping_mul(x)));
    }
    x.wrapping_neg()
}

fn mont_mul(a: &[u64; 4], b: &[u64; 4], modulus: &[u64; 4], n0: u64) -> [u64; 4] {
    let mut t = [0u64; 6];
    for &a_i in a {
        let mut carry: u128 = 0;
        for (index, &b_j) in b.iter().enumerate() {
            let value = t[index] as u128 + (a_i as u128) * (b_j as u128) + carry;
            t[index] = value as u64;
            carry = value >> 64;
        }
        let value = t[4] as u128 + carry;
        t[4] = value as u64;
        t[5] = (value >> 64) as u64;

        let u = t[0].wrapping_mul(n0);
        let mut carry2: u128 = 0;
        for (index, &m_j) in modulus.iter().enumerate() {
            let value = t[index] as u128 + (u as u128) * (m_j as u128) + carry2;
            t[index] = value as u64;
            carry2 = value >> 64;
        }
        let value = t[4] as u128 + carry2;
        t[4] = value as u64;
        t[5] = t[5].wrapping_add((value >> 64) as u64);
        t[0] = t[1];
        t[1] = t[2];
        t[2] = t[3];
        t[3] = t[4];
        t[4] = t[5];
        t[5] = 0;
    }
    let result = [t[0], t[1], t[2], t[3]];
    if t[4] != 0 || cmp(&result, modulus) != core::cmp::Ordering::Less {
        let mut extended = [t[0], t[1], t[2], t[3], t[4]];
        let mut borrow: u128 = 0;
        for index in 0..4 {
            let lhs = extended[index] as u128;
            let rhs = modulus[index] as u128 + borrow;
            if lhs >= rhs {
                extended[index] = (lhs - rhs) as u64;
                borrow = 0;
            } else {
                extended[index] = (lhs + (1u128 << 64) - rhs) as u64;
                borrow = 1;
            }
        }
        extended[4] -= borrow as u64;
        [extended[0], extended[1], extended[2], extended[3]]
    } else {
        result
    }
}

fn pow_mod(base: [u64; 4], exponent: [u64; 4], modulus: &[u64; 4]) -> [u64; 4] {
    let n0 = montgomery_n0(modulus);
    let mut r = ONE;
    for _ in 0..256 {
        r = add_mod(r, r, modulus);
    }
    let r2 = {
        let mut value = r;
        for _ in 0..256 {
            value = add_mod(value, value, modulus);
        }
        value
    };
    let to_mont = |value: [u64; 4]| mont_mul(&value, &r2, modulus, n0);
    let from_mont = |value: [u64; 4]| mont_mul(&value, &ONE, modulus, n0);
    let mut result = to_mont(ONE);
    let mut base_mont = to_mont(base);
    for limb in exponent.iter().rev() {
        for bit in (0..64).rev() {
            result = mont_mul(&result, &result, modulus, n0);
            if (limb >> bit) & 1 == 1 {
                result = mont_mul(&result, &base_mont, modulus, n0);
            }
        }
    }
    let _ = &mut base_mont;
    from_mont(result)
}

fn fp_add(a: [u64; 4], b: [u64; 4]) -> [u64; 4] {
    add_mod(a, b, &P)
}

fn fp_sub(a: [u64; 4], b: [u64; 4]) -> [u64; 4] {
    sub_mod(a, b, &P)
}

fn fp_mul(a: [u64; 4], b: [u64; 4]) -> [u64; 4] {
    let n0 = montgomery_n0(&P);
    let mut r = ONE;
    for _ in 0..256 {
        r = add_mod(r, r, &P);
    }
    let mut r2 = r;
    for _ in 0..256 {
        r2 = add_mod(r2, r2, &P);
    }
    let am = mont_mul(&a, &r2, &P, n0);
    mont_mul(&am, &b, &P, n0)
}

fn fp_inv(a: [u64; 4]) -> [u64; 4] {
    if is_zero(&a) {
        return ZERO;
    }
    let two = [2u64, 0, 0, 0];
    let exponent = fp_sub(P, two);
    pow_mod(a, exponent, &P)
}

fn fp_sqr(a: [u64; 4]) -> [u64; 4] {
    fp_mul(a, a)
}

fn scalar_valid(value: &[u64; 4]) -> bool {
    !is_zero(value) && cmp(value, &N) == core::cmp::Ordering::Less
}

fn scalar_add_mod(a: [u64; 4], b: [u64; 4], modulus: &[u64; 4]) -> [u64; 4] {
    add_mod(a, b, modulus)
}

fn scalar_sub_mod(a: [u64; 4], b: [u64; 4], modulus: &[u64; 4]) -> [u64; 4] {
    sub_mod(a, b, modulus)
}

fn scalar_mul(a: [u64; 4], b: [u64; 4], modulus: &[u64; 4]) -> [u64; 4] {
    let n0 = montgomery_n0(modulus);
    let mut r = ONE;
    for _ in 0..256 {
        r = add_mod(r, r, modulus);
    }
    let mut r2 = r;
    for _ in 0..256 {
        r2 = add_mod(r2, r2, modulus);
    }
    let am = mont_mul(&a, &r2, modulus, n0);
    mont_mul(&am, &b, modulus, n0)
}

fn scalar_inv(a: [u64; 4], modulus: &[u64; 4]) -> Result<[u64; 4], Sm2Error> {
    if is_zero(&a) {
        return Err(Sm2Error::InvalidScalar);
    }
    let two = [2u64, 0, 0, 0];
    let exponent = sub_mod(*modulus, two, modulus);
    Ok(pow_mod(a, exponent, modulus))
}

// ---------------------------------------------------------------------------
// Elliptic curve arithmetic (Jacobian coordinates)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Jacobian {
    x: [u64; 4],
    y: [u64; 4],
    z: [u64; 4],
}

impl Jacobian {
    fn infinity() -> Self {
        Self {
            x: ZERO,
            y: ONE,
            z: ZERO,
        }
    }

    fn from_affine(point: Point) -> Self {
        Self {
            x: point.x,
            y: point.y,
            z: ONE,
        }
    }

    fn is_infinity(&self) -> bool {
        is_zero(&self.z)
    }

    fn double(&self) -> Self {
        if self.is_infinity() {
            return *self;
        }
        let xx = fp_sqr(self.x);
        let yy = fp_sqr(self.y);
        let yyyy = fp_sqr(yy);
        let zz = fp_sqr(self.z);
        let x_plus_yy = fp_add(self.x, yy);
        let s = fp_mul(fp_sub(fp_sub(fp_sqr(x_plus_yy), xx), yyyy), [2u64, 0, 0, 0]);
        let m = fp_add(fp_mul([3u64, 0, 0, 0], xx), fp_mul(A, fp_sqr(zz)));
        let x3 = fp_sub(fp_sqr(m), fp_mul([2u64, 0, 0, 0], s));
        let eight_yyyy = fp_mul([8u64, 0, 0, 0], yyyy);
        let y3 = fp_sub(fp_mul(m, fp_sub(s, x3)), eight_yyyy);
        let z3 = fp_mul(fp_mul([2u64, 0, 0, 0], self.y), self.z);
        Self {
            x: x3,
            y: y3,
            z: z3,
        }
    }

    fn add_mixed(&self, point: Point) -> Self {
        if self.is_infinity() {
            return Self::from_affine(point);
        }
        let z1z1 = fp_sqr(self.z);
        let u2 = fp_mul(point.x, z1z1);
        let s2 = fp_mul(point.y, fp_mul(self.z, z1z1));
        let h = fp_sub(u2, self.x);
        let r = fp_sub(s2, self.y);
        if is_zero(&h) {
            if is_zero(&r) {
                return self.double();
            }
            return Self::infinity();
        }
        let hh = fp_sqr(h);
        let hhh = fp_mul(h, hh);
        let v = fp_mul(self.x, hh);
        let x3 = fp_sub(fp_sub(fp_sqr(r), hhh), fp_mul([2u64, 0, 0, 0], v));
        let y3 = fp_sub(fp_mul(r, fp_sub(v, x3)), fp_mul(self.y, hhh));
        let z3 = fp_mul(self.z, h);
        Self {
            x: x3,
            y: y3,
            z: z3,
        }
    }

    fn to_affine(self) -> Option<Point> {
        if self.is_infinity() {
            return None;
        }
        let z_inv = fp_inv(self.z);
        let z_inv2 = fp_sqr(z_inv);
        let z_inv3 = fp_mul(z_inv2, z_inv);
        Some(Point {
            x: fp_mul(self.x, z_inv2),
            y: fp_mul(self.y, z_inv3),
        })
    }
}

fn scalar_mult(point: Point, scalar: [u64; 4]) -> Result<Point, Sm2Error> {
    let mut result = Jacobian::infinity();
    for limb in scalar.iter().rev() {
        for bit in (0..64).rev() {
            result = result.double();
            if (limb >> bit) & 1 == 1 {
                result = result.add_mixed(point);
            }
        }
    }
    result.to_affine().ok_or(Sm2Error::InvalidPoint)
}

fn point_add_affine(a: Point, b: Point) -> Option<Point> {
    Jacobian::from_affine(a).add_mixed(b).to_affine()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn unhex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&text[index..index + 2], 16).expect("hex"))
            .collect()
    }

    #[test]
    fn curve_constants_and_generator_are_valid() {
        let g = Point::generator();
        assert!(g.is_on_curve());
        // Compare field encoding round trip.
        assert_eq!(Point::from_bytes(&g.to_bytes()).expect("decode"), g);
    }

    #[test]
    fn standard_signature_vector() {
        let secret: [u8; 32] =
            unhex("3945208F7B2144B13F36E38AC6D39F95889393692860B51A42FB81EF4DF7C5B8")
                .try_into()
                .expect("secret");
        let key = KeyPair::from_secret(&secret).expect("key");
        assert_eq!(
            hex(&limbs_to_be(key.public.x)),
            "09f9df311e5421a150dd7d161e4bc5c672179fad1833fc076bb08ff356f35020"
        );
        assert_eq!(
            hex(&limbs_to_be(key.public.y)),
            "ccea490ce26775a52dc6ea718cc1aa600aed05fbf35e084a6632f6072da9ad13"
        );
        let k: [u8; 32] = unhex("59276E27D506861A16680F3AD9C02DCCEF3CC1FA3CDBE4CE6D54B80DEAC1BC21")
            .try_into()
            .expect("k");
        let signature = sign_with_k(&key, b"message digest", DEFAULT_ID, k).expect("sign");
        assert_eq!(
            hex(&signature),
            concat!(
                "f5a03b0648d2c4630eeac513e1bb81a15944da3827d5b74143ac7eaceee720b3",
                "b1b6aa29df212fd8763182bc0d421ca1bb9038fd1f7f42d4840b69c485bbc1aa"
            )
        );
        assert!(verify(key.public, b"message digest", DEFAULT_ID, &signature).is_ok());
        assert!(verify(key.public, b"message digesT", DEFAULT_ID, &signature).is_err());
    }

    #[test]
    fn encrypt_decrypt_round_trip_and_tamper_detection() {
        let key = KeyPair::from_secret(&[7u8; 32]).expect("key");
        let k = [9u8; 32];
        let ciphertext = encrypt_with_k(key.public, b"hello sm2", k).expect("encrypt");
        assert_eq!(decrypt(&key, &ciphertext).expect("decrypt"), b"hello sm2");
        let mut tampered = ciphertext.clone();
        tampered[80] ^= 1;
        assert!(decrypt(&key, &tampered).is_err());
    }

    #[test]
    fn kdf_matches_expected_length() {
        let out = kdf(b"abc", 65);
        assert_eq!(out.len(), 65);
    }
}
