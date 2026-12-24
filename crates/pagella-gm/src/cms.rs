//! GM/T CMS (Cryptographic Message Syntax) detached signatures using SM2/SM3.
//!
//! Produces a `ContentInfo` wrapping `SignedData` with `id-data` encapsulated
//! content and a single `SignerInfo` carrying `contentType` and
//! `messageDigest` signed attributes. The signature value is an SM2 signature
//! over the DER SET OF signed attributes using the signer's SM3 `ZA`.
//!
//! To check interoperability, this module also exposes parse helpers for the
//! signer certificate (issuer/serial and SM2 public key extraction).

use crate::sm2::{self, KeyPair, Point, Sm2Error};
use crate::sm3::sm3;

const OID_ID_DATA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x01];
const OID_SIGNED_DATA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x02];
const OID_CONTENT_TYPE: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x03];
const OID_MESSAGE_DIGEST: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x04];
const OID_SM3: &[u8] = &[0x2a, 0x81, 0x1c, 0xcf, 0x55, 0x01, 0x83, 0x11, 0x01];
const OID_SM2: &[u8] = &[0x2a, 0x81, 0x1c, 0xcf, 0x55, 0x01, 0x82, 0x2d];
const OID_SM2_SIGN_SM3: &[u8] = &[0x2a, 0x81, 0x1c, 0xcf, 0x55, 0x01, 0x83, 0x75];

/// Errors produced by GM CMS operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GmCmsError {
    /// DER structure is malformed or a required field is missing.
    Der(String),
    /// SM2 cryptographic operation failed.
    Crypto(String),
    /// The content digest does not match the signed messageDigest attribute.
    DigestMismatch,
    /// The certificate does not contain an SM2 public key.
    InvalidCertificate,
}

impl core::fmt::Display for GmCmsError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Der(message) => write!(f, "GM CMS DER error: {message}"),
            Self::Crypto(message) => write!(f, "GM CMS crypto error: {message}"),
            Self::DigestMismatch => f.write_str("GM CMS messageDigest does not match content"),
            Self::InvalidCertificate => f.write_str("certificate has no usable SM2 public key"),
        }
    }
}

impl std::error::Error for GmCmsError {}

impl From<Sm2Error> for GmCmsError {
    fn from(error: Sm2Error) -> Self {
        Self::Crypto(error.to_string())
    }
}

/// Builds a detached GM CMS SignedData signature over `content`.
///
/// The signer's certificate is embedded in the `certificates` field. Signed
/// attributes are `contentType` (`id-data`) and `messageDigest` (SM3 digest).
pub fn build_detached_cms(
    content: &[u8],
    signer_cert_der: &[u8],
    key: &KeyPair,
    id: &[u8],
) -> Result<Vec<u8>, GmCmsError> {
    let (issuer_raw, serial_raw) = issuer_and_serial(signer_cert_der)?;
    let digest = sm3(content);
    let digest_alg = der_seq(&[der_oid(OID_SM3)]);
    let content_type = der_seq(&[der_oid(OID_CONTENT_TYPE), der_set(&[der_oid(OID_ID_DATA)])]);
    let message_digest = der_seq(&[der_oid(OID_MESSAGE_DIGEST), der_set(&[der_octet(&digest)])]);
    let mut attributes = vec![content_type, message_digest];
    attributes.sort();
    let attrs_content = concat(&attributes);
    let signed_attrs_set = der_tlv(0x31, &attrs_content);
    let signature = sm2::sign(key, &signed_attrs_set, id)?;

    let issuer_and_serial = der_seq(&[issuer_raw, serial_raw]);
    let signature_algorithm = der_seq(&[der_oid(OID_SM2_SIGN_SM3)]);
    let signer_info = der_seq(&[
        der_integer(1),
        issuer_and_serial,
        digest_alg.clone(),
        der_tlv(0xa0, &attrs_content),
        signature_algorithm,
        der_octet(&signature),
    ]);
    let encap_content_info = der_seq(&[der_oid(OID_ID_DATA)]);
    let signed_data = der_seq(&[
        der_integer(1),
        der_set(&[digest_alg]),
        encap_content_info,
        der_tlv(0xa0, signer_cert_der),
        der_set(&[signer_info]),
    ]);
    Ok(der_seq(&[
        der_oid(OID_SIGNED_DATA),
        der_tlv(0xa0, &signed_data),
    ]))
}

