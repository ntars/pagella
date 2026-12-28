//! PDF signing with SM2/SM3 (GM/T) detached CMS signatures.
//!
//! Mirrors the RSA PAdES flow in [`crate::sign`]: creates a signature field
//! and appearance, writes an incremental update, patches `/ByteRange`, and
//! fills `/Contents` with a detached GM CMS signature built by `pagella-gm`.

use pagella_pdf::Document;
use pagella_pdf::object::{Dict, Object, Stream};

use crate::sign::{
    BYTERANGE_MARKER, CONTENTS_MARKER, CONTENTS_PLACEHOLDER_LEN, allocate, decode_pem_or_der,
    find_bytes, pdf_text_bytes, unique_signature_name,
};
use crate::{ObjectUpdate, WriteError, incremental_save, next_object_number};

/// Decodes an SM2 secret key from raw 32 bytes or a 64-character hex string.
fn decode_gm_secret(input: &[u8]) -> Result<[u8; 32], WriteError> {
    if input.len() == 32 {
        let mut secret = [0u8; 32];
        secret.copy_from_slice(input);
        return Ok(secret);
    }
    let text = std::str::from_utf8(input)
        .map_err(|_| WriteError::Invalid("SM2 secret key is not UTF-8".to_owned()))?
        .trim();
    if text.len() == 64 {
        let mut secret = [0u8; 32];
        for (index, chunk) in text.as_bytes().chunks(2).enumerate() {
            let byte = u8::from_str_radix(
                std::str::from_utf8(chunk).map_err(|_| {
                    WriteError::Invalid("SM2 secret key hex is not UTF-8".to_owned())
                })?,
                16,
            )
            .map_err(|_| WriteError::Invalid("invalid SM2 secret key hex".to_owned()))?;
            secret[index] = byte;
        }
        return Ok(secret);
    }
    Err(WriteError::Invalid(
        "SM2 secret key must be 32 raw bytes or 64 hex characters".to_owned(),
    ))
}

