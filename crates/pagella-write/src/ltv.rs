//! X.509 certificate parsing and LTV chain checks for `/DSS` (W-12).
//!
//! Self-contained DER parsing of certificates (issuer, subject, validity,
//! SPKI, signature) plus PKCS#1 v1.5 RSA and ECDSA P-256 signature
//! verification. Used by `validate --profile signature` when the document
//! carries `/DSS /Certs`.

#![forbid(unsafe_code)]

use sha2::{Digest, Sha256, Sha384, Sha512};

use crate::WriteError;

/// Parsed subset of an X.509 certificate.
#[derive(Debug, Clone)]
pub(crate) struct ParsedCert {
    /// Raw DER of the TBSCertificate sequence.
    pub tbs_raw: Vec<u8>,
    /// Raw DER of the issuer Name.
    pub issuer_raw: Vec<u8>,
    /// Raw DER of the subject Name.
    pub subject_raw: Vec<u8>,
    /// notBefore as Unix seconds.
    pub not_before: i64,
    /// notAfter as Unix seconds.
    pub not_after: i64,
    /// Raw SubjectPublicKeyInfo DER.
    pub spki_der: Vec<u8>,
    /// Signature algorithm OID contents.
    pub sig_alg_oid: Vec<u8>,
    /// Signature value bytes (BIT STRING contents without the unused-bits byte).
    pub signature: Vec<u8>,
}

fn read_tlv(data: &[u8]) -> Option<(u8, usize, usize)> {
    let tag = *data.first()?;
    let first = *data.get(1)?;
    let (len, pos) = if first & 0x80 == 0 {
        (usize::from(first), 2)
    } else {
        let count = usize::from(first & 0x7f);
        if count == 0 || count > 4 {
            return None;
        }
        let mut len = 0usize;
        for i in 0..count {
            len = (len << 8) | usize::from(*data.get(2 + i)?);
        }
        (len, 2 + count)
    };
    if pos + len > data.len() {
        return None;
    }
    Some((tag, pos, len))
}

type TlvChild<'a> = (u8, &'a [u8], &'a [u8]);

fn children(content: &[u8]) -> Option<Vec<TlvChild<'_>>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < content.len() {
        let (tag, header, len) = read_tlv(&content[pos..])?;
        let value_start = pos + header;
        let value_end = value_start + len;
        if value_end > content.len() {
            return None;
        }
        out.push((
            tag,
            &content[value_start..value_end],
            &content[pos..value_end],
        ));
        pos = value_end;
    }
    Some(out)
}

fn der_oid(content: &[u8]) -> Vec<u8> {
    content.to_vec()
}

