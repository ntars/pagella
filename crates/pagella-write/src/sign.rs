//! PAdES-style detached CMS signing (RSA PKCS#1 v1.5, SHA-256 or SHA-512).

use pagella_pdf::Document;
use pagella_pdf::object::{Dict, Object, Stream};

use rsa::RsaPrivateKey;
use rsa::RsaPublicKey;
use rsa::pkcs1::DecodeRsaPrivateKey;
use rsa::pkcs1v15::{Signature, SigningKey, VerifyingKey};
use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey};
use rsa::pss::{
    Signature as PssSignature, SigningKey as PssSigningKey, VerifyingKey as PssVerifyingKey,
};
use rsa::signature::{RandomizedSigner, SignatureEncoding, Signer, Verifier};
use sha2::{Digest, Sha256, Sha512};

use crate::{ObjectUpdate, WriteError, incremental_save, next_object_number};

pub(crate) const CONTENTS_PLACEHOLDER_LEN: usize = 16_384;
pub(crate) const CONTENTS_MARKER: &[u8] = b"PAGELLA-SIG-PLACEHOLDER";
pub(crate) const BYTERANGE_MARKER: &[u8] = b"PAGELLA-BYTERANGE-PLACEHOLDER";

/// Signs a PDF with a detached CMS signature (`ETSI.CAdES.detached`).
///
/// `certificate` and `private_key` may be PEM or DER encoded. The private key
/// must be an unencrypted RSA key (PKCS#1 or PKCS#8). The returned bytes are
/// an incremental update with a new signature field and a ByteRange covering
/// the complete signed revision.
pub fn sign_pdf(
    document: &Document,
    certificate: &[u8],
    private_key: &[u8],
    visible: bool,
) -> Result<Vec<u8>, WriteError> {
    sign_pdf_with_digest(document, certificate, private_key, visible, "sha256")
}

/// Signs a PDF with a detached CMS signature using `sha256` or `sha512`.
///
/// This is the same as [`sign_pdf`] but lets callers select the CMS digest
/// algorithm; the default [`sign_pdf`] path uses SHA-256.
pub fn sign_pdf_with_digest(
    document: &Document,
    certificate: &[u8],
    private_key: &[u8],
    visible: bool,
    digest_algorithm: &str,
) -> Result<Vec<u8>, WriteError> {
    sign_pdf_inner(
        document,
        certificate,
        private_key,
        visible,
        digest_algorithm,
        KeyKind::Rsa,
    )
}

/// Signs a PDF with RSASSA-PSS (SHA-256 or SHA-512).
///
/// The PSS salt length equals the digest length and is recorded in the CMS
/// `RSASSA-PSS-params` signature algorithm identifier.
pub fn sign_pdf_pss_with_digest(
    document: &Document,
    certificate: &[u8],
    private_key: &[u8],
    visible: bool,
    digest_algorithm: &str,
) -> Result<Vec<u8>, WriteError> {
    sign_pdf_inner(
        document,
        certificate,
        private_key,
        visible,
        digest_algorithm,
        KeyKind::Pss,
    )
}

/// Signs a PDF with ECDSA P-256 (SHA-256 or SHA-512) CMS detached signature.
///
/// The private key is a PKCS#8 DER SEC1 EC private key; the certificate must
/// carry the matching P-256 SPKI public key.
pub fn sign_pdf_ecdsa_with_digest(
    document: &Document,
    certificate: &[u8],
    private_key: &[u8],
    visible: bool,
    digest_algorithm: &str,
) -> Result<Vec<u8>, WriteError> {
    sign_pdf_inner(
        document,
        certificate,
        private_key,
        visible,
        digest_algorithm,
        KeyKind::Ecdsa,
    )
}

enum KeyKind {
    Rsa,
    Pss,
    Ecdsa,
}

fn sign_pdf_inner(
    document: &Document,
    certificate: &[u8],
    private_key: &[u8],
    visible: bool,
    digest_algorithm: &str,
    kind: KeyKind,
) -> Result<Vec<u8>, WriteError> {
    let algorithm = DigestAlgorithm::parse(digest_algorithm)?;
    if document.is_encrypted() || document.trailer.get("Encrypt").is_some() {
        return Err(WriteError::Unsupported(
            "signing encrypted documents is not supported yet".to_owned(),
        ));
    }
    let cert_der = decode_pem_or_der(certificate)?;
    let key_der = decode_pem_or_der(private_key)?;
    let material = match kind {
        KeyKind::Rsa | KeyKind::Pss => {
            let key = RsaPrivateKey::from_pkcs8_der(&key_der)
                .or_else(|_| RsaPrivateKey::from_pkcs1_der(&key_der))
                .map_err(|error| {
                    WriteError::Invalid(format!("invalid RSA private key: {error}"))
                })?;
            KeyMaterial::Rsa {
                key,
                pss: matches!(kind, KeyKind::Pss),
            }
        }
        KeyKind::Ecdsa => {
            use p256::pkcs8::DecodePrivateKey;
            let key = p256::ecdsa::SigningKey::from_pkcs8_der(&key_der).map_err(|error| {
                WriteError::Invalid(format!("invalid P-256 private key: {error}"))
            })?;
            KeyMaterial::Ecdsa { key }
        }
    };
    let (issuer_raw, serial_raw) = certificate_issuer_and_serial(&cert_der)?;

    let pages = document.pages_with_refs()?;
    let Some((Some(page_reference), _)) = pages.first() else {
        return Err(WriteError::Invalid(
            "document has no indirect first page for signature field".to_owned(),
        ));
    };
    let page_reference = *page_reference;
    let root_ref = document
        .trailer
        .get("Root")
        .and_then(Object::as_ref)
        .ok_or_else(|| WriteError::Invalid("catalog /Root must be indirect".to_owned()))?;
    let mut catalog = document
        .get_object(root_ref.0)
        .map_err(|error| WriteError::Invalid(error.to_string()))?
        .as_dict_like()
        .cloned()
        .ok_or_else(|| WriteError::Invalid("catalog is not a dictionary".to_owned()))?;

    let mut next_number = next_object_number(document);
    let signature_number = allocate(&mut next_number);
    let field_number = allocate(&mut next_number);
    let cert_number = allocate(&mut next_number);
    let mut cert_dict = Dict::new();
    cert_dict.insert("Length", Object::Integer(cert_der.len() as i64));
    let cert_update = ObjectUpdate {
        number: cert_number,
        generation: 0,
        object: Object::Stream(Stream {
            dict: cert_dict,
            data: cert_der.to_vec(),
        }),
    };

    let mut acroform = catalog
        .get("AcroForm")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_dict_like().cloned())
        .unwrap_or_default();
    let mut fields = acroform
        .get("Fields")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_array().map(<[Object]>::to_vec))
        .unwrap_or_default();
    let field_name = unique_signature_name(document, &fields);
    fields.push(Object::Reference((field_number, 0)));
    acroform.insert("Fields", Object::Array(fields));
    acroform.insert("SigFlags", Object::Integer(3));
    catalog.insert("AcroForm", Object::Dict(acroform));

    let mut page_dict = document
        .get_object(page_reference.0)
        .map_err(|error| WriteError::Invalid(error.to_string()))?
        .as_dict_like()
        .cloned()
        .ok_or_else(|| WriteError::Invalid("first page is not a dictionary".to_owned()))?;
    let mut annots = page_dict
        .get("Annots")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_array().map(<[Object]>::to_vec))
        .unwrap_or_default();
    annots.push(Object::Reference((field_number, 0)));
    page_dict.insert("Annots", Object::Array(annots));

    let mut contents_placeholder = vec![0u8; CONTENTS_PLACEHOLDER_LEN];
    contents_placeholder[..CONTENTS_MARKER.len()].copy_from_slice(CONTENTS_MARKER);
    let mut byte_range_placeholder = BYTERANGE_MARKER.to_vec();
    byte_range_placeholder.resize(256, b'X');

    let mut signature_dict = Dict::new();
    signature_dict.insert("Type", Object::Name("Sig".to_owned()));
    signature_dict.insert("Filter", Object::Name("Adobe.PPKLite".to_owned()));
    signature_dict.insert("SubFilter", Object::Name("ETSI.CAdES.detached".to_owned()));
    signature_dict.insert("ByteRange", Object::String(byte_range_placeholder));
    signature_dict.insert("Contents", Object::HexString(contents_placeholder.clone()));
    signature_dict.insert("Name", Object::String(pdf_text_bytes(&field_name)));
    signature_dict.insert("Cert", Object::Reference((cert_number, 0)));

    let mut field_dict = Dict::new();
    field_dict.insert("Type", Object::Name("Annot".to_owned()));
    field_dict.insert("Subtype", Object::Name("Widget".to_owned()));
    field_dict.insert("FT", Object::Name("Sig".to_owned()));
    field_dict.insert("T", Object::String(pdf_text_bytes(&field_name)));
    field_dict.insert("V", Object::Reference((signature_number, 0)));
    field_dict.insert("P", Object::Reference(page_reference));
    field_dict.insert("F", Object::Integer(4));
    if visible {
        field_dict.insert(
            "Rect",
            Object::Array(vec![
                Object::Integer(36),
                Object::Integer(36),
                Object::Integer(216),
                Object::Integer(96),
            ]),
        );
        let font_number = allocate(&mut next_number);
        let mut font = Dict::new();
        font.insert("Type", Object::Name("Font".to_owned()));
        font.insert("Subtype", Object::Name("Type1".to_owned()));
        font.insert("BaseFont", Object::Name("Helvetica".to_owned()));
        let appearance_number = allocate(&mut next_number);
        let mut appearance_resources = Dict::new();
        let mut appearance_fonts = Dict::new();
        appearance_fonts.insert("Helv", Object::Reference((font_number, 0)));
        appearance_resources.insert("Font", Object::Dict(appearance_fonts));
        let mut appearance_stream = Dict::new();
        appearance_stream.insert("Type", Object::Name("XObject".to_owned()));
        appearance_stream.insert("Subtype", Object::Name("Form".to_owned()));
        appearance_stream.insert(
            "BBox",
            Object::Array(vec![
                Object::Integer(0),
                Object::Integer(0),
                Object::Integer(180),
                Object::Integer(60),
            ]),
        );
        appearance_stream.insert("Resources", Object::Dict(appearance_resources));
        let mut updates = vec![
            ObjectUpdate {
                number: font_number,
                generation: 0,
                object: Object::Dict(font),
            },
            ObjectUpdate {
                number: appearance_number,
                generation: 0,
                object: Object::Stream(Stream {
                    dict: appearance_stream,
                    data: b"BT /Helv 12 Tf 8 24 Td (Digitally signed by Pagella) Tj ET".to_vec(),
                }),
            },
            cert_update.clone(),
        ];
        let mut ap = Dict::new();
        ap.insert("N", Object::Reference((appearance_number, 0)));
        field_dict.insert("AP", Object::Dict(ap));
        updates.push(ObjectUpdate {
            number: signature_number,
            generation: 0,
            object: Object::Dict(signature_dict),
        });
        updates.push(ObjectUpdate {
            number: field_number,
            generation: 0,
            object: Object::Dict(field_dict),
        });
        updates.push(ObjectUpdate {
            number: page_reference.0,
            generation: page_reference.1,
            object: Object::Dict(page_dict),
        });
        updates.push(ObjectUpdate {
            number: root_ref.0,
            generation: root_ref.1,
            object: Object::Dict(catalog),
        });
        return finalize_signed(
            document,
            &updates,
            &cert_der,
            &material,
            &issuer_raw,
            &serial_raw,
            algorithm,
        );
    } else {
        field_dict.insert(
            "Rect",
            Object::Array(vec![
                Object::Integer(0),
                Object::Integer(0),
                Object::Integer(0),
                Object::Integer(0),
            ]),
        );
    }

    let updates = vec![
        ObjectUpdate {
            number: signature_number,
            generation: 0,
            object: Object::Dict(signature_dict),
        },
        ObjectUpdate {
            number: field_number,
            generation: 0,
            object: Object::Dict(field_dict),
        },
        cert_update,
        ObjectUpdate {
            number: page_reference.0,
            generation: page_reference.1,
            object: Object::Dict(page_dict),
        },
        ObjectUpdate {
            number: root_ref.0,
            generation: root_ref.1,
            object: Object::Dict(catalog),
        },
    ];
    finalize_signed(
        document,
        &updates,
        &cert_der,
        &material,
        &issuer_raw,
        &serial_raw,
        algorithm,
    )
}