/// Verifies a detached GM CMS signature over `content` with an external
/// signer certificate (or `None` to use the embedded certificate).
pub fn verify_detached_cms(
    cms: &[u8],
    content: &[u8],
    signer_cert_der: Option<&[u8]>,
    id: &[u8],
) -> Result<(), GmCmsError> {
    let (tag, ci_content) =
        read_tlv(cms).ok_or_else(|| GmCmsError::Der("truncated CMS".to_owned()))?;
    if tag != 0x30 {
        return Err(GmCmsError::Der("ContentInfo is not a sequence".to_owned()));
    }
    let ci_fields = children(ci_content)?;
    if ci_fields.len() < 2 || ci_fields[0].tag != 0x06 || ci_fields[0].content != OID_SIGNED_DATA {
        return Err(GmCmsError::Der(
            "ContentInfo is not id-signedData".to_owned(),
        ));
    }
    if ci_fields[1].tag != 0xa0 {
        return Err(GmCmsError::Der("SignedData wrapper is not [0]".to_owned()));
    }
    let (sd_tag, sd_content) = read_tlv(ci_fields[1].content)
        .ok_or_else(|| GmCmsError::Der("truncated SignedData".to_owned()))?;
    if sd_tag != 0x30 {
        return Err(GmCmsError::Der("SignedData is not a sequence".to_owned()));
    }
    let sd_fields = children(sd_content)?;
    if sd_fields.len() < 4 {
        return Err(GmCmsError::Der("SignedData too short".to_owned()));
    }
    let encap = children(sd_fields[2].content)?;
    if encap.is_empty() || encap[0].tag != 0x06 || encap[0].content != OID_ID_DATA {
        return Err(GmCmsError::Der(
            "encapContentInfo is not id-data".to_owned(),
        ));
    }
    // Locate certificates [0] if present and signerInfos SET at the end.
    let mut cert_from_cms: Option<Vec<u8>> = None;
    let mut signer_set: Option<&Tlv<'_>> = None;
    for field in &sd_fields[3..] {
        if field.tag == 0xa0 && cert_from_cms.is_none() {
            let (inner_tag, _) = read_tlv(field.content)
                .ok_or_else(|| GmCmsError::Der("truncated certificate set".to_owned()))?;
            if inner_tag == 0x30 {
                cert_from_cms = Some(field.content.to_vec());
            }
        } else if field.tag == 0x31 {
            signer_set = Some(field);
        }
    }
    let signer_set = signer_set.ok_or_else(|| GmCmsError::Der("missing signerInfos".to_owned()))?;
    let signer_infos = children(signer_set.content)?;
    let signer_info = signer_infos
        .first()
        .ok_or_else(|| GmCmsError::Der("empty signerInfos".to_owned()))?;
    if signer_info.tag != 0x30 {
        return Err(GmCmsError::Der("SignerInfo is not a sequence".to_owned()));
    }
    let fields = children(signer_info.content)?;
    if fields.len() < 5 {
        return Err(GmCmsError::Der("SignerInfo too short".to_owned()));
    }
    // fields: version, sid, digestAlgorithm, signedAttrs [0], signatureAlgorithm, signature.
    let digest_alg_fields = children(fields[2].content)?;
    if digest_alg_fields.is_empty() || digest_alg_fields[0].tag != 0x06 {
        return Err(GmCmsError::Der("digestAlgorithm missing OID".to_owned()));
    }
    if digest_alg_fields[0].content != OID_SM3 {
        return Err(GmCmsError::Der("digestAlgorithm is not SM3".to_owned()));
    }
    let signed_attrs = fields
        .iter()
        .find(|field| field.tag == 0xa0)
        .ok_or_else(|| GmCmsError::Der("missing signedAttrs".to_owned()))?;
    let signature = fields
        .iter()
        .find(|field| field.tag == 0x04)
        .ok_or_else(|| GmCmsError::Der("missing signature value".to_owned()))?;
    // Extract messageDigest attribute.
    let attr_fields = children(signed_attrs.content)?;
    let mut message_digest = None;
    for attr in attr_fields {
        if attr.tag != 0x30 {
            continue;
        }
        let parts = children(attr.content)?;
        if parts.len() >= 2 && parts[0].tag == 0x06 && parts[0].content == OID_MESSAGE_DIGEST {
            let values = children(parts[1].content)?;
            if let Some(value) = values.first() {
                if value.tag == 0x04 {
                    message_digest = Some(value.content.to_vec());
                }
            }
        }
    }
    let message_digest = message_digest
        .ok_or_else(|| GmCmsError::Der("signedAttrs missing messageDigest".to_owned()))?;
    if message_digest.as_slice() != sm3(content).as_slice() {
        return Err(GmCmsError::DigestMismatch);
    }
    let cert_der = signer_cert_der
        .map(<[u8]>::to_vec)
        .or_else(|| cert_from_cms.clone())
        .ok_or(GmCmsError::InvalidCertificate)?;
    let public = public_key_from_certificate(&cert_der)?;
    let signed_attrs_set = der_tlv(0x31, signed_attrs.content);
    sm2::verify(public, &signed_attrs_set, id, signature.content)?;
    Ok(())
}