fn parse_time(content: &[u8]) -> Option<i64> {
    let text = std::str::from_utf8(content).ok()?.trim_end_matches('Z');
    let digits: Vec<u8> = text.bytes().map(|b| b.wrapping_sub(b'0')).collect();
    if digits.iter().any(|d| *d > 9) {
        return None;
    }
    let (year, month, day, hour, minute, second) = if digits.len() == 12 {
        let yy = i64::from(digits[0]) * 10 + i64::from(digits[1]);
        let year = if yy >= 50 { 1900 + yy } else { 2000 + yy };
        (
            year,
            i64::from(digits[2]) * 10 + i64::from(digits[3]),
            i64::from(digits[4]) * 10 + i64::from(digits[5]),
            i64::from(digits[6]) * 10 + i64::from(digits[7]),
            i64::from(digits[8]) * 10 + i64::from(digits[9]),
            i64::from(digits[10]) * 10 + i64::from(digits[11]),
        )
    } else if digits.len() == 14 {
        let get = |offset: usize, count: usize| -> i64 {
            digits[offset..offset + count]
                .iter()
                .fold(0i64, |acc, d| acc * 10 + i64::from(*d))
        };
        let year = get(0, 4);
        let month = get(4, 2);
        let day = get(6, 2);
        let hour = get(8, 2);
        let minute = get(10, 2);
        let second = get(12, 2);
        (year, month, day, hour, minute, second)
    } else {
        return None;
    };
    let days = days_from_civil(year, month, day);
    Some(days * 86_400 + hour * 3600 + minute * 60 + second)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Parses an X.509 DER certificate.
pub(crate) fn parse_certificate(der: &[u8]) -> Option<ParsedCert> {
    let (tag, start, len) = read_tlv(der)?;
    if tag != 0x30 {
        return None;
    }
    let cert_children = children(&der[start..start + len])?;
    if cert_children.len() < 3 {
        return None;
    }
    let (tbs_tag, tbs_content, tbs_raw_slice) = cert_children[0];
    if tbs_tag != 0x30 {
        return None;
    }
    let sig_alg_fields = children(cert_children[1].1)?;
    let sig_alg_oid = der_oid(sig_alg_fields.first()?.1);
    if cert_children[2].0 != 0x03 {
        return None;
    }
    let sig_bits = cert_children[2].1;
    if sig_bits.is_empty() {
        return None;
    }
    let signature = sig_bits[1..].to_vec();

    let tbs_fields = children(tbs_content)?;
    let mut idx = 0usize;
    if tbs_fields.first().is_some_and(|(t, _, _)| *t == 0xa0) {
        idx = 1;
    }
    let serial = tbs_fields.get(idx)?;
    if serial.0 != 0x02 {
        return None;
    }
    idx += 1;
    let _signature_alg = tbs_fields.get(idx)?;
    idx += 1;
    let issuer_raw = tbs_fields.get(idx)?.2.to_vec();
    idx += 1;
    let validity = tbs_fields.get(idx)?;
    idx += 1;
    let subject_raw = tbs_fields.get(idx)?.2.to_vec();
    idx += 1;
    let spki = tbs_fields.get(idx)?;
    let validity_fields = children(validity.1)?;
    if validity_fields.len() < 2 {
        return None;
    }
    let not_before = parse_time(validity_fields[0].1)?;
    let not_after = parse_time(validity_fields[1].1)?;
    Some(ParsedCert {
        tbs_raw: tbs_raw_slice.to_vec(),
        issuer_raw,
        subject_raw,
        not_before,
        not_after,
        spki_der: spki.2.to_vec(),
        sig_alg_oid,
        signature,
    })
}

const OID_SHA256_RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0b];
const OID_SHA384_RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0c];
const OID_SHA512_RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0d];
const OID_ECDSA_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
const OID_ECDSA_SHA384: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x03];
const OID_ECDSA_SHA512: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x04];