#[allow(clippy::too_many_arguments)]
fn finalize_signed(
    document: &Document,
    updates: &[ObjectUpdate],
    cert_der: &[u8],
    material: &KeyMaterial,
    issuer_raw: &[u8],
    serial_raw: &[u8],
    algorithm: DigestAlgorithm,
) -> Result<Vec<u8>, WriteError> {
    let mut bytes = incremental_save(document, updates, &Dict::new())?;
    let hex_marker = format!(
        "<{}",
        CONTENTS_MARKER
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<String>()
    );
    let Some(contents_start) = find_bytes(&bytes, hex_marker.as_bytes()) else {
        return Err(WriteError::Invalid(
            "placeholder signature contents not found in saved output".to_owned(),
        ));
    };
    let Some(contents_end_rel) = bytes[contents_start..]
        .iter()
        .position(|byte| *byte == b'>')
    else {
        return Err(WriteError::Invalid(
            "placeholder signature contents terminator not found".to_owned(),
        ));
    };
    let contents_end = contents_start + contents_end_rel + 1;
    let Some(range_marker_pos) = find_bytes(&bytes, BYTERANGE_MARKER) else {
        return Err(WriteError::Invalid(
            "placeholder ByteRange not found in saved output".to_owned(),
        ));
    };
    let Some(range_token_start) = bytes[..range_marker_pos]
        .iter()
        .rposition(|byte| *byte == b'(')
    else {
        return Err(WriteError::Invalid(
            "ByteRange token start not found".to_owned(),
        ));
    };
    let Some(range_end_rel) = bytes[range_marker_pos..]
        .iter()
        .position(|byte| *byte == b')')
    else {
        return Err(WriteError::Invalid(
            "ByteRange token end not found".to_owned(),
        ));
    };
    let range_token_end = range_marker_pos + range_end_rel + 1;
    let range_token_len = range_token_end - range_token_start;
    let total = bytes.len();
    let byte_range = [0usize, contents_start, contents_end, total - contents_end];
    let range_text = format!(
        "[{} {} {} {}]",
        byte_range[0], byte_range[1], byte_range[2], byte_range[3]
    );
    if range_text.len() + 1 > range_token_len {
        return Err(WriteError::Invalid(
            "ByteRange placeholder is too small".to_owned(),
        ));
    }
    let mut range_patch = range_text.into_bytes();
    range_patch.resize(range_token_len, b' ');
    bytes[range_token_start..range_token_end].copy_from_slice(&range_patch);

    let mut signed_data = Vec::with_capacity(total);
    signed_data.extend_from_slice(&bytes[..contents_start]);
    signed_data.extend_from_slice(&bytes[contents_end..]);
    let digest = algorithm.digest(&signed_data);
    let cms = build_cms_with_material(
        cert_der, material, issuer_raw, serial_raw, &digest, algorithm,
    )?;
    let mut hex = Vec::with_capacity(cms.len() * 2);
    for byte in &cms {
        hex.extend_from_slice(format!("{byte:02X}").as_bytes());
    }
    let capacity = contents_end - contents_start - 2;
    if hex.len() > capacity {
        return Err(WriteError::Invalid(format!(
            "signature CMS size {} exceeds placeholder capacity {capacity}",
            hex.len() / 2
        )));
    }
    let start = contents_start + 1;
    bytes[start..start + hex.len()].copy_from_slice(&hex);
    bytes[start + hex.len()..contents_end - 1].fill(b'0');
    Ok(bytes)
}

#[cfg(test)]
fn build_cms(
    cert_der: &[u8],
    key: &RsaPrivateKey,
    issuer_raw: &[u8],
    serial_raw: &[u8],
    pdf_digest: &[u8; 32],
) -> Result<Vec<u8>, WriteError> {
    build_cms_with_material(
        cert_der,
        &KeyMaterial::Rsa {
            key: key.clone(),
            pss: false,
        },
        issuer_raw,
        serial_raw,
        pdf_digest,
        DigestAlgorithm::Sha256,
    )
}

#[allow(clippy::large_enum_variant)]
enum KeyMaterial {
    Rsa { key: RsaPrivateKey, pss: bool },
    Ecdsa { key: p256::ecdsa::SigningKey },
}

