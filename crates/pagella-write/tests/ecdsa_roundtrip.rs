//! ECDSA P-256 signing and verification round-trip (W-12).

use p256::ecdsa::SigningKey;
use p256::ecdsa::signature::Signer;
use p256::pkcs8::{EncodePrivateKey, EncodePublicKey};
use pagella_pdf::Document;
use pagella_write::{sign_pdf_ecdsa_with_digest, validate_document};

fn der_tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    if content.len() < 128 {
        out.push(content.len() as u8);
    } else {
        let mut len = content.len();
        let mut bytes = Vec::new();
        while len > 0 {
            bytes.insert(0, (len & 0xff) as u8);
            len >>= 8;
        }
        out.push(0x80 | bytes.len() as u8);
        out.extend_from_slice(&bytes);
    }
    out.extend_from_slice(content);
    out
}

fn der_seq(parts: &[Vec<u8>]) -> Vec<u8> {
    der_tlv(0x30, &parts.concat())
}

fn der_set(parts: &[Vec<u8>]) -> Vec<u8> {
    der_tlv(0x31, &parts.concat())
}

fn der_oid(bytes: &[u8]) -> Vec<u8> {
    der_tlv(0x06, bytes)
}

fn der_int(byte: u8) -> Vec<u8> {
    der_tlv(0x02, &[byte])
}

fn der_utc(text: &str) -> Vec<u8> {
    der_tlv(0x17, text.as_bytes())
}

fn der_name(cn: &str) -> Vec<u8> {
    der_seq(&[der_set(&[der_seq(&[
        der_oid(&[0x55, 0x04, 0x03]),
        der_tlv(0x0c, cn.as_bytes()),
    ])])])
}

fn self_signed_cert(subject: &str, key: &SigningKey) -> Vec<u8> {
    let spki = key
        .verifying_key()
        .to_public_key_der()
        .expect("encode spki")
        .as_bytes()
        .to_vec();
    let sig_alg = der_seq(&[der_oid(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02])]);
    let name = der_name(subject);
    let tbs = der_seq(&[
        der_tlv(0xa0, &der_int(2)),
        der_int(9),
        sig_alg.clone(),
        name.clone(),
        der_seq(&[der_utc("260101000000Z"), der_utc("300101000000Z")]),
        name,
        spki,
    ]);
    let signature: p256::ecdsa::Signature = key.sign(&tbs);
    let mut sig_bits = vec![0u8];
    sig_bits.extend_from_slice(signature.to_der().as_bytes());
    der_seq(&[tbs, sig_alg, der_tlv(0x03, &sig_bits)])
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

#[test]
fn ecdsa_signed_pdf_validates_and_tamper_is_detected() {
    let mut rng = rand::thread_rng();
    let mut seed = [0u8; 32];
    rand::RngCore::fill_bytes(&mut rng, &mut seed);
    let key = SigningKey::from_slice(&seed).expect("valid p-256 scalar");
    let cert = self_signed_cert("Pagella ECDSA Test", &key);
    let key_der = key.to_pkcs8_der().expect("pkcs8").as_bytes().to_vec();

    let document = Document::open(sample_pdf()).expect("open sample");
    for digest in ["sha256", "sha512"] {
        let signed = sign_pdf_ecdsa_with_digest(&document, &cert, &key_der, false, digest)
            .unwrap_or_else(|error| panic!("ecdsa {digest}: {error}"));
        let reopened = Document::open(signed.clone()).expect("reopen signed");
        let report = validate_document(&reopened, "signature").expect("validate");
        assert!(report.is_valid(), "{digest}: {:?}", report.issues);

        let mut tampered = signed;
        tampered[5] = if tampered[5] == b'1' { b'2' } else { b'1' };
        let reopened = Document::open(tampered).expect("reopen tampered");
        let report = validate_document(&reopened, "signature").expect("validate tampered");
        assert!(!report.is_valid(), "{digest}: tampered must be invalid");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "signature.cms"),
            "{digest}: {:?}",
            report.issues
        );
    }
}