/// Builds a minimal self-signed X.509 certificate with an SM2 public key and
/// an SM2-with-SM3 signature over the TBSCertificate.
pub fn self_signed_certificate(
    key: &KeyPair,
    serial: u8,
    common_name: &str,
) -> Result<Vec<u8>, GmCmsError> {
    let common_name_oid = &[0x55, 0x04, 0x03];
    let name = der_seq(&[der_set(&[der_seq(&[
        der_oid(common_name_oid),
        der_tlv(0x0c, common_name.as_bytes()),
    ])])]);
    let alg = der_seq(&[der_oid(OID_SM2_SIGN_SM3)]);
    let validity = der_seq(&[
        der_tlv(0x17, b"260101000000Z"),
        der_tlv(0x17, b"370101000000Z"),
    ]);
    let mut point = vec![0x04];
    point.extend_from_slice(&key.public.to_bytes());
    let mut bit_string = vec![0x00];
    bit_string.extend_from_slice(&point);
    let spki = der_seq(&[der_seq(&[der_oid(OID_SM2)]), der_tlv(0x03, &bit_string)]);
    let tbs = der_seq(&[
        der_tlv(0xa0, &der_integer(2)),
        der_integer(serial),
        alg.clone(),
        name.clone(),
        validity,
        name,
        spki,
    ]);
    let signature = sm2::sign(key, &tbs, sm2::DEFAULT_ID)?;
    let mut signature_bits = vec![0x00];
    signature_bits.extend_from_slice(&signature);
    Ok(der_seq(&[tbs, alg, der_tlv(0x03, &signature_bits)]))
}

/// Extracts the issuer and serial raw TLVs from an X.509 certificate.
pub fn issuer_and_serial(cert_der: &[u8]) -> Result<(Vec<u8>, Vec<u8>), GmCmsError> {
    let (tag, cert_content) =
        read_tlv(cert_der).ok_or_else(|| GmCmsError::Der("truncated certificate".to_owned()))?;
    if tag != 0x30 {
        return Err(GmCmsError::Der("certificate is not a sequence".to_owned()));
    }
    let cert_fields = children(cert_content)?;
    let tbs = cert_fields
        .first()
        .ok_or_else(|| GmCmsError::Der("certificate has no tbsCertificate".to_owned()))?;
    if tbs.tag != 0x30 {
        return Err(GmCmsError::Der(
            "tbsCertificate is not a sequence".to_owned(),
        ));
    }
    let mut tbs_fields = children(tbs.content)?;
    if tbs_fields.first().is_some_and(|field| field.tag == 0xa0) {
        tbs_fields.remove(0);
    }
    // serialNumber, signature, issuer, ...
    if tbs_fields.len() < 3 {
        return Err(GmCmsError::Der("tbsCertificate too short".to_owned()));
    }
    let serial_raw = tbs_fields[0].raw.to_vec();
    let issuer_raw = tbs_fields[2].raw.to_vec();
    Ok((issuer_raw, serial_raw))
}