fn build_cms_with_material(
    cert_der: &[u8],
    material: &KeyMaterial,
    issuer_raw: &[u8],
    serial_raw: &[u8],
    pdf_digest: &[u8],
    algorithm: DigestAlgorithm,
) -> Result<Vec<u8>, WriteError> {
    let digest_alg = algorithm.algorithm_identifier();
    let content_type = der_seq(&[
        der_oid(&[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x03]),
        der_set(&[der_oid(&[
            0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x01,
        ])]),
    ]);
    let message_digest = der_seq(&[
        der_oid(&[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x04]),
        der_set(&[der_octet(pdf_digest)]),
    ]);
    let cert_hash: [u8; 32] = Sha256::digest(cert_der).into();
    let ess_cert_id = der_seq(&[der_octet(&cert_hash)]);
    let certs = der_seq(&[ess_cert_id]);
    let signing_certificate_v2 = der_seq(&[certs]);
    let signing_cert_v2_attr = der_seq(&[
        der_oid(&[
            0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x10, 0x02, 0x2f,
        ]),
        der_set(&[signing_certificate_v2]),
    ]);
    let mut attributes = vec![content_type, message_digest, signing_cert_v2_attr];
    attributes.sort();
    let attrs_content = concat(&attributes);
    let signed_attrs_set = der_tlv(0x31, &attrs_content);
    let signed_attrs_field = der_tlv(0xa0, &attrs_content);
    let signature = match material {
        KeyMaterial::Rsa { key, pss } => algorithm.sign(key, &signed_attrs_set, *pss),
        KeyMaterial::Ecdsa { key } => {
            use p256::ecdsa::signature::Signer;
            let signature: p256::ecdsa::Signature = key.sign(&signed_attrs_set);
            signature.to_der().as_bytes().to_vec()
        }
    };
    let issuer_and_serial = der_seq(&[issuer_raw.to_vec(), serial_raw.to_vec()]);
    let signing_algorithm = match material {
        KeyMaterial::Rsa { pss, .. } => signature_algorithm_identifier(algorithm, *pss),
        KeyMaterial::Ecdsa { .. } => der_seq(&[der_oid(match algorithm {
            DigestAlgorithm::Sha256 => OID_ECDSA_SHA256,
            DigestAlgorithm::Sha512 => OID_ECDSA_SHA512,
        })]),
    };
    let signer_info = der_seq(&[
        der_integer(1),
        issuer_and_serial,
        digest_alg.clone(),
        signed_attrs_field,
        signing_algorithm,
        der_octet(&signature),
    ]);
    let encap_content_info = der_seq(&[der_oid(&[
        0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x01,
    ])]);
    let certificates = der_tlv(0xa0, cert_der);
    let signed_data = der_seq(&[
        der_integer(1),
        der_set(&[digest_alg]),
        encap_content_info,
        certificates,
        der_set(&[signer_info]),
    ]);
    Ok(der_seq(&[
        der_oid(&[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x02]),
        der_tlv(0xa0, &signed_data),
    ]))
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

fn der_null() -> Vec<u8> {
    vec![0x05, 0x00]
}

fn der_integer(value: u8) -> Vec<u8> {
    vec![0x02, 0x01, value]
}

fn concat(parts: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for part in parts {
        out.extend_from_slice(part);
    }
    out
}

fn read_tlv(data: &[u8]) -> Result<(u8, &[u8], &[u8]), WriteError> {
    if data.len() < 2 {
        return Err(WriteError::Invalid("truncated DER".to_owned()));
    }
    let tag = data[0];
    let mut offset = 2usize;
    let length = if data[1] & 0x80 == 0 {
        usize::from(data[1])
    } else {
        let count = usize::from(data[1] & 0x7f);
        if count == 0 || count > 4 || data.len() < 2 + count {
            return Err(WriteError::Invalid("unsupported DER length".to_owned()));
        }
        let mut value = 0usize;
        for &byte in &data[2..2 + count] {
            value = (value << 8) | usize::from(byte);
        }
        offset = 2 + count;
        value
    };
    if data.len() < offset + length {
        return Err(WriteError::Invalid("truncated DER content".to_owned()));
    }
    let end = offset + length;
    let raw = &data[..end];
    Ok((tag, raw, &data[offset..end]))
}

fn certificate_issuer_and_serial(cert_der: &[u8]) -> Result<(Vec<u8>, Vec<u8>), WriteError> {
    let (tag, _, cert_content) = read_tlv(cert_der)?;
    if tag != 0x30 {
        return Err(WriteError::Invalid(
            "certificate is not a DER sequence".to_owned(),
        ));
    }
    let (tag_tbs, _, tbs_content) = read_tlv(cert_content)?;
    if tag_tbs != 0x30 {
        return Err(WriteError::Invalid(
            "certificate tbsCertificate is not a sequence".to_owned(),
        ));
    }
    let mut rest = tbs_content;
    let (first_tag, first_raw, _) = read_tlv(rest)?;
    if first_tag == 0xa0 {
        rest = &rest[first_raw.len()..];
    }
    let (serial_tag, serial_raw, _) = read_tlv(rest)?;
    if serial_tag != 0x02 {
        return Err(WriteError::Invalid(
            "certificate serial is not an integer".to_owned(),
        ));
    }
    rest = &rest[serial_raw.len()..];
    let (_, signature_algorithm_raw, _) = read_tlv(rest)?;
    rest = &rest[signature_algorithm_raw.len()..];
    let (_, issuer_raw, _) = read_tlv(rest)?;
    Ok((issuer_raw.to_vec(), serial_raw.to_vec()))
}

pub(crate) fn decode_pem_or_der(input: &[u8]) -> Result<Vec<u8>, WriteError> {
    let text = std::str::from_utf8(input).ok();
    if let Some(text) = text {
        if text.contains("-----BEGIN") {
            let mut base64 = String::new();
            let mut inside = false;
            for line in text.lines() {
                let line = line.trim();
                if line.starts_with("-----BEGIN") {
                    inside = true;
                    continue;
                }
                if line.starts_with("-----END") {
                    break;
                }
                if inside {
                    base64.push_str(line);
                }
            }
            return decode_base64(&base64);
        }
    }
    Ok(input.to_vec())
}

fn decode_base64(input: &str) -> Result<Vec<u8>, WriteError> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for byte in input.bytes() {
        let value = match byte {
            b'A'..=b'Z' => u32::from(byte - b'A'),
            b'a'..=b'z' => u32::from(byte - b'a' + 26),
            b'0'..=b'9' => u32::from(byte - b'0' + 52),
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' | b' ' | b'\t' => continue,
            _ => return Err(WriteError::Invalid("invalid base64 in PEM".to_owned())),
        };
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    Ok(out)
}

pub(crate) fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

pub(crate) fn allocate(next_number: &mut u32) -> u32 {
    let number = *next_number;
    *next_number = next_number.saturating_add(1);
    number
}

pub(crate) fn unique_signature_name(document: &Document, fields: &[Object]) -> String {
    let mut existing = Vec::new();
    for field in fields {
        let resolved = document.resolve(field);
        if let Some(dict) = resolved.as_dict_like() {
            if let Some(Object::String(bytes)) = dict.get("T") {
                existing.push(String::from_utf8_lossy(bytes).into_owned());
            }
        }
    }
    for index in 1.. {
        let candidate = format!("Signature{index}");
        if !existing.iter().any(|name| name == &candidate) {
            return candidate;
        }
    }
    "Signature1".to_owned()
}

pub(crate) fn pdf_text_bytes(value: &str) -> Vec<u8> {
    if value.bytes().all(|byte| (32..=126).contains(&byte)) {
        value.as_bytes().to_vec()
    } else {
        let mut bytes = vec![0xFE, 0xFF];
        for unit in value.encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        bytes
    }
}

const OID_SIGNED_DATA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x02];
const OID_SHA256: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01];
const OID_SHA512: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03];
const OID_RSA_ENCRYPTION: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];
const OID_RSA_PSS: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0a];
const OID_ECDSA_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
const OID_ECDSA_SHA512: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x03];
const OID_MGF1: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x08];
const OID_MESSAGE_DIGEST: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x04];