/// Signs a PDF with a detached GM CMS (SM2/SM3) signature.
///
/// `certificate` may be PEM or DER encoded and must contain an SM2 public
/// key matching `private_key` (32 raw bytes or 64 hex characters).
pub fn sign_pdf_gm(
    document: &Document,
    certificate: &[u8],
    private_key: &[u8],
    visible: bool,
) -> Result<Vec<u8>, WriteError> {
    if document.is_encrypted() || document.trailer.get("Encrypt").is_some() {
        return Err(WriteError::Unsupported(
            "signing encrypted documents is not supported yet".to_owned(),
        ));
    }
    let cert_der = decode_pem_or_der(certificate)?;
    let secret = decode_gm_secret(private_key)?;
    let key = pagella_gm::KeyPair::from_secret(&secret)
        .map_err(|error| WriteError::Invalid(format!("invalid SM2 secret key: {error}")))?;
    let cert_public = pagella_gm::public_key_from_certificate(&cert_der)
        .map_err(|error| WriteError::Invalid(error.to_string()))?;
    if cert_public != key.public {
        return Err(WriteError::Invalid(
            "SM2 secret key does not match certificate public key".to_owned(),
        ));
    }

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
    signature_dict.insert("Contents", Object::HexString(contents_placeholder));
    signature_dict.insert("Name", Object::String(pdf_text_bytes(&field_name)));

    let mut field_dict = Dict::new();
    field_dict.insert("Type", Object::Name("Annot".to_owned()));
    field_dict.insert("Subtype", Object::Name("Widget".to_owned()));
    field_dict.insert("FT", Object::Name("Sig".to_owned()));
    field_dict.insert("T", Object::String(pdf_text_bytes(&field_name)));
    field_dict.insert("V", Object::Reference((signature_number, 0)));
    field_dict.insert("P", Object::Reference(page_reference));
    field_dict.insert("F", Object::Integer(4));
    let mut updates = Vec::new();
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
        updates.push(ObjectUpdate {
            number: font_number,
            generation: 0,
            object: Object::Dict(font),
        });
        updates.push(ObjectUpdate {
            number: appearance_number,
            generation: 0,
            object: Object::Stream(Stream {
                dict: appearance_stream,
                data: b"BT /Helv 12 Tf 8 24 Td (Digitally signed with SM2 by Pagella) Tj ET"
                    .to_vec(),
            }),
        });
        let mut ap = Dict::new();
        ap.insert("N", Object::Reference((appearance_number, 0)));
        field_dict.insert("AP", Object::Dict(ap));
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

    let mut bytes = incremental_save(document, &updates, &Dict::new())?;
    let hex_marker = format!(
        "<{}",
        CONTENTS_MARKER
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<String>()
    );
    let contents_start = find_bytes(&bytes, hex_marker.as_bytes()).ok_or_else(|| {
        WriteError::Invalid("placeholder signature contents not found in saved output".to_owned())
    })?;
    let contents_end = contents_start
        + bytes[contents_start..]
            .iter()
            .position(|byte| *byte == b'>')
            .ok_or_else(|| {
                WriteError::Invalid(
                    "placeholder signature contents terminator not found".to_owned(),
                )
            })?
        + 1;
    let range_marker_pos = find_bytes(&bytes, BYTERANGE_MARKER).ok_or_else(|| {
        WriteError::Invalid("placeholder ByteRange not found in saved output".to_owned())
    })?;
    let range_token_start = bytes[..range_marker_pos]
        .iter()
        .rposition(|byte| *byte == b'(')
        .ok_or_else(|| WriteError::Invalid("ByteRange token start not found".to_owned()))?;
    let range_end_rel = bytes[range_marker_pos..]
        .iter()
        .position(|byte| *byte == b')')
        .ok_or_else(|| WriteError::Invalid("ByteRange token end not found".to_owned()))?;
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
    let cms = pagella_gm::build_detached_cms(&signed_data, &cert_der, &key, pagella_gm::DEFAULT_ID)
        .map_err(|error| WriteError::Invalid(error.to_string()))?;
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
mod tests {
    use super::*;
    use crate::validate::{Severity, validate_document};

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

    #[test]
    fn signs_pdf_with_sm2_and_validates_gm_profile() {
        let key = pagella_gm::KeyPair::from_secret(&[21u8; 32]).expect("key");
        let cert = pagella_gm::self_signed_certificate(&key, 1, "Pagella SM2 Test").expect("cert");
        let pdf = sample_pdf();
        let document = Document::open(pdf).expect("open");
        let signed = sign_pdf_gm(&document, &cert, &key.secret, false).expect("sign");
        assert!(signed.starts_with(b"%PDF-"));
        let reopened = Document::open(signed.clone()).expect("reopen");
        let report = validate_document(&reopened, "gm").expect("validate gm");
        assert!(
            report.is_valid(),
            "unexpected GM validation issues: {:?}",
            report.issues
        );
        assert!(
            report
                .issues
                .iter()
                .all(|issue| issue.severity != Severity::Error)
        );

        // Tampering with signed bytes must invalidate GM signature.
        let needle = b"MediaBox [0 0 200 100]";
        let replacement = b"MediaBox [0 0 201 100]";
        let pos = signed
            .windows(needle.len())
            .position(|window| window == needle)
            .expect("MediaBox");
        let mut tampered = signed.clone();
        tampered[pos..pos + needle.len()].copy_from_slice(replacement);
        let tampered_doc = Document::open(tampered).expect("reopen tampered");
        let tampered_report = validate_document(&tampered_doc, "gm").expect("validate tampered");
        assert!(!tampered_report.is_valid());
    }

    #[test]
    fn rejects_mismatched_sm2_secret_key() {
        let key = pagella_gm::KeyPair::from_secret(&[21u8; 32]).expect("key");
        let other = pagella_gm::KeyPair::from_secret(&[22u8; 32]).expect("other");
        let cert = pagella_gm::self_signed_certificate(&key, 1, "Pagella SM2 Test").expect("cert");
        let document = Document::open(sample_pdf()).expect("open");
        let error = sign_pdf_gm(&document, &cert, &other.secret, false).expect_err("mismatch");
        assert!(error.to_string().contains("does not match certificate"));
    }
    #[test]
    fn decodes_raw_and_hex_sm2_secrets_and_rejects_bad_input() {
        let raw = [7u8; 32];
        assert_eq!(decode_gm_secret(&raw).expect("raw"), raw);
        let hex = "07".repeat(32);
        assert_eq!(decode_gm_secret(hex.as_bytes()).expect("hex"), raw);
        assert!(decode_gm_secret(b"short").is_err());
        assert!(
            decode_gm_secret(b"zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz")
                .is_err()
        );
        assert!(decode_gm_secret(b"\xFF\xFE").is_err());
    }

    #[test]
    fn visible_sm2_signature_embeds_appearance_and_validates() {
        let key = pagella_gm::KeyPair::from_secret(&[21u8; 32]).expect("key");
        let cert = pagella_gm::self_signed_certificate(&key, 1, "Pagella SM2 Test").expect("cert");
        let document = Document::open(sample_pdf()).expect("open");
        let hex_secret = key
            .secret
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let signed = sign_pdf_gm(&document, &cert, hex_secret.as_bytes(), true).expect("sign");
        let reopened = Document::open(signed).expect("reopen");
        let report = validate_document(&reopened, "gm").expect("validate gm");
        assert!(report.is_valid(), "{:?}", report.issues);
        // Appearance stream for the visible signature text is present.
        let text = String::from_utf8_lossy(reopened.data());
        assert!(text.contains("Digitally signed with SM2 by Pagella"));
    }
}