/// Verifies that `issuer` signed `cert` (signature + issuer name match).
pub(crate) fn verify_issued_by(cert: &ParsedCert, issuer: &ParsedCert) -> Result<(), WriteError> {
    if cert.issuer_raw != issuer.subject_raw {
        return Err(WriteError::Invalid(
            "certificate issuer does not match candidate CA subject".to_owned(),
        ));
    }
    match cert.sig_alg_oid.as_slice() {
        OID_SHA256_RSA | OID_SHA384_RSA | OID_SHA512_RSA => {
            use rsa::pkcs1v15::{Signature, VerifyingKey};
            use rsa::pkcs8::DecodePublicKey;
            use rsa::signature::Verifier;
            let key = rsa::RsaPublicKey::from_public_key_der(&issuer.spki_der)
                .map_err(|error| WriteError::Invalid(format!("invalid CA RSA key: {error}")))?;
            let signature = Signature::try_from(cert.signature.as_slice())
                .map_err(|error| WriteError::Invalid(format!("invalid cert signature: {error}")))?;
            let ok = match cert.sig_alg_oid.as_slice() {
                OID_SHA256_RSA => {
                    VerifyingKey::<Sha256>::new(key).verify(cert.tbs_raw.as_slice(), &signature)
                }
                OID_SHA384_RSA => {
                    VerifyingKey::<Sha384>::new(key).verify(cert.tbs_raw.as_slice(), &signature)
                }
                _ => VerifyingKey::<Sha512>::new(key).verify(cert.tbs_raw.as_slice(), &signature),
            };
            ok.map_err(|_| {
                WriteError::Invalid("certificate signature verification failed".to_owned())
            })
        }
        OID_ECDSA_SHA256 | OID_ECDSA_SHA384 | OID_ECDSA_SHA512 => {
            use p256::ecdsa::signature::Verifier;
            let point = issuer
                .spki_der
                .windows(65)
                .last()
                .ok_or_else(|| WriteError::Invalid("invalid CA P-256 key".to_owned()))?;
            let key = p256::ecdsa::VerifyingKey::from_sec1_bytes(point)
                .map_err(|error| WriteError::Invalid(format!("invalid CA P-256 key: {error}")))?;
            let signature = p256::ecdsa::Signature::from_der(&cert.signature)
                .map_err(|error| WriteError::Invalid(format!("invalid cert ECDSA sig: {error}")))?;
            match cert.sig_alg_oid.as_slice() {
                OID_ECDSA_SHA256 | OID_ECDSA_SHA384 => key
                    .verify(cert.tbs_raw.as_slice(), &signature)
                    .map_err(|_| {
                        WriteError::Invalid("certificate signature verification failed".to_owned())
                    }),
                _ => {
                    // P-256 ECDSA with SHA-512: verify pre-hashed digest.
                    use p256::ecdsa::signature::hazmat::PrehashVerifier;
                    let digest = Sha512::digest(cert.tbs_raw.as_slice());
                    key.verify_prehash(&digest, &signature).map_err(|_| {
                        WriteError::Invalid("certificate signature verification failed".to_owned())
                    })
                }
            }
        }
        other => Err(WriteError::Invalid(format!(
            "unsupported certificate signature algorithm OID {}",
            other.iter().map(|b| format!("{b:02x}")).collect::<String>()
        ))),
    }
}

/// Current Unix time in seconds.
pub(crate) fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gm_certificate() -> Vec<u8> {
        let key = pagella_gm::KeyPair::from_secret(&[9u8; 32]).expect("key");
        pagella_gm::self_signed_certificate(&key, 7, "ltv-test").expect("cert")
    }

    #[test]
    fn parses_self_signed_certificate_fields() {
        let der = gm_certificate();
        let cert = parse_certificate(&der).expect("parsed certificate");
        assert_eq!(cert.issuer_raw, cert.subject_raw);
        assert!(cert.not_before > 0);
        assert!(cert.not_after > cert.not_before);
        assert!(!cert.spki_der.is_empty());
        assert!(!cert.signature.is_empty());
        assert!(!cert.sig_alg_oid.is_empty());
    }

    #[test]
    fn rejects_malformed_certificates() {
        assert!(parse_certificate(&[]).is_none());
        assert!(parse_certificate(b"not a der certificate").is_none());
        let der = gm_certificate();
        assert!(parse_certificate(&der[..der.len() / 2]).is_none());
    }

    #[test]
    fn verify_issued_by_reports_issuer_mismatch_and_unsupported_oid() {
        let der = gm_certificate();
        let cert = parse_certificate(&der).expect("parsed");
        // Self-signed: issuer matches, but the SM2-with-SM3 OID is not one of
        // the RSA/ECDSA certificate algorithms handled here.
        let error = verify_issued_by(&cert, &cert).expect_err("unsupported OID");
        assert!(
            error
                .to_string()
                .contains("unsupported certificate signature algorithm"),
            "{error}"
        );

        let mut other = cert.clone();
        other.subject_raw = b"different-subject".to_vec();
        let error = verify_issued_by(&cert, &other).expect_err("issuer mismatch");
        assert!(
            error.to_string().contains("issuer does not match"),
            "{error}"
        );
    }

    #[test]
    fn now_unix_is_after_2024() {
        assert!(now_unix() > 1_700_000_000);
    }
}