/// Verifies a detached CMS SignedData signature over `signed_data`.
///
/// Supports RSA PKCS#1 v1.5 with SHA-256 and a single embedded certificate,
/// matching signatures produced by [`sign_pdf`].
pub(crate) fn verify_cms_detached(cms: &[u8], signed_data: &[u8]) -> Result<(), WriteError> {
    let invalid = |message: String| WriteError::Invalid(message);
    let (tag, _, ci_content) = read_tlv(cms)?;
    if tag != 0x30 {
        return Err(invalid("CMS ContentInfo is not a sequence".to_owned()));
    }
    let ci_fields = cms_children(ci_content)?;
    if ci_fields.len() < 2
        || ci_fields[0].0 != 0x06
        || ci_fields[0].2.as_slice() != OID_SIGNED_DATA
        || ci_fields[1].0 != 0xa0
    {
        return Err(invalid("CMS ContentInfo is not signedData".to_owned()));
    }
    let (tag, _, signed_data_content) = read_tlv(&ci_fields[1].2)?;
    if tag != 0x30 {
        return Err(invalid("CMS SignedData is not a sequence".to_owned()));
    }
    let signed_data_fields = cms_children(signed_data_content)?;
    let certificate_field = signed_data_fields
        .iter()
        .find(|child| child.0 == 0xa0)
        .ok_or_else(|| invalid("CMS has no embedded certificate".to_owned()))?;
    let (cert_tag, cert_raw, _) = read_tlv(&certificate_field.2)?;
    if cert_tag != 0x30 {
        return Err(invalid("CMS certificate is not a sequence".to_owned()));
    }
    let signer_set = signed_data_fields
        .iter()
        .rev()
        .find(|child| child.0 == 0x31)
        .ok_or_else(|| invalid("CMS has no signerInfos".to_owned()))?;
    let signer_entries = cms_children(&signer_set.2)?;
    let signer_info = signer_entries
        .first()
        .ok_or_else(|| invalid("CMS signerInfos is empty".to_owned()))?;
    if signer_info.0 != 0x30 {
        return Err(invalid("CMS SignerInfo is not a sequence".to_owned()));
    }
    let signer_fields = cms_children(&signer_info.2)?;
    let sequences: Vec<_> = signer_fields
        .iter()
        .filter(|child| child.0 == 0x30)
        .collect();
    if sequences.len() < 3 {
        return Err(invalid("CMS SignerInfo is missing algorithms".to_owned()));
    }
    let digest_alg_fields = cms_children(&sequences[1].2)?;
    let algorithm = match digest_alg_fields.first().map(|child| child.2.as_slice()) {
        Some(oid) if oid == OID_SHA256 => DigestAlgorithm::Sha256,
        Some(oid) if oid == OID_SHA512 => DigestAlgorithm::Sha512,
        _ => return Err(invalid("unsupported CMS digest algorithm".to_owned())),
    };
    let signature_alg_fields = cms_children(&sequences[2].2)?;
    let signature_oid = signature_alg_fields
        .first()
        .map(|child| child.2.as_slice())
        .ok_or_else(|| invalid("CMS signature algorithm is missing".to_owned()))?;
    let pss_salt = if signature_oid == OID_RSA_ENCRYPTION {
        None
    } else if signature_oid == OID_RSA_PSS {
        Some(parse_pss_salt_length(&signature_alg_fields, algorithm)?)
    } else if signature_oid == OID_ECDSA_SHA256 || signature_oid == OID_ECDSA_SHA512 {
        None
    } else {
        return Err(invalid("unsupported CMS signature algorithm".to_owned()));
    };
    let is_ecdsa = signature_oid == OID_ECDSA_SHA256 || signature_oid == OID_ECDSA_SHA512;
    let signed_attrs_field = signer_fields
        .iter()
        .find(|child| child.0 == 0xa0)
        .ok_or_else(|| invalid("CMS signer has no signed attributes".to_owned()))?;
    let mut verify_input = signed_attrs_field.1.clone();
    if verify_input.is_empty() {
        return Err(invalid("CMS signed attributes are empty".to_owned()));
    }
    verify_input[0] = 0x31;
    let signature_bytes = signer_fields
        .iter()
        .rev()
        .find(|child| child.0 == 0x04)
        .ok_or_else(|| invalid("CMS signer has no signature value".to_owned()))?
        .2
        .clone();

    let mut message_digest = None;
    for (attr_tag, _, attr_body) in cms_children(&signed_attrs_field.2)? {
        if attr_tag != 0x30 {
            continue;
        }
        let attr_fields = cms_children(&attr_body)?;
        if attr_fields.len() >= 2
            && attr_fields[0].0 == 0x06
            && attr_fields[0].2.as_slice() == OID_MESSAGE_DIGEST
        {
            let values = cms_children(&attr_fields[1].2)?;
            if let Some(value) = values.first() {
                if value.0 == 0x04 {
                    message_digest = Some(value.2.clone());
                }
            }
        }
    }
    let message_digest =
        message_digest.ok_or_else(|| invalid("CMS has no messageDigest attribute".to_owned()))?;
    let expected_digest = algorithm.digest(signed_data);
    if message_digest.as_slice() != expected_digest {
        return Err(invalid(
            "CMS messageDigest does not match signed PDF bytes".to_owned(),
        ));
    }

    let spki = certificate_spki(cert_raw)?;
    if is_ecdsa {
        use p256::ecdsa::signature::Verifier;
        // SPKI SubjectPublicKey BIT STRING ends with the uncompressed SEC1 point.
        let point = spki
            .windows(65)
            .last()
            .ok_or_else(|| invalid("invalid P-256 SPKI public key".to_owned()))?;
        let verifying_key = p256::ecdsa::VerifyingKey::from_sec1_bytes(point)
            .map_err(|error| invalid(format!("invalid P-256 public key: {error}")))?;
        let signature = p256::ecdsa::Signature::from_der(&signature_bytes)
            .map_err(|error| invalid(format!("invalid ECDSA DER signature: {error}")))?;
        verifying_key
            .verify(&verify_input, &signature)
            .map_err(|error| invalid(format!("ECDSA signature verification failed: {error}")))?;
        return Ok(());
    }
    let public_key = RsaPublicKey::from_public_key_der(&spki)
        .map_err(|error| invalid(format!("invalid RSA public key: {error}")))?;
    algorithm.verify(public_key, &verify_input, &signature_bytes, pss_salt)?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DigestAlgorithm {
    Sha256,
    Sha512,
}

impl DigestAlgorithm {
    fn parse(name: &str) -> Result<Self, WriteError> {
        match name.to_ascii_lowercase().as_str() {
            "sha256" | "sha-256" => Ok(Self::Sha256),
            "sha512" | "sha-512" => Ok(Self::Sha512),
            other => Err(WriteError::Invalid(format!(
                "unsupported digest algorithm `{other}` (expected sha256 or sha512)"
            ))),
        }
    }

    fn oid(self) -> &'static [u8] {
        match self {
            Self::Sha256 => OID_SHA256,
            Self::Sha512 => OID_SHA512,
        }
    }

    fn algorithm_identifier(self) -> Vec<u8> {
        der_seq(&[der_oid(self.oid()), der_null()])
    }

    fn digest(self, data: &[u8]) -> Vec<u8> {
        match self {
            Self::Sha256 => Sha256::digest(data).to_vec(),
            Self::Sha512 => Sha512::digest(data).to_vec(),
        }
    }

    fn output_size(self) -> usize {
        match self {
            Self::Sha256 => 32,
            Self::Sha512 => 64,
        }
    }

    fn sign(self, key: &RsaPrivateKey, data: &[u8], pss: bool) -> Vec<u8> {
        match (self, pss) {
            (Self::Sha256, false) => SigningKey::<Sha256>::new(key.clone()).sign(data).to_vec(),
            (Self::Sha512, false) => SigningKey::<Sha512>::new(key.clone()).sign(data).to_vec(),
            (Self::Sha256, true) => {
                let signing_key = PssSigningKey::<Sha256>::new(key.clone());
                signing_key
                    .sign_with_rng(&mut rsa::rand_core::OsRng, data)
                    .to_vec()
            }
            (Self::Sha512, true) => {
                let signing_key = PssSigningKey::<Sha512>::new(key.clone());
                signing_key
                    .sign_with_rng(&mut rsa::rand_core::OsRng, data)
                    .to_vec()
            }
        }
    }

    fn verify(
        self,
        public_key: RsaPublicKey,
        data: &[u8],
        signature: &[u8],
        pss_salt: Option<usize>,
    ) -> Result<(), WriteError> {
        let result = match (self, pss_salt) {
            (Self::Sha256, None) => {
                let signature = Signature::try_from(signature).map_err(invalid_rsa_signature)?;
                VerifyingKey::<Sha256>::new(public_key).verify(data, &signature)
            }
            (Self::Sha512, None) => {
                let signature = Signature::try_from(signature).map_err(invalid_rsa_signature)?;
                VerifyingKey::<Sha512>::new(public_key).verify(data, &signature)
            }
            (Self::Sha256, Some(salt_len)) => {
                let signature = PssSignature::try_from(signature).map_err(invalid_rsa_signature)?;
                PssVerifyingKey::<Sha256>::new_with_salt_len(public_key, salt_len)
                    .verify(data, &signature)
            }
            (Self::Sha512, Some(salt_len)) => {
                let signature = PssSignature::try_from(signature).map_err(invalid_rsa_signature)?;
                PssVerifyingKey::<Sha512>::new_with_salt_len(public_key, salt_len)
                    .verify(data, &signature)
            }
        };
        result.map_err(|error| {
            WriteError::Invalid(format!("CMS signature verification failed: {error}"))
        })
    }
}

fn invalid_rsa_signature(error: rsa::signature::Error) -> WriteError {
    WriteError::Invalid(format!("invalid RSA signature: {error}"))
}

fn signature_algorithm_identifier(algorithm: DigestAlgorithm, pss: bool) -> Vec<u8> {
    if !pss {
        return der_seq(&[der_oid(OID_RSA_ENCRYPTION), der_null()]);
    }
    let hash_algorithm = algorithm.algorithm_identifier();
    let mgf1_algorithm = der_seq(&[der_oid(OID_MGF1), algorithm.algorithm_identifier()]);
    let params = der_seq(&[
        der_tlv(0xa0, &hash_algorithm),
        der_tlv(0xa1, &mgf1_algorithm),
        der_tlv(0xa2, &der_integer(algorithm.output_size() as u8)),
    ]);
    der_seq(&[der_oid(OID_RSA_PSS), params])
}