/// Extracts the SM2 public key point from an X.509 certificate.
pub fn public_key_from_certificate(cert_der: &[u8]) -> Result<Point, GmCmsError> {
    let (tag, cert_content) =
        read_tlv(cert_der).ok_or_else(|| GmCmsError::Der("truncated certificate".to_owned()))?;
    if tag != 0x30 {
        return Err(GmCmsError::Der("certificate is not a sequence".to_owned()));
    }
    let cert_fields = children(cert_content)?;
    let tbs = cert_fields
        .first()
        .ok_or_else(|| GmCmsError::Der("certificate has no tbsCertificate".to_owned()))?;
    let mut tbs_fields = children(tbs.content)?;
    if tbs_fields.first().is_some_and(|field| field.tag == 0xa0) {
        tbs_fields.remove(0);
    }
    // Fields after optional version: serial, signature, issuer, validity, subject, spki.
    if tbs_fields.len() < 6 {
        return Err(GmCmsError::InvalidCertificate);
    }
    let spki = &tbs_fields[5];
    if spki.tag != 0x30 {
        return Err(GmCmsError::InvalidCertificate);
    }
    let spki_fields = children(spki.content)?;
    if spki_fields.len() < 2 || spki_fields[0].tag != 0x30 || spki_fields[1].tag != 0x03 {
        return Err(GmCmsError::InvalidCertificate);
    }
    let alg_fields = children(spki_fields[0].content)?;
    if alg_fields
        .first()
        .is_none_or(|field| field.tag != 0x06 || field.content != OID_SM2)
    {
        return Err(GmCmsError::InvalidCertificate);
    }
    let bit_string = spki_fields[1].content;
    if bit_string.len() != 66 || bit_string[0] != 0x00 || bit_string[1] != 0x04 {
        return Err(GmCmsError::InvalidCertificate);
    }
    Point::from_bytes(&bit_string[2..]).map_err(|_| GmCmsError::InvalidCertificate)
}

// ---------------------------------------------------------------------------
// DER helpers
// ---------------------------------------------------------------------------

struct Tlv<'a> {
    tag: u8,
    content: &'a [u8],
    raw: &'a [u8],
}

fn children(data: &[u8]) -> Result<Vec<Tlv<'_>>, GmCmsError> {
    let mut out = Vec::new();
    let mut rest = data;
    while !rest.is_empty() {
        let (tag, consumed, content) = read_tlv_with_len(rest)
            .ok_or_else(|| GmCmsError::Der("truncated DER element".to_owned()))?;
        out.push(Tlv {
            tag,
            content,
            raw: &rest[..consumed],
        });
        rest = &rest[consumed..];
    }
    Ok(out)
}

fn read_tlv(data: &[u8]) -> Option<(u8, &[u8])> {
    let (tag, _, content) = read_tlv_with_len(data)?;
    Some((tag, content))
}

fn read_tlv_with_len(data: &[u8]) -> Option<(u8, usize, &[u8])> {
    if data.len() < 2 {
        return None;
    }
    let tag = data[0];
    let mut offset = 2usize;
    let length = if data[1] & 0x80 == 0 {
        usize::from(data[1])
    } else {
        let count = usize::from(data[1] & 0x7f);
        if count == 0 || count > 4 || data.len() < 2 + count {
            return None;
        }
        let mut value = 0usize;
        for &byte in &data[2..2 + count] {
            value = (value << 8) | usize::from(byte);
        }
        offset = 2 + count;
        value
    };
    if data.len() < offset + length {
        return None;
    }
    let end = offset + length;
    Some((tag, end, &data[offset..end]))
}

fn der_tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let length = content.len();
    if length < 128 {
        out.push(length as u8);
    } else if length < 256 {
        out.extend_from_slice(&[0x81, length as u8]);
    } else if length < 65_536 {
        out.extend_from_slice(&[0x82, (length >> 8) as u8, length as u8]);
    } else {
        out.extend_from_slice(&[
            0x83,
            (length >> 16) as u8,
            (length >> 8) as u8,
            length as u8,
        ]);
    }
    out.extend_from_slice(content);
    out
}

fn der_seq(parts: &[Vec<u8>]) -> Vec<u8> {
    der_tlv(0x30, &concat(parts))
}