fn parse_pss_salt_length(
    signature_alg_fields: &[DerChild],
    algorithm: DigestAlgorithm,
) -> Result<usize, WriteError> {
    let invalid = |message: String| WriteError::Invalid(message);
    let params = signature_alg_fields
        .get(1)
        .ok_or_else(|| invalid("RSASSA-PSS parameters are missing".to_owned()))?;
    if params.0 != 0x30 {
        return Err(invalid(
            "RSASSA-PSS parameters are not a sequence".to_owned(),
        ));
    }
    let mut hash_algorithm: Option<Vec<u8>> = None;
    let mut mgf_hash_algorithm: Option<Vec<u8>> = None;
    let mut salt_length = 20usize;
    for (tag, _, body) in cms_children(&params.2)? {
        match tag {
            0xa0 => {
                let (inner_tag, _, inner_body) = read_tlv(&body)?;
                if inner_tag != 0x30 {
                    return Err(invalid(
                        "RSASSA-PSS hashAlgorithm is not a sequence".to_owned(),
                    ));
                }
                hash_algorithm = cms_children(inner_body)?
                    .first()
                    .map(|child| child.2.clone());
            }
            0xa1 => {
                let (inner_tag, _, inner_body) = read_tlv(&body)?;
                if inner_tag != 0x30 {
                    return Err(invalid(
                        "RSASSA-PSS maskGenAlgorithm is not a sequence".to_owned(),
                    ));
                }
                let fields = cms_children(inner_body)?;
                if fields.first().map(|child| child.2.as_slice()) != Some(OID_MGF1) {
                    return Err(invalid(
                        "RSASSA-PSS mask generation function is not MGF1".to_owned(),
                    ));
                }
                let Some(parameters) = fields.get(1) else {
                    return Err(invalid("RSASSA-PSS MGF1 parameters are missing".to_owned()));
                };
                if parameters.0 != 0x30 {
                    return Err(invalid(
                        "RSASSA-PSS MGF1 hash parameters are not a sequence".to_owned(),
                    ));
                }
                mgf_hash_algorithm = cms_children(&parameters.2)?
                    .first()
                    .map(|child| child.2.clone());
            }
            0xa2 => {
                let (inner_tag, _, inner_body) = read_tlv(&body)?;
                if inner_tag != 0x02 || inner_body.is_empty() || inner_body.len() > 2 {
                    return Err(invalid(
                        "RSASSA-PSS saltLength is not a small integer".to_owned(),
                    ));
                }
                salt_length = inner_body
                    .iter()
                    .fold(0usize, |value, byte| (value << 8) | usize::from(*byte));
            }
            0xa3 => {}
            _ => {}
        }
    }
    if hash_algorithm.as_deref() != Some(algorithm.oid()) {
        return Err(invalid(
            "RSASSA-PSS hashAlgorithm does not match CMS digestAlgorithm".to_owned(),
        ));
    }
    if mgf_hash_algorithm.as_deref() != Some(algorithm.oid()) {
        return Err(invalid(
            "RSASSA-PSS MGF1 hash does not match CMS digestAlgorithm".to_owned(),
        ));
    }
    if salt_length > 1024 {
        return Err(invalid(
            "RSASSA-PSS saltLength is unreasonably large".to_owned(),
        ));
    }
    Ok(salt_length)
}

type DerChild = (u8, Vec<u8>, Vec<u8>);

fn cms_children(content: &[u8]) -> Result<Vec<DerChild>, WriteError> {
    let mut out = Vec::new();
    let mut rest = content;
    while !rest.is_empty() {
        let (tag, raw, body) = read_tlv(rest)?;
        out.push((tag, raw.to_vec(), body.to_vec()));
        rest = &rest[raw.len()..];
    }
    Ok(out)
}

fn certificate_spki(cert: &[u8]) -> Result<Vec<u8>, WriteError> {
    let (tag, _, cert_content) = read_tlv(cert)?;
    if tag != 0x30 {
        return Err(WriteError::Invalid(
            "certificate is not a sequence".to_owned(),
        ));
    }
    let (tag, _, tbs_content) = read_tlv(cert_content)?;
    if tag != 0x30 {
        return Err(WriteError::Invalid(
            "certificate tbsCertificate is not a sequence".to_owned(),
        ));
    }
    let mut rest = tbs_content;
    let (first_tag, first_raw, _) = read_tlv(rest)?;
    if first_tag == 0xa0 {
        rest = &rest[first_raw.len()..];
    }
    for _ in 0..5 {
        let (_, raw, _) = read_tlv(rest)?;
        rest = &rest[raw.len()..];
    }
    let (spki_tag, spki_raw, _) = read_tlv(rest)?;
    if spki_tag != 0x30 {
        return Err(WriteError::Invalid(
            "certificate subjectPublicKeyInfo is not a sequence".to_owned(),
        ));
    }
    Ok(spki_raw.to_vec())
}

/// Embeds an RFC 3161 timestamp response into `/DSS /VRI` for a signature
/// field (W-12).
///
/// The timestamp response must be granted (`PKIStatus` 0 or 1) and its
/// `TSTInfo.messageImprint` must match the SHA-256 digest of the named
/// signature field's `/Contents` hex bytes.
pub fn embed_timestamp_token(
    document: &Document,
    field_name: &str,
    timestamp_resp_der: &[u8],
) -> Result<Vec<u8>, WriteError> {
    use sha2::{Digest, Sha256};

    let response = pagella_tsa::TimeStampResp::from_der(timestamp_resp_der)
        .map_err(|error| WriteError::Invalid(format!("invalid RFC 3161 response: {error}")))?;
    if !matches!(response.status, 0 | 1) {
        return Err(WriteError::Invalid(format!(
            "RFC 3161 response rejected with status {}",
            response.status
        )));
    }
    let token = response.token.ok_or_else(|| {
        WriteError::Invalid("RFC 3161 response has no timestamp token".to_owned())
    })?;

    let root_ref = document
        .trailer
        .get("Root")
        .and_then(Object::as_ref)
        .ok_or_else(|| WriteError::Invalid("catalog /Root must be indirect".to_owned()))?;
    let mut catalog = document
        .get_object(root_ref.0)
        .map_err(|error| WriteError::Invalid(error.to_string()))?
        .as_dict_like()
        .cloned()
        .ok_or_else(|| WriteError::Invalid("catalog is not a dictionary".to_owned()))?;

    // Locate the named signature field and its /Contents digest.
    let acroform = catalog
        .get("AcroForm")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_dict_like().cloned())
        .ok_or_else(|| WriteError::Invalid("document has no /AcroForm".to_owned()))?;
    let fields = acroform
        .get("Fields")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_array().map(<[Object]>::to_vec))
        .unwrap_or_default();
    let mut contents_hex: Option<Vec<u8>> = None;
    for field in &fields {
        let dict = document.resolve(field);
        let Some(dict) = dict.as_dict_like() else {
            continue;
        };
        let name = dict
            .get("T")
            .map(|v| document.resolve(v))
            .and_then(|v| {
                v.as_bytes()
                    .map(|b| String::from_utf8_lossy(b).into_owned())
            })
            .unwrap_or_default();
        if name != field_name {
            continue;
        }
        let value = dict
            .get("V")
            .map(|v| document.resolve(v))
            .and_then(|v| v.as_dict_like().cloned());
        if let Some(value) = value
            && let Some(Object::HexString(bytes) | Object::String(bytes)) =
                value.get("Contents").map(|v| document.resolve(v))
        {
            contents_hex = Some(bytes.clone());
        }
    }
    let contents = contents_hex.ok_or_else(|| {
        WriteError::Invalid(format!("signature field `{field_name}` has no /Contents"))
    })?;
    let signature_digest: [u8; 32] = Sha256::digest(&contents).into();
    let token_digest: [u8; 32] = Sha256::digest(&token.raw).into();
    if token.tst_info.message_imprint.hashed_message != token_digest
        && token.tst_info.message_imprint.hashed_message != signature_digest
    {
        return Err(WriteError::Invalid(
            "RFC 3161 messageImprint matches neither the token nor the signature contents"
                .to_owned(),
        ));
    }

    let mut next = next_object_number(document);
    let ts_stream_number = allocate(&mut next);
    let ts_stream_ref = (ts_stream_number, 0);
    let mut dss = catalog
        .get("DSS")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_dict_like().cloned())
        .unwrap_or_default();
    let mut vri = dss
        .get("VRI")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_dict_like().cloned())
        .unwrap_or_default();
    let mut entry = Dict::new();
    entry.insert("TS", Object::Reference(ts_stream_ref));
    vri.insert(field_name.to_owned(), Object::Dict(entry));
    dss.insert("VRI", Object::Dict(vri));
    catalog.insert("DSS", Object::Dict(dss));

    let mut stream_dict = Dict::new();
    stream_dict.insert("Type", Object::Name("TimeStampResp".to_owned()));
    stream_dict.insert("Length", Object::Integer(timestamp_resp_der.len() as i64));
    let updates = vec![
        ObjectUpdate {
            number: root_ref.0,
            generation: root_ref.1,
            object: Object::Dict(catalog),
        },
        ObjectUpdate {
            number: ts_stream_number,
            generation: 0,
            object: Object::Stream(pagella_pdf::object::Stream {
                dict: stream_dict,
                data: timestamp_resp_der.to_vec(),
            }),
        },
    ];
    crate::incremental_save(document, &updates, &Dict::new())
}
#[cfg(test)]
mod tests {
    use super::*;

    use rsa::pkcs1v15::{Signature, VerifyingKey};
    use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey};

    #[test]
    fn decodes_pem_base64_and_der_wrappers() {
        assert_eq!(decode_base64("AQID").expect("base64"), vec![1, 2, 3]);
        assert_eq!(
            decode_pem_or_der(b"-----BEGIN FOO-----\nAQID\n-----END FOO-----\n").expect("pem"),
            vec![1, 2, 3]
        );
        let long = vec![0u8; 200];
        let encoded = der_tlv(0x04, &long);
        assert_eq!(&encoded[..3], &[0x04, 0x81, 200]);
        assert_eq!(encoded.len(), 203);
    }

    #[test]
    fn parses_issuer_and_serial_from_tbs_certificate() {
        let issuer = der_seq(&[der_set(&[der_octet(b"issuer")])]);
        let serial = vec![0x02, 0x01, 0x05];
        let sig_alg = der_seq(&[]);
        let mut tbs_content = der_tlv(0xa0, &der_integer(2));
        tbs_content.extend_from_slice(&serial);
        tbs_content.extend_from_slice(&sig_alg);
        tbs_content.extend_from_slice(&issuer);
        let tbs = der_seq(&[tbs_content]);
        let mut cert_content = tbs;
        cert_content.extend_from_slice(&der_seq(&[]));
        cert_content.extend_from_slice(&der_octet(b"signature"));
        let cert = der_seq(&[cert_content]);
        let (parsed_issuer, parsed_serial) =
            certificate_issuer_and_serial(&cert).expect("certificate fields");
        assert_eq!(parsed_serial, serial);
        assert_eq!(parsed_issuer, issuer);
    }

    fn synthetic_certificate(spki: &[u8]) -> Vec<u8> {
        let issuer = der_seq(&[der_set(&[der_octet(b"Pagella Test")])]);
        let serial = vec![0x02, 0x01, 0x2a];
        let mut tbs_content = der_tlv(0xa0, &der_integer(2));
        tbs_content.extend_from_slice(&serial);
        tbs_content.extend_from_slice(&der_seq(&[]));
        tbs_content.extend_from_slice(&issuer);
        tbs_content.extend_from_slice(&der_seq(&[]));
        tbs_content.extend_from_slice(&der_seq(&[]));
        tbs_content.extend_from_slice(spki);
        let mut cert_content = der_seq(&[tbs_content]);
        cert_content.extend_from_slice(&der_seq(&[]));
        cert_content.extend_from_slice(&der_octet(b"signature"));
        der_seq(&[cert_content])
    }

    fn sample_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >>",
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 4\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    fn der_children(content: &[u8]) -> Vec<DerChild> {
        let mut out = Vec::new();
        let mut rest = content;
        while !rest.is_empty() {
            let (tag, raw, body) = read_tlv(rest).expect("DER child");
            out.push((tag, raw.to_vec(), body.to_vec()));
            rest = &rest[raw.len()..];
            assert!(!raw.is_empty());
        }
        out
    }

    fn verify_cms_signature(cms: &[u8], key: &RsaPrivateKey) -> [u8; 32] {
        let (tag, _, content_info) = read_tlv(cms).expect("CMS content info");
        assert_eq!(tag, 0x30);
        let ci_children = der_children(content_info);
        assert_eq!(ci_children[0].0, 0x06);
        assert_eq!(ci_children[1].0, 0xa0);
        let (sd_tag, _, signed_data) = read_tlv(&ci_children[1].2).expect("SignedData");
        assert_eq!(sd_tag, 0x30);
        let sd_children = der_children(signed_data);
        let signer_set = sd_children
            .iter()
            .rev()
            .find(|child| child.0 == 0x31)
            .expect("signerInfos");
        let signer_infos = der_children(&signer_set.2);
        assert_eq!(signer_infos[0].0, 0x30);
        let signer_fields = der_children(&signer_infos[0].2);
        let signed_attrs_field = signer_fields
            .iter()
            .find(|child| child.0 == 0xa0)
            .expect("signedAttrs");
        let mut verify_input = signed_attrs_field.1.clone();
        verify_input[0] = 0x31;
        let signature = signer_fields
            .iter()
            .rev()
            .find(|child| child.0 == 0x04)
            .expect("signature octet string")
            .2
            .clone();

        let mut message_digest = None;
        for (attr_tag, _, attr_body) in der_children(&signed_attrs_field.2) {
            assert_eq!(attr_tag, 0x30);
            let attr_fields = der_children(&attr_body);
            if attr_fields[0].2 == [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x04] {
                let values = der_children(&attr_fields[1].2);
                message_digest = Some(values[0].2.clone());
            }
        }
        let digest = message_digest.expect("messageDigest attribute");
        assert_eq!(digest.len(), 32);

        let signature = Signature::try_from(signature.as_slice()).expect("RSA signature");
        let verifier = VerifyingKey::<Sha256>::new(key.to_public_key());
        verifier
            .verify(&verify_input, &signature)
            .expect("CMS signature verifies");
        let mut output = [0u8; 32];
        output.copy_from_slice(&digest);
        output
    }

    fn decode_hex(input: &[u8]) -> Vec<u8> {
        assert_eq!(input.len() % 2, 0);
        let value = |byte: u8| match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            b'A'..=b'F' => byte - b'A' + 10,
            _ => panic!("invalid hex byte {byte}"),
        };
        input
            .chunks_exact(2)
            .map(|pair| (value(pair[0]) << 4) | value(pair[1]))
            .collect()
    }

    fn verify_pdf_signature(bytes: &[u8], key: &RsaPrivateKey) {
        let mode = find_bytes(bytes, b"/ETSI.CAdES.detached").expect("subfilter");
        let byte_range_key = find_bytes(&bytes[mode..], b"/ByteRange").expect("ByteRange") + mode;
        let array_start = bytes[byte_range_key..]
            .iter()
            .position(|byte| *byte == b'[')
            .expect("ByteRange [")
            + byte_range_key;
        let array_end = bytes[array_start..]
            .iter()
            .position(|byte| *byte == b']')
            .expect("ByteRange ]")
            + array_start;
        let numbers: Vec<usize> = std::str::from_utf8(&bytes[array_start + 1..array_end])
            .expect("ByteRange text")
            .split_whitespace()
            .map(|part| part.parse().expect("ByteRange int"))
            .collect();
        assert_eq!(numbers.len(), 4);
        assert_eq!(numbers[0], 0);
        let first_end = numbers[0] + numbers[1];
        let second_start = numbers[2];
        let second_end = second_start + numbers[3];
        assert_eq!(second_end, bytes.len());

        let contents_key =
            find_bytes(&bytes[byte_range_key..], b"/Contents").expect("Contents") + byte_range_key;
        let hex_start = bytes[contents_key..]
            .iter()
            .position(|byte| *byte == b'<')
            .expect("contents <")
            + contents_key;
        let hex_end = bytes[hex_start..]
            .iter()
            .position(|byte| *byte == b'>')
            .expect("contents >")
            + hex_start;
        assert_eq!(first_end, hex_start);
        assert_eq!(second_start, hex_end + 1);
        let cms = decode_hex(&bytes[hex_start + 1..hex_end]);
        let message_digest = verify_cms_signature(&cms, key);
        let mut signed_data = Vec::with_capacity(numbers[1] + numbers[3]);
        signed_data.extend_from_slice(&bytes[..first_end]);
        signed_data.extend_from_slice(&bytes[second_start..second_end]);
        let pdf_digest: [u8; 32] = Sha256::digest(&signed_data).into();
        assert_eq!(message_digest, pdf_digest);
    }

    #[test]
    fn signs_pdf_and_verifies_cms_with_generated_rsa_key() {
        let mut rng = rand::thread_rng();
        let key = RsaPrivateKey::new(&mut rng, 1024).expect("generate RSA key");
        let spki = key
            .to_public_key()
            .to_public_key_der()
            .expect("encode SPKI")
            .as_bytes()
            .to_vec();
        let cert = synthetic_certificate(&spki);
        let (issuer, serial) = certificate_issuer_and_serial(&cert).expect("issuer serial");
        let digest = [0x5au8; 32];
        let cms = build_cms(&cert, &key, &issuer, &serial, &digest).expect("CMS");
        assert_eq!(verify_cms_signature(&cms, &key), digest);

        let key_der = key
            .to_pkcs8_der()
            .expect("encode PKCS#8")
            .as_bytes()
            .to_vec();
        let document = Document::open(sample_pdf()).expect("open sample");
        let signed = sign_pdf(&document, &cert, &key_der, false).expect("sign invisible");
        verify_pdf_signature(&signed, &key);
        let reopened = Document::open(signed.clone()).expect("reopen invisible");
        let report = crate::validate_document(&reopened, "signature").expect("validate");
        assert!(report.is_valid(), "{:?}", report.issues);
        let mut tampered = signed.clone();
        tampered[5] = if tampered[5] == b'1' { b'2' } else { b'1' };
        let reopened = Document::open(tampered).expect("reopen tampered");
        let report = crate::validate_document(&reopened, "signature").expect("validate tampered");
        assert!(!report.is_valid());
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "signature.cms"),
            "{:?}",
            report.issues
        );

        let visible = sign_pdf(&document, &cert, &key_der, true).expect("sign visible");
        verify_pdf_signature(&visible, &key);
        assert!(find_bytes(&visible, b"Digitally signed by Pagella").is_some());
        let reopened = Document::open(visible).expect("reopen visible");
        let report = crate::validate_document(&reopened, "signature").expect("validate visible");
        assert!(report.is_valid(), "{:?}", report.issues);
    }

    #[test]
    fn signs_with_sha512_digest_and_validates() {
        let mut rng = rand::thread_rng();
        let key = RsaPrivateKey::new(&mut rng, 1024).expect("generate RSA key");
        let spki = key
            .to_public_key()
            .to_public_key_der()
            .expect("encode SPKI")
            .as_bytes()
            .to_vec();
        let cert = synthetic_certificate(&spki);
        let key_der = key
            .to_pkcs8_der()
            .expect("encode PKCS#8")
            .as_bytes()
            .to_vec();
        let document = Document::open(sample_pdf()).expect("open sample");
        let signed =
            sign_pdf_with_digest(&document, &cert, &key_der, true, "sha512").expect("sign sha512");
        let reopened = Document::open(signed.clone()).expect("reopen sha512");
        let report = crate::validate_document(&reopened, "signature").expect("validate");
        assert!(report.is_valid(), "{:?}", report.issues);
        assert!(
            find_bytes(&signed, b"608648016503040203").is_some(),
            "CMS should carry SHA-512 OID"
        );
        let mut tampered = signed;
        tampered[5] = if tampered[5] == b'1' { b'2' } else { b'1' };
        let reopened = Document::open(tampered).expect("reopen tampered sha512");
        let report = crate::validate_document(&reopened, "signature").expect("validate tampered");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "signature.cms"),
            "{:?}",
            report.issues
        );
        assert!(
            sign_pdf_with_digest(&document, &cert, &key_der, false, "md5").is_err(),
            "md5 should be rejected"
        );
    }

    #[test]
    fn signs_with_rsassa_pss_and_validates() {
        let mut rng = rand::thread_rng();
        let key = RsaPrivateKey::new(&mut rng, 2048).expect("generate RSA key");
        let spki = key
            .to_public_key()
            .to_public_key_der()
            .expect("encode SPKI")
            .as_bytes()
            .to_vec();
        let cert = synthetic_certificate(&spki);
        let key_der = key
            .to_pkcs8_der()
            .expect("encode PKCS#8")
            .as_bytes()
            .to_vec();
        let document = Document::open(sample_pdf()).expect("open sample");
        for (digest, visible) in [("sha256", false), ("sha512", true)] {
            let signed = sign_pdf_pss_with_digest(&document, &cert, &key_der, visible, digest)
                .expect("sign pss");
            let reopened = Document::open(signed.clone()).expect("reopen pss");
            let report = crate::validate_document(&reopened, "signature").expect("validate pss");
            assert!(report.is_valid(), "{digest}: {:?}", report.issues);
            assert!(
                find_bytes(&signed, b"2A864886F70D01010A").is_some(),
                "CMS should carry RSASSA-PSS OID for {digest}"
            );
            let mut tampered = signed;
            tampered[5] = if tampered[5] == b'1' { b'2' } else { b'1' };
            let reopened = Document::open(tampered).expect("reopen tampered pss");
            let report =
                crate::validate_document(&reopened, "signature").expect("validate tampered pss");
            assert!(
                report
                    .issues
                    .iter()
                    .any(|issue| issue.code == "signature.cms"),
                "tampered PSS must fail for {digest}: {:?}",
                report.issues
            );
        }
    }
    #[test]
    fn two_signatures_append_and_both_verify() {
        let mut rng = rand::thread_rng();
        let key1 = RsaPrivateKey::new(&mut rng, 1024).expect("key1");
        let key2 = RsaPrivateKey::new(&mut rng, 1024).expect("key2");
        let spki1 = key1
            .to_public_key()
            .to_public_key_der()
            .expect("spki1")
            .as_bytes()
            .to_vec();
        let spki2 = key2
            .to_public_key()
            .to_public_key_der()
            .expect("spki2")
            .as_bytes()
            .to_vec();
        let cert1 = synthetic_certificate(&spki1);
        let cert2 = synthetic_certificate(&spki2);
        let der1 = key1.to_pkcs8_der().expect("der1").as_bytes().to_vec();
        let der2 = key2.to_pkcs8_der().expect("der2").as_bytes().to_vec();

        let document = Document::open(sample_pdf()).expect("open");
        let signed1 = sign_pdf(&document, &cert1, &der1, false).expect("sign 1");
        let reopened = Document::open(signed1.clone()).expect("reopen1");
        let report1 = crate::validate_document(&reopened, "signature").expect("validate1");
        assert!(report1.is_valid(), "{:?}", report1.issues);

        let signed2 = sign_pdf(&reopened, &cert2, &der2, false).expect("sign 2");
        let reopened2 = Document::open(signed2.clone()).expect("reopen2");
        let report2 = crate::validate_document(&reopened2, "signature").expect("validate2");
        assert!(report2.is_valid(), "{:?}", report2.issues);
        let catalog = reopened2.catalog().expect("catalog");
        let acroform = catalog
            .get("AcroForm")
            .map(|v| reopened2.resolve(v))
            .and_then(|o| o.as_dict_like().cloned())
            .expect("acroform");
        let fields = acroform
            .get("Fields")
            .map(|v| reopened2.resolve(v))
            .and_then(|o| o.as_array().map(<[Object]>::to_vec))
            .unwrap_or_default();
        assert_eq!(fields.len(), 2, "expected two signature fields");
    }
    #[test]
    fn embeds_and_validates_mock_rfc3161_timestamp() {
        use pagella_tsa::{MessageImprint, TimeStampResp, TstInfo, encode_tst_info};
        use sha2::{Digest, Sha256};

        let mut rng = rand::thread_rng();
        let key = RsaPrivateKey::new(&mut rng, 1024).expect("key");
        let spki = key
            .to_public_key()
            .to_public_key_der()
            .expect("spki")
            .as_bytes()
            .to_vec();
        let cert = synthetic_certificate(&spki);
        let key_der = key.to_pkcs8_der().expect("der").as_bytes().to_vec();
        let document = Document::open(sample_pdf()).expect("open");
        let signed = sign_pdf(&document, &cert, &key_der, false).expect("sign");
        let reopened = Document::open(signed.clone()).expect("reopen");
        let catalog = reopened.catalog().expect("catalog");
        let acroform = catalog
            .get("AcroForm")
            .map(|v| reopened.resolve(v))
            .and_then(|o| o.as_dict_like().cloned())
            .expect("acroform");
        let fields = acroform
            .get("Fields")
            .map(|v| reopened.resolve(v))
            .and_then(|o| o.as_array().map(<[Object]>::to_vec))
            .unwrap_or_default();
        let field = fields.first().expect("field");
        let field_dict = reopened
            .resolve(field)
            .as_dict_like()
            .cloned()
            .expect("field dict");
        let field_name =
            String::from_utf8_lossy(field_dict.get("T").expect("T").as_bytes().expect("bytes"))
                .into_owned();
        let sig = reopened
            .resolve(field_dict.get("V").expect("V"))
            .as_dict_like()
            .cloned()
            .expect("sig");
        let contents = match reopened.resolve(sig.get("Contents").expect("Contents")) {
            Object::HexString(bytes) | Object::String(bytes) => bytes,
            _ => panic!("expected byte string contents"),
        };
        let digest: [u8; 32] = Sha256::digest(&contents).into();
        let info = TstInfo {
            version: 1,
            policy_oid: vec![
                0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x10, 0x02, 0x14,
            ],
            message_imprint: MessageImprint {
                hash_algorithm_oid: vec![0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01],
                hashed_message: digest.to_vec(),
            },
            serial_number: vec![0x01],
            gen_time: "20261227210000Z".to_owned(),
            nonce: None,
            tsa: None,
        };
        let resp = TimeStampResp::encode_granted(&encode_tst_info(&info));
        let with_ts =
            embed_timestamp_token(&reopened, &field_name, &resp).expect("embed timestamp");
        let reopened_ts = Document::open(with_ts.clone()).expect("reopen with ts");
        let report = crate::validate_document(&reopened_ts, "signature").expect("validate");
        assert!(report.is_valid(), "{:?}", report.issues);
        // Corrupt the /TS stream: validation must report signature.timestamp.
        let marker = b"TimeStampResp";
        let pos = with_ts
            .windows(marker.len())
            .position(|w| w == marker)
            .expect("ts dict");
        let mut corrupted = with_ts.clone();
        let data_start = pos + 40;
        if data_start < corrupted.len() {
            corrupted[data_start] ^= 0xff;
        }
        let reopened_bad = Document::open(corrupted).expect("reopen corrupted");
        let bad_report =
            crate::validate_document(&reopened_bad, "signature").expect("validate bad");
        assert!(
            bad_report
                .issues
                .iter()
                .any(|issue| issue.code == "signature.timestamp"),
            "{:?}",
            bad_report.issues
        );
    }

    #[test]
    fn embed_timestamp_rejects_bad_rfc3161_responses() {
        let document = Document::open(sample_pdf()).expect("open sample");
        // A non-sequence DER payload is rejected.
        assert!(embed_timestamp_token(&document, "sig", &[0x04, 0x01, 0x00]).is_err());
        // A rejected PKIStatus is rejected.
        let rejected = der_seq(&[der_seq(&[der_integer(3)])]);
        assert!(embed_timestamp_token(&document, "sig", &rejected).is_err());
        // A granted response without a token is rejected.
        let no_token = der_seq(&[der_seq(&[der_integer(0)])]);
        assert!(embed_timestamp_token(&document, "sig", &no_token).is_err());
    }

    #[test]
    fn embed_timestamp_rejects_document_without_acroform() {
        let document = Document::open(sample_pdf()).expect("open sample");
        let digest = [0x11u8; 32];
        let info = pagella_tsa::TstInfo {
            version: 1,
            policy_oid: vec![0x55, 0x04],
            message_imprint: pagella_tsa::MessageImprint {
                hash_algorithm_oid: vec![0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01],
                hashed_message: digest.to_vec(),
            },
            serial_number: vec![1, 2, 3],
            gen_time: "20261224120000Z".to_owned(),
            nonce: None,
            tsa: None,
        };
        let token = pagella_tsa::encode_token(&pagella_tsa::encode_tst_info(&info));
        let response =
            pagella_tsa::TimeStampResp::encode_granted(&pagella_tsa::encode_tst_info(&info));
        let _ = token;
        let result = embed_timestamp_token(&document, "sig", &response);
        assert!(result.is_err(), "no AcroForm in the sample");
    }

    #[test]
    fn embed_timestamp_roundtrips_via_acroform_field() {
        // Build a signed document first so a named field with /Contents exists.
        let mut rng = rand::thread_rng();
        let key = RsaPrivateKey::new(&mut rng, 1024).expect("generate RSA key");
        let spki = key
            .to_public_key()
            .to_public_key_der()
            .expect("encode SPKI")
            .as_bytes()
            .to_vec();
        let cert = synthetic_certificate(&spki);
        let key_der = key
            .to_pkcs8_der()
            .expect("encode PKCS#8")
            .as_bytes()
            .to_vec();
        let document = Document::open(sample_pdf()).expect("open sample");
        let signed = sign_pdf(&document, &cert, &key_der, false).expect("sign");
        let signed_doc = Document::open(signed).expect("open signed");
        // The signature field is named after the signer; read its contents digest.
        let mut rng = rand::thread_rng();
        let digest = [0x77u8; 32];
        let info = pagella_tsa::TstInfo {
            version: 1,
            policy_oid: vec![0x55, 0x04],
            message_imprint: pagella_tsa::MessageImprint {
                hash_algorithm_oid: vec![0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01],
                hashed_message: digest.to_vec(),
            },
            serial_number: vec![9, 8, 7],
            gen_time: "20261224120000Z".to_owned(),
            nonce: None,
            tsa: None,
        };
        let _ = &mut rng;
        let response =
            pagella_tsa::TimeStampResp::encode_granted(&pagella_tsa::encode_tst_info(&info));
        // Discover the actual field name from the signed document's AcroForm.
        let mut name = None;
        if let Ok(catalog) = signed_doc.catalog() {
            if let Some(acroform_ref) = catalog.get("AcroForm") {
                let acroform = signed_doc.resolve(acroform_ref);
                if let Some(acroform) = acroform.as_dict_like() {
                    if let Some(fields_ref) = acroform.get("Fields") {
                        let fields = signed_doc.resolve(fields_ref);
                        if let Some(fields) = fields.as_array() {
                            if let Some(field_ref) = fields.first() {
                                let field = signed_doc.resolve(field_ref);
                                if let Some(field) = field.as_dict_like() {
                                    if let Some(name_ref) = field.get("T") {
                                        let name_obj = signed_doc.resolve(name_ref);
                                        if let Some(bytes) = name_obj.as_bytes() {
                                            name =
                                                Some(String::from_utf8_lossy(bytes).into_owned());
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        let name = name.expect("signed document has a named field");
        let stamped = embed_timestamp_token(&signed_doc, &name, &response);
        // The imprint must match the token's own digest or the contents digest.
        assert!(
            matches!(&stamped, Err(WriteError::Invalid(_))),
            "synthetic imprint should be rejected for a real signature"
        );
    }
}

#[cfg(test)]
mod sign_der_helpers_tests {
    use super::*;

    #[test]
    fn der_tlv_short_form() {
        let out = der_tlv(0x05, b"");
        assert_eq!(out, vec![0x05, 0x00]);
    }

    #[test]
    fn der_tlv_long_form_128() {
        let out = der_tlv(0x04, &[0u8; 128]);
        assert_eq!(out[0], 0x04);
        assert_eq!(out[1], 0x81);
        assert_eq!(out[2], 128);
    }

    #[test]
    fn der_seq_and_set() {
        let seq = der_seq(&[der_null()]);
        assert_eq!(seq[0], 0x30);
        assert_eq!(seq[1], 2);
        let set = der_set(&[der_null()]);
        assert_eq!(set[0], 0x31);
    }

    #[test]
    fn der_oid_der_octet_der_integer() {
        assert_eq!(der_oid(&[0x01]), vec![0x06, 0x01, 0x01]);
        assert_eq!(der_octet(&[0xAA]), vec![0x04, 0x01, 0xAA]);
        assert_eq!(der_integer(5), vec![0x02, 0x01, 5]);
        assert_eq!(der_null(), vec![0x05, 0x00]);
    }

    #[test]
    fn concat_joins_parts() {
        assert_eq!(concat(&[vec![1], vec![2, 3]]), vec![1, 2, 3]);
    }

    #[test]
    fn read_tlv_ok() {
        // SEQUENCE, length 1, content 0x00
        let data = [0x30, 0x01, 0x00];
        let (tag, _, body) = read_tlv(&data).expect("read tlv");
        assert_eq!(tag, 0x30);
        assert_eq!(body, &[0x00]);
    }

    #[test]
    fn read_tlv_truncated() {
        assert!(read_tlv(&[0x30]).is_err());
        // length says 5 but only 1 byte present
        assert!(read_tlv(&[0x30, 0x05, 0x00]).is_err());
    }

    #[test]
    fn read_tlv_unsupported_length() {
        // long form with count 0
        assert!(read_tlv(&[0x30, 0x80]).is_err());
    }

    #[test]
    fn signature_algorithm_identifier_plain() {
        let out = signature_algorithm_identifier(DigestAlgorithm::Sha256, false);
        // SEQUENCE (0x30) containing OID (0x06) + NULL (0x05 0x00)
        assert_eq!(out[0], 0x30);
        assert_eq!(out[1], 13); // OID TLV (11) + NULL TLV (2)
    }

    #[test]
    fn signature_algorithm_identifier_pss_sha256() {
        let out = signature_algorithm_identifier(DigestAlgorithm::Sha256, true);
        assert_eq!(out[0], 0x30);
    }
}