fn der_set(parts: &[Vec<u8>]) -> Vec<u8> {
    der_tlv(0x31, &concat(parts))
}

fn der_oid(content: &[u8]) -> Vec<u8> {
    der_tlv(0x06, content)
}

fn der_octet(content: &[u8]) -> Vec<u8> {
    der_tlv(0x04, content)
}

fn der_integer(value: u8) -> Vec<u8> {
    let mut bytes = vec![value];
    if value & 0x80 != 0 {
        bytes.insert(0, 0);
    }
    der_tlv(0x02, &bytes)
}

fn concat(parts: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for part in parts {
        out.extend_from_slice(part);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_test_cert(public: Point, serial: u8) -> Vec<u8> {
        let name = der_seq(&[der_set(&[der_seq(&[
            der_oid(&[0x55, 0x04, 0x03]),
            der_tlv(0x0c, b"Pagella SM2 Test"),
        ])])]);
        let alg = der_seq(&[der_oid(OID_SM2_SIGN_SM3)]);
        let validity = der_seq(&[
            der_tlv(0x17, b"260101000000Z"),
            der_tlv(0x17, b"270101000000Z"),
        ]);
        let mut point = vec![0x04];
        point.extend_from_slice(&public.to_bytes());
        let mut bit_string = vec![0x00];
        bit_string.extend_from_slice(&point);
        let spki = der_seq(&[der_seq(&[der_oid(OID_SM2)]), der_tlv(0x03, &bit_string)]);
        let tbs = der_seq(&[
            der_tlv(0xa0, &der_integer(2)),
            der_integer(serial),
            alg.clone(),
            name.clone(),
            validity,
            name,
            spki,
        ]);
        der_seq(&[tbs, alg, der_tlv(0x03, &[0x00; 65])])
    }

    #[test]
    fn sign_and_verify_detached_cms() {
        let key = KeyPair::from_secret(&[5u8; 32]).expect("key");
        let cert = build_test_cert(key.public, 42);
        let cms = build_detached_cms(b"hello GM CMS", &cert, &key, sm2::DEFAULT_ID).expect("cms");
        verify_detached_cms(&cms, b"hello GM CMS", Some(&cert), sm2::DEFAULT_ID).expect("verify");
        // Embedded certificate also works.
        verify_detached_cms(&cms, b"hello GM CMS", None, sm2::DEFAULT_ID).expect("embedded");
        assert!(matches!(
            verify_detached_cms(&cms, b"hello GM CMS!", Some(&cert), sm2::DEFAULT_ID),
            Err(GmCmsError::DigestMismatch)
        ));
    }

    #[test]
    fn self_signed_certificate_round_trips() {
        let key = KeyPair::from_secret(&[13u8; 32]).expect("key");
        let cert = self_signed_certificate(&key, 9, "Pagella SM2").expect("cert");
        assert_eq!(
            public_key_from_certificate(&cert).expect("pubkey"),
            key.public
        );
        let cms = build_detached_cms(b"self-signed", &cert, &key, sm2::DEFAULT_ID).expect("cms");
        verify_detached_cms(&cms, b"self-signed", Some(&cert), sm2::DEFAULT_ID).expect("verify");
    }

    #[test]
    fn extracts_certificate_fields() {
        let key = KeyPair::from_secret(&[9u8; 32]).expect("key");
        let cert = build_test_cert(key.public, 7);
        let (issuer, serial) = issuer_and_serial(&cert).expect("issuer/serial");
        assert!(!issuer.is_empty());
        assert_eq!(serial, vec![0x02, 0x01, 0x07]);
        assert_eq!(
            public_key_from_certificate(&cert).expect("pubkey"),
            key.public
        );
    }

    #[test]
    fn tampered_signature_is_rejected() {
        let key = KeyPair::from_secret(&[11u8; 32]).expect("key");
        let cert = build_test_cert(key.public, 1);
        let mut cms = build_detached_cms(b"content", &cert, &key, sm2::DEFAULT_ID).expect("cms");
        let last = cms.len() - 1;
        cms[last] ^= 0x01;
        assert!(verify_detached_cms(&cms, b"content", Some(&cert), sm2::DEFAULT_ID).is_err());
    }
}
